//! What a crowded fight sends out. Hundreds of hits a tick, each seen and heard by everyone
//! around, are hundreds of queue locks per viewer when sent one by one; held back until all
//! attacks are resolved they are at most two messages per viewer, with shared bytes. The same
//! goes for what a tick of the players shows: swings, health, worn gear.

use std::cell::RefCell;
use std::sync::Arc;

use ferrite_net::game::{Outbound, OutboundSender};
use uuid::Uuid;

use super::super::fx::FxMap;
use super::super::{WorldId, observers::ChunkObservers};
use super::{Player, Region, TickContext, send_encoded};
use ferrite_protocol::packets::play::SoundEffect;

/// `SoundEvent.getRange`: whether a player at `ear` hears a sound at `pos`.
pub(super) fn hears(ear: [f64; 3], pos: ferrite_math::Vec3, range: f64) -> bool {
    let (dx, dy, dz) = (ear[0] - pos.x, ear[1] - pos.y, ear[2] - pos.z);
    dx * dx + dy * dy + dz * dz < range * range
}

struct Sound {
    pos: ferrite_math::Vec3,
    range: f64,
    packet: Outbound,
}

/// A packet about a player for everyone else who has `chunk` loaded, or everyone in the world.
struct Sight {
    about: Uuid,
    world: WorldId,
    chunk: Option<(i32, i32)>,
    packet: Outbound,
}

#[derive(Default)]
struct Held {
    sights_only: bool,
    sounds: Vec<Sound>,
    sights: Vec<Sight>,
}

thread_local! {
    /// Set while this worker ticks a region's players or resolves its attacks.
    static HELD: RefCell<Option<Held>> = const { RefCell::new(None) };
}

/// Holds what is sent to viewers until [`Holding::release`]. Dropped without a release (a panic
/// in between), it forgets what was held, so nothing leaks into the next region of this worker.
pub(super) struct Holding(());

impl Holding {
    /// While attacks are resolved: sounds and everything about a player.
    pub(super) fn fight() -> Self {
        Self::start(false)
    }

    /// While players are ticked: everything about a player. Sounds made then reach nobody: the
    /// players are out of the region.
    pub(super) fn players() -> Self {
        Self::start(true)
    }

    fn start(sights_only: bool) -> Self {
        let held = Held {
            sights_only,
            ..Default::default()
        };
        HELD.with(|cell| cell.replace(Some(held)));
        Self(())
    }

    pub(super) fn release(self, region: &Region, ctx: &TickContext) {
        if let Some(held) = HELD.with(RefCell::take) {
            held.send(region, ctx);
        }
    }
}

impl Drop for Holding {
    fn drop(&mut self) {
        HELD.with(RefCell::take);
    }
}

/// Holds a sound; `false` when nothing is being held and the caller sends it itself.
pub(super) fn hold_sound(pos: ferrite_math::Vec3, range: f64, packet: &Outbound) -> bool {
    HELD.with(|held| match held.borrow_mut().as_mut() {
        Some(held) if !held.sights_only => {
            let packet = packet.clone();
            held.sounds.push(Sound { pos, range, packet });
            true
        }
        _ => false,
    })
}

/// Holds a packet about `about`; `false` when the caller sends it itself.
pub(super) fn hold_sight(
    about: Uuid,
    world: WorldId,
    chunk: Option<(i32, i32)>,
    packet: &Outbound,
) -> bool {
    HELD.with(|held| match held.borrow_mut().as_mut() {
        Some(held) => {
            held.sights.push(Sight {
                about,
                world,
                chunk,
                packet: packet.clone(),
            });
            true
        }
        None => false,
    })
}

type Encoder = ferrite_protocol::frame::FrameEncoder;

/// Frames of `packets`, or `None` when a connection has to frame them itself.
fn frame<'a>(
    encoder: Option<&Encoder>,
    packets: impl Iterator<Item = &'a Outbound>,
) -> Option<Vec<Vec<u8>>> {
    let encoder = encoder?;
    packets
        .map(|packet| Some(encoder.encode_to_vec(packet.raw_bytes()?)))
        .collect()
}

impl Held {
    fn send(self, region: &Region, ctx: &TickContext) {
        let encoder = ctx
            .source
            .as_deref()
            .and_then(|source| source.shared_encoder_if_configured());
        send_sounds(&self.sounds, region, encoder.as_deref());
        // Every player holds the server's one index of who sees which chunk; with nobody in the
        // region there was nobody to hit.
        if let Some(player) = region.players.values().next() {
            send_sights(self.sights, &player.tracking, encoder.as_deref());
        }
    }
}

fn send_sounds(sounds: &[Sound], region: &Region, encoder: Option<&Encoder>) {
    if sounds.is_empty() {
        return;
    }
    let framed = frame(encoder, sounds.iter().map(|sound| &sound.packet));
    // Most of a crowd hears everything and can share one buffer.
    let mut everything: Option<Arc<[u8]>> = None;
    for p in region.players.values() {
        // A plugin that watches packets has to see each one.
        let Some(framed) = framed.as_ref().filter(|_| !watched(p)) else {
            send_one_by_one(p, sounds);
            continue;
        };
        if sounds.iter().all(|s| hears(p.pos, s.pos, s.range)) {
            let shared = everything.get_or_insert_with(|| framed.concat().into());
            let _ = p.outbound.send(Outbound::SharedFramedBytes(shared.clone()));
            continue;
        }
        let mut own = Vec::new();
        for (sound, bytes) in sounds.iter().zip(framed) {
            if hears(p.pos, sound.pos, sound.range) {
                own.extend_from_slice(bytes);
            }
        }
        if !own.is_empty() {
            let _ = p.outbound.send(Outbound::FramedBytes(own));
        }
    }
}

fn watched(p: &Player) -> bool {
    p.plugins
        .as_deref()
        .is_some_and(|plugins| plugins.has_outbound_packet_listeners())
}

fn send_one_by_one(p: &Player, sounds: &[Sound]) {
    for sound in sounds {
        if hears(p.pos, sound.pos, sound.range) {
            send_encoded::<SoundEffect>(p, sound.packet.clone());
        }
    }
}

/// What the viewers who see one set of chunks get.
struct View {
    bytes: Arc<[u8]>,
    /// Where the packets about each player are in `bytes`; that player does not get them.
    about: FxMap<Uuid, (u32, u32)>,
}

impl View {
    fn new(places: &[u32], seen: &[bool], sights: &[Sight], framed: &[Vec<u8>]) -> Self {
        let mut bytes = Vec::new();
        let mut about: FxMap<Uuid, (u32, u32)> = FxMap::default();
        for ((sight, frame), place) in sights.iter().zip(framed).zip(places) {
            if !seen[*place as usize] {
                continue;
            }
            // The packets about one player are next to each other.
            let part = about.entry(sight.about).or_insert((bytes.len() as u32, 0));
            part.1 += frame.len() as u32;
            bytes.extend_from_slice(frame);
        }
        Self {
            bytes: bytes.into(),
            about,
        }
    }

    fn message_for(&self, viewer: Uuid) -> Option<Outbound> {
        let bytes = self.bytes.clone();
        match self.about.get(&viewer) {
            _ if bytes.is_empty() => None,
            None => Some(Outbound::SharedFramedBytes(bytes)),
            Some((_, len)) if *len as usize == bytes.len() => None,
            Some((start, len)) => Some(Outbound::SharedFramedExclude {
                bytes,
                skip_start: *start,
                skip_len: *len,
            }),
        }
    }
}

fn send_sights(
    mut sights: Vec<Sight>,
    tracking: &std::sync::Mutex<ChunkObservers>,
    encoder: Option<&Encoder>,
) {
    if sights.is_empty() {
        return;
    }
    // Packets about one player stay in order; between players the order does not matter.
    let mut order: FxMap<Uuid, usize> = FxMap::default();
    for sight in &sights {
        let next = order.len();
        order.entry(sight.about).or_insert(next);
    }
    sights.sort_by_key(|sight| order[&sight.about]);
    let mut chunks: Vec<(WorldId, Option<(i32, i32)>)> = Vec::new();
    let mut index: FxMap<(WorldId, Option<(i32, i32)>), u32> = FxMap::default();
    let places: Vec<u32> = sights
        .iter()
        .map(|sight| {
            *index.entry((sight.world, sight.chunk)).or_insert_with(|| {
                chunks.push((sight.world, sight.chunk));
                chunks.len() as u32 - 1
            })
        })
        .collect();
    // The lock is shared with every other region: only look up who sees what under it.
    let viewers: Vec<(Uuid, Vec<bool>, OutboundSender)> = {
        let tracking = tracking.lock().unwrap_or_else(|e| e.into_inner());
        let mut seen: FxMap<Uuid, Vec<bool>> = FxMap::default();
        for (at, (world, chunk)) in chunks.iter().enumerate() {
            let mut sees = |viewer: Uuid| {
                seen.entry(viewer)
                    .or_insert_with(|| vec![false; chunks.len()])[at] = true;
            };
            match chunk {
                Some(chunk) => {
                    for viewer in tracking.viewers_of(*world, *chunk) {
                        sees(*viewer);
                    }
                }
                None => {
                    for (viewer, _) in tracking.iter().filter(|(_, entry)| entry.0 == *world) {
                        sees(*viewer);
                    }
                }
            }
        }
        seen.into_iter()
            .filter_map(|(viewer, seen)| {
                let (_, _, outbound) = tracking.get(&viewer)?;
                Some((viewer, seen, outbound.clone()))
            })
            .collect()
    };
    let framed = frame(encoder, sights.iter().map(|sight| &sight.packet));
    let mut views: FxMap<Vec<bool>, View> = FxMap::default();
    for (viewer, seen, outbound) in viewers {
        let Some(framed) = &framed else {
            for (sight, place) in sights.iter().zip(&places) {
                if sight.about != viewer && seen[*place as usize] {
                    let _ = outbound.send(sight.packet.clone());
                }
            }
            continue;
        };
        let view = match views.entry(seen) {
            std::collections::hash_map::Entry::Occupied(view) => view.into_mut(),
            std::collections::hash_map::Entry::Vacant(slot) => {
                let view = View::new(&places, slot.key(), &sights, framed);
                slot.insert(view)
            }
        };
        if let Some(message) = view.message_for(viewer) {
            let _ = outbound.send(message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrite_net::game::OutboundReceiver;

    const OVERWORLD: WorldId = WorldId::Vanilla(crate::game::Dimension::Overworld);

    fn id(i: usize) -> Uuid {
        Uuid::from_u128(i as u128 + 1)
    }

    /// `count` viewers in a row; viewer `i` has chunks `i / 3 .. i / 3 + 4` loaded.
    fn viewers(count: usize) -> (std::sync::Mutex<ChunkObservers>, Vec<OutboundReceiver>) {
        let mut observers = ChunkObservers::default();
        let mut receivers = Vec::new();
        for i in 0..count {
            let (sender, receiver) = OutboundSender::channel(1 << 20);
            let first = i as i32 / 3;
            let chunks = (first..first + 4).map(|x| (x, 0)).collect();
            observers.insert(id(i), (OVERWORLD, Arc::new(chunks), sender));
            receivers.push(receiver);
        }
        (observers.into(), receivers)
    }

    /// Two rounds of packets about each player, so those about one player are not adjacent.
    fn sights(count: usize) -> Vec<Sight> {
        (0..2 * count)
            .map(|n| Sight {
                about: id(n % count),
                world: OVERWORLD,
                // Every fifth player's packets go to the whole world.
                chunk: (!(n % count).is_multiple_of(5)).then_some(((n % count) as i32 / 3 + 1, 0)),
                packet: Outbound::Packet(vec![(n % count) as u8, n as u8, 7].into()),
            })
            .collect()
    }

    /// Splits uncompressed wire frames into bodies.
    fn bodies(mut wire: &[u8]) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        while let Some((len, rest)) = wire.split_first() {
            let (body, rest) = rest.split_at(*len as usize);
            out.push(body.to_vec());
            wire = rest;
        }
        out
    }

    #[test]
    fn a_shared_message_carries_what_single_sends_would() {
        let count = 24;
        let encoder = Encoder::new_compressed(None, 6, true);
        let (observers, mut one_by_one) = viewers(count);
        send_sights(sights(count), &observers, None);
        let (observers, mut shared) = viewers(count);
        send_sights(sights(count), &observers, Some(&encoder));
        for (viewer, (single, shared)) in one_by_one.iter_mut().zip(&mut shared).enumerate() {
            let mut expected = Vec::new();
            while let Some(message) = single.try_recv() {
                expected.push(message.raw_bytes().expect("one packet").to_vec());
            }
            let wire = match shared.try_recv() {
                Some(Outbound::SharedFramedBytes(bytes)) => bytes.to_vec(),
                Some(Outbound::SharedFramedExclude {
                    bytes,
                    skip_start,
                    skip_len,
                }) => {
                    let (start, len) = (skip_start as usize, skip_len as usize);
                    [&bytes[..start], &bytes[start + len..]].concat()
                }
                _ => panic!("viewer {viewer} gets one shared message"),
            };
            assert!(shared.try_recv().is_none(), "one message each");
            assert!(!expected.is_empty());
            assert!(expected.iter().all(|body| usize::from(body[0]) != viewer));
            assert_eq!(bodies(&wire), expected, "viewer {viewer}");
            // Both rounds about a player arrive in the order they were sent.
            for pair in expected.windows(2).filter(|pair| pair[0][0] == pair[1][0]) {
                assert!(pair[0][1] < pair[1][1]);
            }
        }
    }

    #[test]
    fn a_player_does_not_get_a_message_of_only_its_own_packets() {
        let encoder = Encoder::new_compressed(None, 6, true);
        let (observers, mut receivers) = viewers(1);
        send_sights(sights(1), &observers, Some(&encoder));
        assert!(receivers[0].try_recv().is_none());
    }

    #[test]
    fn nothing_stays_held_when_the_fight_panics() {
        let packet = Outbound::Packet(vec![1].into());
        let hold = || hold_sight(id(0), OVERWORLD, Some((0, 0)), &packet);
        assert!(!hold(), "nothing is held outside a fight");
        let fight = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _holding = Holding::fight();
            assert!(hold());
            panic!("fight");
        }));
        assert!(fight.is_err());
        assert!(!hold());
        let _holding = Holding::players();
        assert!(hold());
        assert!(!hold_sound(ferrite_math::Vec3::ZERO, 16.0, &packet));
    }
}
