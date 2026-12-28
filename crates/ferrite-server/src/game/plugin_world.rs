//! Blocks that plugins write.
//!
//! A plugin runs on the plugin host's thread, which owns no region. Its writes go to the region that
//! owns the chunk and appear there on its next tick. Until then [`PendingBlocks`] answers reads, so
//! that a plugin always sees what it just wrote.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use parking_lot::Mutex;
use tokio::sync::mpsc::UnboundedSender;

use super::anvil::AnvilChunkSource;
use super::commands_world::{Change, WorldBlocks};
use super::fx::FxMap;
use super::region::{Signal, Tracking};
use super::{ChunkPos, Dimension, DimensionRegistry, WorldId, Worlds};

/// One block a plugin wants to change.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockWrite {
    pub position: [i32; 3],
    pub state: u32,
    /// Only write while the block still has this state.
    pub expected: Option<u32>,
    /// Whether the neighbours hear about it.
    pub updates: bool,
    /// Which write of the position this is, for [`PendingBlocks::done`].
    pub ticket: u64,
    /// New data for the block entity there, as vanilla saves it.
    pub data: Option<ferrite_nbt::Compound>,
}

/// A block and the world it is in.
type Place = (Dimension, [i32; 3]);

/// Writes that no region has made yet.
#[derive(Default)]
pub struct PendingBlocks {
    /// The newest write of each block: its ticket and its state.
    waiting: Mutex<FxMap<Place, (u64, u32)>>,
    count: AtomicUsize,
    tickets: AtomicU64,
}

impl PendingBlocks {
    /// Notes a write and returns its ticket.
    pub fn add(&self, dimension: Dimension, position: [i32; 3], state: u32) -> u64 {
        let ticket = self.tickets.fetch_add(1, Ordering::Relaxed) + 1;
        let mut waiting = self.waiting.lock();
        waiting.insert((dimension, position), (ticket, state));
        self.count.store(waiting.len(), Ordering::Release);
        ticket
    }

    /// The state a waiting write will give the block.
    pub fn get(&self, dimension: Dimension, position: [i32; 3]) -> Option<u32> {
        if self.count.load(Ordering::Acquire) == 0 {
            return None;
        }
        let waiting = self.waiting.lock();
        waiting.get(&(dimension, position)).map(|(_, state)| *state)
    }

    /// The world has these writes now, or never will. A newer write of the same block stays.
    pub fn done(&self, dimension: Dimension, writes: &[BlockWrite]) {
        let mut waiting = self.waiting.lock();
        for write in writes {
            let key = (dimension, write.position);
            if waiting
                .get(&key)
                .is_some_and(|(ticket, _)| *ticket == write.ticket)
            {
                waiting.remove(&key);
            }
        }
        self.count.store(waiting.len(), Ordering::Release);
    }
}

/// How long a write waits for a chunk that no region owns. Nothing waits for the write.
const UNOWNED_LOAD: Duration = Duration::from_secs(30);

/// What a write needs besides the regions.
pub(super) struct Target<'a> {
    pub dimensions: &'a DimensionRegistry,
    pub tracking: &'a Tracking,
    pub signals: &'a UnboundedSender<Signal>,
    pub pending: &'a Arc<PendingBlocks>,
}

/// Sends each write to the region that owns its chunk, in order. Chunks without an owner have no
/// tick to wait for: they are loaded if need be and written directly.
pub(super) fn apply(
    worlds: &Worlds,
    target: &Target<'_>,
    dimension: Dimension,
    writes: Vec<BlockWrite>,
) {
    let world = WorldId::Vanilla(dimension);
    let mut chunks: Vec<(ChunkPos, Vec<BlockWrite>)> = Vec::new();
    let mut places: FxMap<ChunkPos, usize> = FxMap::default();
    for write in writes {
        let chunk = ChunkPos(write.position[0] >> 4, write.position[2] >> 4);
        let place = *places.entry(chunk).or_insert_with(|| {
            chunks.push((chunk, Vec::new()));
            chunks.len() - 1
        });
        chunks[place].1.push(write);
    }
    for (chunk, writes) in chunks {
        let source = Arc::clone(target.dimensions.source(dimension));
        let pending = Arc::clone(target.pending);
        let tracking = Arc::clone(target.tracking);
        if worlds.owner_world(world, chunk).is_none() {
            tokio::task::spawn_blocking(move || {
                if source.ensure_chunk_loaded(chunk.0, chunk.1, UNOWNED_LOAD) {
                    write_all(&source, &tracking, &writes);
                } else {
                    tracing::warn!(?chunk, "a plugin wrote into a chunk that did not load");
                }
                pending.done(dimension, &writes);
            });
            continue;
        }
        let signals = target.signals.clone();
        worlds.schedule_at_world_chunk(world, chunk, move |region| {
            let updated = write_all(&source, &tracking, &writes);
            pending.done(dimension, &writes);
            for change in &updated {
                let at = ferrite_protocol::types::BlockPos::unpack(change.location);
                let _ = signals.send(Signal::FluidChange {
                    dimension,
                    x: at.x,
                    y: at.y,
                    z: at.z,
                });
            }
            region.queue_command_updates(&updated);
        });
    }
}

/// Makes the writes and shows them to the players there. Returns the changes that the neighbours
/// hear about.
fn write_all(source: &AnvilChunkSource, tracking: &Tracking, writes: &[BlockWrite]) -> Vec<Change> {
    let (mut shown, mut updated, mut filled) = (Vec::new(), Vec::new(), Vec::new());
    for write in writes {
        let [x, y, z] = write.position;
        let old = source.block(x, y, z);
        if write.expected.is_some_and(|expected| old != Some(expected)) {
            continue;
        }
        let changed =
            old != Some(write.state) && WorldBlocks::set_block(source, x, y, z, write.state) && {
                source.place_block_entity(write.position, write.state, None);
                true
            };
        if let Some(data) = &write.data
            && source.set_block_entity(write.position, data)
        {
            filled.push(write.position);
        }
        if !changed {
            continue;
        }
        let change = Change {
            location: ferrite_protocol::types::BlockPos::new(x, y, z).pack(),
            state: write.state,
        };
        shown.push(change);
        if write.updates {
            updated.push(change);
        }
    }
    super::commands_world::send_changes(&shown, source, tracking);
    for position in filled {
        super::region::broadcast_block_entity(source, tracking, source.dimension(), position);
    }
    updated
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_waiting_write_is_read_until_the_world_has_it() {
        let pending = PendingBlocks::default();
        let (world, at) = (Dimension::Nether, [1, 2, 3]);
        let write = |ticket| BlockWrite {
            position: at,
            state: 0,
            expected: None,
            updates: true,
            ticket,
            data: None,
        };
        assert_eq!(pending.get(world, at), None);
        let first = pending.add(world, at, 7);
        let second = pending.add(world, at, 9);
        assert_eq!(pending.get(world, at), Some(9));
        assert_eq!(pending.get(Dimension::Overworld, at), None);

        pending.done(world, &[write(first)]);
        assert_eq!(
            pending.get(world, at),
            Some(9),
            "the newer write still waits"
        );
        pending.done(world, &[write(second)]);
        assert_eq!(pending.get(world, at), None);
    }
}
