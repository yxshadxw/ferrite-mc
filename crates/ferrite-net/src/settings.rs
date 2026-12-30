//! What the client last reported in its `ClientInformation` packet, during configuration or in
//! play, kept per player so server queries (locale, client view distance, main hand) can be
//! answered.

use ferrite_math::fx::FxMap as FastMap;
use parking_lot::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use uuid::Uuid;

#[derive(Default)]
struct SessionMeta {
    settings: Option<ClientSettings>,
    virtual_host: Option<(String, u16)>,
    brand: Option<String>,
    ping: Option<i32>,
}

const SHARDS: usize = 16;

fn shards() -> &'static [Mutex<FastMap<Uuid, SessionMeta>>; SHARDS] {
    static TABLE: OnceLock<[Mutex<FastMap<Uuid, SessionMeta>>; SHARDS]> = OnceLock::new();
    TABLE.get_or_init(|| std::array::from_fn(|_| Mutex::new(FastMap::default())))
}

#[inline]
fn shard_for(player: Uuid) -> &'static Mutex<FastMap<Uuid, SessionMeta>> {
    let idx = (player.as_u128() as usize) & (SHARDS - 1);
    &shards()[idx]
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientSettings {
    /// The language tag the client sent, such as `en_us`.
    pub locale: String,
    /// The client's render distance in chunks.
    pub view_distance: i8,
    /// Whether the client's main hand is the left one.
    pub left_handed: bool,
    /// `ChatVisiblity` ordinal: 0 full, 1 system, 2 hidden.
    pub chat_mode: i32,
    pub chat_colors: bool,
    /// Bit set of the model parts shown (1 cape, 2 jacket, 4/8 sleeves, 16/32 pants, 64 hat).
    pub skin_parts: u8,
    pub text_filtering: bool,
    pub server_listing: bool,
    /// `ParticleStatus` ordinal: 0 all, 1 decreased, 2 minimal.
    pub particle_status: i32,
}

static REVISION: AtomicU64 = AtomicU64::new(0);

/// Goes up after any player's settings changed.
pub fn revision() -> u64 {
    REVISION.load(Ordering::Acquire)
}

pub fn record(player: Uuid, settings: ClientSettings) {
    shard_for(player).lock().entry(player).or_default().settings = Some(settings);
    REVISION.fetch_add(1, Ordering::Release);
}

/// Whether the main hand is the left one, and the model parts shown.
pub fn appearance(player: Uuid) -> Option<(bool, u8)> {
    let table = shard_for(player).lock();
    let settings = table.get(&player)?.settings.as_ref()?;
    Some((settings.left_handed, settings.skin_parts))
}

pub fn get(player: Uuid) -> Option<ClientSettings> {
    shard_for(player)
        .lock()
        .get(&player)
        .and_then(|meta| meta.settings.clone())
}

pub fn forget(player: Uuid) {
    shard_for(player).lock().remove(&player);
    REVISION.fetch_add(1, Ordering::Release);
}

/// The host name and port the client typed to connect (the handshake's `server_address` and
/// `server_port`), for `Player#getVirtualHost`. A BungeeCord handshake carries forwarding data
/// after the first NUL, which is not part of the name.
pub fn record_virtual_host(player: Uuid, address: &str, port: u16) {
    let host: String = address
        .split('\0')
        .next()
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .take(255)
        .collect();
    if !host.is_empty() {
        shard_for(player)
            .lock()
            .entry(player)
            .or_default()
            .virtual_host = Some((host, port));
    }
}

pub fn virtual_host(player: Uuid) -> Option<(String, u16)> {
    shard_for(player)
        .lock()
        .get(&player)
        .and_then(|meta| meta.virtual_host.clone())
}

/// Records the client brand from the `minecraft:brand` payload (a length-prefixed string).
pub fn record_brand_payload(player: Uuid, data: &[u8]) {
    let mut buf = data;
    let Ok(len) = <ferrite_protocol::VarInt as ferrite_protocol::Decode>::decode(&mut buf) else {
        return;
    };
    let Ok(len) = usize::try_from(len.0) else {
        return;
    };
    if len > 256 || buf.len() < len {
        return;
    }
    if let Ok(text) = std::str::from_utf8(&buf[..len]) {
        shard_for(player).lock().entry(player).or_default().brand =
            Some(text.chars().filter(|c| !c.is_control()).collect());
    }
}

/// The client brand (`vanilla`, `fabric`, ...), once reported.
pub fn brand(player: Uuid) -> Option<String> {
    shard_for(player)
        .lock()
        .get(&player)
        .and_then(|meta| meta.brand.clone())
}

/// The smoothed round trip time of a player's connection in milliseconds, once measured.
pub fn ping(player: Uuid) -> Option<i32> {
    shard_for(player)
        .lock()
        .get(&player)
        .and_then(|meta| meta.ping)
}

/// The smoothed keepalive round trip of every connected player that has one, for harnesses.
pub fn ping_snapshot() -> Vec<i32> {
    let mut out = Vec::new();
    for shard in shards() {
        let map = shard.lock();
        out.extend(map.values().filter_map(|meta| meta.ping));
    }
    out
}

/// Measures the round trip of the play keepalive: the writer marks `challenge` and `sent`, the
/// reader marks `answered`, and the result is smoothed like vanilla (`(old * 3 + new) / 4`).
#[derive(Debug)]
pub struct PingProbe {
    player: Uuid,
    pending: Mutex<Option<Challenge>>,
}

/// The keepalive the client has not answered yet.
#[derive(Clone, Copy, Debug)]
struct Challenge {
    id: i64,
    /// When it was written to the socket; it may still be queued.
    sent: Option<std::time::Instant>,
}

impl PingProbe {
    pub fn new(player: Uuid) -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self {
            player,
            pending: Mutex::new(None),
        })
    }

    /// The id of a new keepalive, unless one is still unanswered.
    pub fn challenge(&self) -> Option<i64> {
        let mut pending = self.pending.lock();
        if pending.is_some() {
            return None;
        }
        let id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_millis() as i64);
        *pending = Some(Challenge { id, sent: None });
        Some(id)
    }

    /// The keepalive is on the wire.
    pub fn sent(&self) {
        if let Some(challenge) = self.pending.lock().as_mut() {
            challenge.sent.get_or_insert_with(std::time::Instant::now);
        }
    }

    /// How long the oldest unanswered keepalive has been outstanding, if one is pending.
    pub fn unanswered_for(&self) -> Option<std::time::Duration> {
        (*self.pending.lock())?.sent.map(|at| at.elapsed())
    }

    /// The client answered a keepalive. `false` when it is not the one it was asked
    /// (`ServerCommonPacketListenerImpl.handleKeepAlive`), which ends the connection.
    #[must_use]
    pub fn answered(&self, id: i64) -> bool {
        let sent = {
            let mut pending = self.pending.lock();
            match *pending {
                Some(challenge) if challenge.id == id => {
                    *pending = None;
                    challenge.sent
                }
                _ => return false,
            }
        };
        let rtt = sent.map_or(0, |at| {
            i32::try_from(at.elapsed().as_millis()).unwrap_or(i32::MAX)
        });
        let mut shard = shard_for(self.player).lock();
        let entry = shard.entry(self.player).or_default();
        entry.ping = Some(match entry.ping {
            Some(old) => ((i64::from(old) * 3 + i64::from(rtt)) / 4) as i32,
            None => rtt,
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_kept_until_forgotten() {
        let player = Uuid::from_u128(0x5e77);
        assert_eq!(get(player), None);
        let settings = ClientSettings {
            locale: "ko_kr".into(),
            view_distance: 12,
            left_handed: true,
            chat_mode: 0,
            chat_colors: true,
            skin_parts: 0x7f,
            text_filtering: false,
            server_listing: true,
            particle_status: 0,
        };
        record(player, settings.clone());
        assert_eq!(get(player), Some(settings));
        forget(player);
        assert_eq!(get(player), None);
    }

    #[test]
    fn ping_is_measured_from_the_keepalive_round_trip_and_smoothed() {
        let player = Uuid::from_u128(0x9179);
        assert_eq!(ping(player), None);
        let probe = PingProbe::new(player);
        assert!(!probe.answered(1), "nothing was asked");
        assert_eq!(ping(player), None);
        let id = probe.challenge().unwrap();
        assert_eq!(probe.challenge(), None, "one at a time");
        assert_eq!(probe.unanswered_for(), None, "not on the wire yet");
        probe.sent();
        assert!(!probe.answered(id + 1), "the wrong id");
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert!(
            probe
                .unanswered_for()
                .is_some_and(|age| age >= std::time::Duration::from_millis(10)),
            "a pending keepalive reports its age"
        );
        assert!(probe.answered(id));
        assert_eq!(probe.unanswered_for(), None, "an answer clears the age");
        let first = ping(player).unwrap();
        assert!((20..2000).contains(&first), "{first}");
        forget(player);
        assert_eq!(ping(player), None);
        record_brand_payload(player, &[6, b'f', b'a', b'b', b'r', b'i', b'c']);
        assert_eq!(brand(player).as_deref(), Some("fabric"));
        record_brand_payload(player, &[9, b'x']);
        assert_eq!(
            brand(player).as_deref(),
            Some("fabric"),
            "a truncated payload is ignored"
        );
    }

    /// `Player#getVirtualHost`: what the client typed, without BungeeCord's forwarding data.
    #[test]
    fn the_virtual_host_is_the_handshake_name_and_port() {
        let player = Uuid::from_u128(0x7e57_4057);
        assert_eq!(virtual_host(player), None);
        record_virtual_host(player, "play.example.com", 25565);
        assert_eq!(
            virtual_host(player),
            Some(("play.example.com".to_owned(), 25565))
        );
        record_virtual_host(player, "lobby.example.com\x00203.0.113.7\0uuid\0[]", 25570);
        assert_eq!(
            virtual_host(player),
            Some(("lobby.example.com".to_owned(), 25570))
        );
        record_virtual_host(player, "\0only-forwarding", 1);
        assert_eq!(
            virtual_host(player).unwrap().1,
            25570,
            "an empty name keeps the old one"
        );
        forget(player);
        assert_eq!(virtual_host(player), None);
    }
}
