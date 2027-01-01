//! The player list a joining client is sent, shared between the joins of a storm.
//!
//! Every joiner needs an entry for every player, so encoding and compressing that list for each
//! of them costs the square of the number of joins. A list that was sent a moment ago is sent
//! again instead, as one frame compressed once, followed by the entries that are new or differ
//! from it. The client applies every field of an entry it already has, so it ends up with the
//! same list.

use super::fx::FxMap;
use super::global::GlobalPlayer;
use ferrite_net::game::{Outbound, packet, shared_frame};
use ferrite_protocol::{
    FrameEncoder,
    packets::play::{PlayerInfo, PlayerInfoBatch},
};
use std::sync::Arc;
use uuid::Uuid;

/// With more entries than this missing from the kept list, a new one is made.
const MAX_CORRECTIONS: usize = 32;
/// Global ticks without a join after which the kept list is dropped.
const KEPT_TICKS: u32 = 40;

struct Kept {
    entries: Vec<PlayerInfo>,
    raw: Arc<[u8]>,
    /// Made when a second join needs the list.
    framed: Option<Outbound>,
    idle_ticks: u32,
}

#[derive(Default)]
pub(super) struct Roster {
    kept: Option<Kept>,
}

impl Roster {
    /// Sends `joiner`, who is not in `players` yet, the entries of everyone including itself.
    pub(super) fn send(
        &mut self,
        players: &FxMap<Uuid, GlobalPlayer>,
        joiner: &GlobalPlayer,
        encoder: Option<&FrameEncoder>,
    ) {
        if let Some(encoder) = encoder
            && self.send_again(players, joiner, encoder)
        {
            return;
        }
        let mut entries = Vec::with_capacity(players.len() + 1);
        entries.extend(players.values().map(GlobalPlayer::info));
        entries.push(joiner.info());
        let list = PlayerInfoBatch(entries);
        let message = packet(&list);
        // A short list costs less to make than to keep.
        self.kept = match &message {
            Outbound::Packet(raw) if encoder.is_some() && list.0.len() > MAX_CORRECTIONS => {
                Some(Kept {
                    entries: list.0,
                    raw: Arc::clone(raw),
                    framed: None,
                    idle_ticks: 0,
                })
            }
            _ => None,
        };
        let _ = joiner.outbound.send(message);
    }

    /// Sends the kept list and what it lacks, unless too much has changed since.
    fn send_again(
        &mut self,
        players: &FxMap<Uuid, GlobalPlayer>,
        joiner: &GlobalPlayer,
        encoder: &FrameEncoder,
    ) -> bool {
        let Some(kept) = &mut self.kept else {
            return false;
        };
        // Everyone in the list must still be here, so what it lacks is known by count.
        let online = players.len() + 1;
        let Some(added) = online.checked_sub(kept.entries.len()) else {
            return false;
        };
        if added > MAX_CORRECTIONS {
            return false;
        }
        let mut corrections = Vec::new();
        for entry in &kept.entries {
            let player = if entry.uuid == joiner.uuid {
                joiner
            } else {
                match players.get(&entry.uuid) {
                    Some(player) => player,
                    None => return false,
                }
            };
            // A client keeps the profile it was told first.
            if !player.has_profile_of(entry) {
                return false;
            }
            if !player.matches(entry) {
                if corrections.len() == MAX_CORRECTIONS {
                    return false;
                }
                corrections.push(player.info());
            }
        }
        if added > 0 {
            let listed: super::fx::FxSet<Uuid> = kept.entries.iter().map(|e| e.uuid).collect();
            corrections.extend(
                players
                    .values()
                    .chain(std::iter::once(joiner))
                    .filter(|player| !listed.contains(&player.uuid))
                    .map(GlobalPlayer::info),
            );
        }
        kept.idle_ticks = 0;
        let list = kept
            .framed
            .get_or_insert_with(|| shared_frame(encoder, Arc::clone(&kept.raw)));
        let _ = joiner.outbound.send(list.clone());
        if !corrections.is_empty() {
            let _ = joiner.outbound.send(packet(&PlayerInfoBatch(corrections)));
        }
        true
    }

    /// Called every global tick: a list nobody joined with for a while is dropped.
    pub(super) fn tick(&mut self) {
        if let Some(kept) = &mut self.kept {
            kept.idle_ticks += 1;
            if kept.idle_ticks > KEPT_TICKS {
                self.kept = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrite_net::game::{OutboundReceiver, OutboundSender};
    use ferrite_protocol::{Decode, Packet, VarInt};
    use std::collections::BTreeMap;

    fn player(id: u128) -> (GlobalPlayer, OutboundReceiver) {
        let (outbound, queue) = OutboundSender::channel(1 << 24);
        let skin = ferrite_protocol::packets::login::Property {
            name: "textures".into(),
            value: format!("skin of {id}"),
            signature: None,
        };
        let name = format!("P{id}");
        let id = Uuid::from_u128(id);
        let player = GlobalPlayer::new(id, 1, name, vec![skin], outbound, false, 1, 0);
        (player, queue)
    }

    /// What a client lists after reading `queue`, and how many shared frames it got.
    fn listed(queue: &mut OutboundReceiver) -> (BTreeMap<Uuid, PlayerInfo>, usize) {
        let (mut list, mut shared) = (BTreeMap::new(), 0);
        while let Some(message) = queue.try_recv() {
            shared += usize::from(matches!(message, Outbound::SharedFrame(_)));
            let mut bytes = message.raw_bytes().unwrap();
            assert_eq!(VarInt::decode(&mut bytes).unwrap().0, PlayerInfo::ID);
            for entry in PlayerInfoBatch::decode(&mut bytes).unwrap().0 {
                let known = list.entry(entry.uuid).or_insert_with(|| entry.clone());
                known.chat_session = entry.chat_session;
                known.game_mode = entry.game_mode;
            }
        }
        (list, shared)
    }

    #[test]
    fn every_joiner_lists_everyone_as_they_are() {
        let encoder = FrameEncoder::new_compressed(Some(256), 6, false);
        let mut roster = Roster::default();
        let mut players = FxMap::<Uuid, GlobalPlayer>::default();
        let mut reused = 0;
        let mut rng = 1u64;
        for step in 0..600u128 {
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
            let pick = (rng >> 40) as usize;
            if let Some(id) = players.keys().nth(pick % (players.len() + 1)).copied() {
                match pick % 23 {
                    0 => drop(players.remove(&id)),
                    1..=4 => players.get_mut(&id).unwrap().game_mode = 3,
                    // Somebody else's turn with the same id: another skin.
                    5 => {
                        let (mut other, _) = player(step + 10_000);
                        other.uuid = id;
                        players.insert(id, other);
                    }
                    _ => {}
                }
            }
            if pick.is_multiple_of(97) {
                (0..=KEPT_TICKS).for_each(|_| roster.tick());
                assert!(roster.kept.is_none());
            }
            let (joiner, mut queue) = player(step);
            roster.send(&players, &joiner, Some(&encoder));
            players.insert(joiner.uuid, joiner);
            let (list, shared) = listed(&mut queue);
            reused += shared;
            let now = players.values().map(|p| (p.uuid, p.info())).collect();
            assert_eq!(list, now, "join {step}");
        }
        assert!(reused > 300, "only {reused} joins shared a list");
    }

    #[test]
    fn without_a_shared_encoder_every_list_is_its_own() {
        let mut roster = Roster::default();
        let mut players = FxMap::<Uuid, GlobalPlayer>::default();
        for id in 0..80 {
            let (joiner, mut queue) = player(id);
            roster.send(&players, &joiner, None);
            players.insert(joiner.uuid, joiner);
            assert_eq!(listed(&mut queue).0.len(), players.len());
            assert!(roster.kept.is_none());
        }
    }
}
