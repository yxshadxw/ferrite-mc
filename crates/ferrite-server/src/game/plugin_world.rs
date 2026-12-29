//! Blocks that plugins write.
//!
//! A plugin runs on the plugin host's thread, which owns no region. Its writes go to the region that
//! owns the chunk and appear there on its next tick. Until then [`PendingBlocks`] answers reads, so
//! that a plugin always sees what it just wrote.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use ferrite_nbt::{Compound, Tag};
use parking_lot::Mutex;
use tokio::sync::mpsc::UnboundedSender;

use super::anvil::AnvilChunkSource;
use super::block_container;
use super::commands_world::{Change, WorldBlocks};
use super::fx::FxMap;
use super::region::{Signal, Tracking};
use super::{ChunkPos, Dimension, DimensionRegistry, WorldId, Worlds};

/// One block a plugin wants to change.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockWrite {
    pub position: [i32; 3],
    /// `None` when only the block's data changes.
    pub state: Option<u32>,
    /// Only write while the block still has this state.
    pub expected: Option<u32>,
    /// Whether the neighbours hear about it.
    pub updates: bool,
    /// Which write of the position this is, for [`PendingBlocks::done`].
    pub ticket: u64,
    /// What changes in the data of the block.
    pub data: Option<DataWrite>,
}

/// A change to the data a block has besides its state, in the form vanilla saves it.
#[derive(Clone, Debug, PartialEq)]
pub enum DataWrite {
    /// All of it.
    Replace(Compound),
    /// These fields.
    Merge { set: Compound, remove: Vec<String> },
    /// What was and is now in some slots, as `plugin_menus` reads it.
    Items(serde_json::Value),
}

impl DataWrite {
    /// The data of the block `name` after this write.
    fn apply(&self, name: &str, data: &mut Option<Compound>) {
        match self {
            Self::Replace(all) => *data = Some(all.clone()),
            Self::Merge { set, remove } => {
                let data = data.get_or_insert_default();
                for field in remove {
                    data.shift_remove(field);
                }
                for (field, value) in set {
                    data.insert(field.clone(), value.clone());
                }
            }
            Self::Items(slots) => {
                let data = data.get_or_insert_default();
                let mut items = block_container::slots_of(data, name);
                super::plugin_menus::change_slots(&mut items, Some(slots));
                block_container::save_slots(data, name, &items);
            }
        }
    }
}

/// A block and the world it is in.
type Place = (Dimension, [i32; 3]);

/// Writes that no region has made yet.
#[derive(Default)]
pub struct PendingBlocks {
    /// The newest write of each block: its ticket and its state.
    waiting: Mutex<FxMap<Place, (u64, u32)>>,
    count: AtomicUsize,
    /// The writes of block data in their order. Held while one is made, so that a read has each
    /// write once: from here or from the world.
    data: Mutex<Vec<(Place, u64, DataWrite)>>,
    data_count: AtomicUsize,
    tickets: AtomicU64,
}

impl PendingBlocks {
    /// Whether the worlds have every write.
    pub fn is_empty(&self) -> bool {
        self.count.load(Ordering::Acquire) == 0 && self.data_count.load(Ordering::Acquire) == 0
    }

    /// Notes a write and returns its ticket.
    pub fn add(&self, dimension: Dimension, position: [i32; 3], state: u32) -> u64 {
        let ticket = self.tickets.fetch_add(1, Ordering::Relaxed) + 1;
        let mut waiting = self.waiting.lock();
        waiting.insert((dimension, position), (ticket, state));
        self.count.store(waiting.len(), Ordering::Release);
        ticket
    }

    /// Notes a write of block data and returns its ticket.
    pub fn add_data(&self, dimension: Dimension, position: [i32; 3], write: DataWrite) -> u64 {
        let ticket = self.tickets.fetch_add(1, Ordering::Relaxed) + 1;
        let mut waiting = self.data.lock();
        waiting.push(((dimension, position), ticket, write));
        self.data_count.store(waiting.len(), Ordering::Release);
        ticket
    }

    /// The name and the data of a block with all waiting writes.
    pub fn block(
        &self,
        source: &AnvilChunkSource,
        at: [i32; 3],
    ) -> Option<(&'static str, Option<Compound>)> {
        let place = (source.dimension(), at);
        let name = |state: Option<u32>| {
            let state = u16::try_from(state?).ok()?;
            Some(ferrite_data::blocks::state(state)?.0)
        };
        let waiting = self.data.lock();
        let there = name(source.block(at[0], at[1], at[2]));
        let written = (self.count.load(Ordering::Acquire) > 0)
            .then(|| self.waiting.lock().get(&place).copied())
            .flatten();
        let will_be = written.map_or(there, |(_, state)| name(Some(state)))?;
        // Another block starts without data, and what was written before it goes with the old one.
        let (mut data, since) = if there == Some(will_be) {
            let entity = source.block_entity(at[0], at[1], at[2]);
            (entity.map(|entity| entity.data), 0)
        } else {
            (None, written.map_or(0, |(ticket, _)| ticket))
        };
        for (_, _, write) in waiting
            .iter()
            .filter(|(of, ticket, _)| *of == place && *ticket > since)
        {
            write.apply(will_be, &mut data);
        }
        Some((will_be, data))
    }

    /// Makes a write of block data, which stops waiting in the same moment.
    fn make_data(&self, place: Place, ticket: u64, make: impl FnOnce()) {
        let mut waiting = self.data.lock();
        make();
        waiting.retain(|(of, other, _)| (*of, *other) != (place, ticket));
        self.data_count.store(waiting.len(), Ordering::Release);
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
        drop(waiting);
        if self.data_count.load(Ordering::Acquire) > 0 {
            let mut waiting = self.data.lock();
            waiting.retain(|(place, ticket, _)| {
                let done = |write: &BlockWrite| {
                    (dimension, write.position) == *place && write.ticket == *ticket
                };
                !writes.iter().any(done)
            });
            self.data_count.store(waiting.len(), Ordering::Release);
        }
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
                    write_all(&source, &tracking, &pending, &writes);
                } else {
                    tracing::warn!(?chunk, "a plugin wrote into a chunk that did not load");
                }
                pending.done(dimension, &writes);
            });
            continue;
        }
        let signals = target.signals.clone();
        worlds.schedule_at_world_chunk(world, chunk, move |region| {
            let updated = write_all(&source, &tracking, &pending, &writes);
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
fn write_all(
    source: &AnvilChunkSource,
    tracking: &Tracking,
    pending: &PendingBlocks,
    writes: &[BlockWrite],
) -> Vec<Change> {
    let (mut shown, mut updated, mut filled) = (Vec::new(), Vec::new(), Vec::new());
    for write in writes {
        let [x, y, z] = write.position;
        let old = source.block(x, y, z);
        if write.expected.is_some_and(|expected| old != Some(expected)) {
            continue;
        }
        if let Some(data) = &write.data {
            let place = (source.dimension(), write.position);
            pending.make_data(place, write.ticket, || {
                write_data(source, write.position, data)
            });
            // What is in a chest is nobody's business until it is opened.
            if !matches!(data, DataWrite::Items(_)) && !filled.contains(&write.position) {
                filled.push(write.position);
            }
        }
        let Some(state) = write.state.filter(|&state| old != Some(state)) else {
            continue;
        };
        if !WorldBlocks::set_block(source, x, y, z, state) {
            continue;
        }
        source.place_block_entity(write.position, state, None);
        let change = Change {
            location: ferrite_protocol::types::BlockPos::new(x, y, z).pack(),
            state,
        };
        shown.push(change);
        if write.updates {
            updated.push(change);
        }
    }
    super::commands_world::send_changes(&shown, source, tracking);
    for position in filled {
        let hidden = super::container::block_name(source, position)
            .is_some_and(|name| block_container::inventory_slots(name).is_some());
        if !hidden {
            super::region::broadcast_block_entity(source, tracking, source.dimension(), position);
        }
    }
    updated
}

fn write_data(source: &AnvilChunkSource, at: [i32; 3], write: &DataWrite) {
    match write {
        DataWrite::Replace(data) => {
            source.set_block_entity(at, data);
        }
        DataWrite::Items(slots) => super::plugin_menus::change_block_items(source, at, slots),
        DataWrite::Merge { set, .. } => {
            let changed = source.update_block_entity(at[0], at[1], at[2], |entity| {
                let Some(entity) = entity else {
                    return (false, false);
                };
                let mut data = Some(std::mem::take(&mut entity.data));
                write.apply("", &mut data);
                entity.data = data.unwrap_or_default();
                (true, true)
            });
            if !matches!(changed, Ok(true))
                && let Some(state) = source.block(at[0], at[1], at[2])
            {
                source.place_block_entity(at, state, Some(&Tag::Compound(set.clone())));
            }
        }
    }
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
            state: Some(0),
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

    #[test]
    fn waiting_data_is_read_on_top_of_what_the_world_has() {
        let source = AnvilChunkSource::new_memory();
        assert!(source.ensure_chunk_loaded(0, 0, Duration::from_secs(10)));
        let place = (source.dimension(), [1, 70, 1]);
        let (world, at) = place;
        let state = |name: &str| u32::from(ferrite_data::blocks::default_state(name).unwrap());
        let field = |name: &str, value: i32| Compound::from_iter([(name.into(), Tag::Int(value))]);
        let read = |pending: &PendingBlocks, name: &str| {
            let (_, data) = pending.block(&source, at).unwrap();
            data.and_then(|data| data.get(name).cloned())
        };
        assert!(WorldBlocks::set_block(
            &*source,
            1,
            70,
            1,
            state("minecraft:chest")
        ));
        source.place_block_entity(
            at,
            state("minecraft:chest"),
            Some(&Tag::Compound(field("a", 1))),
        );

        let pending = PendingBlocks::default();
        let merge = DataWrite::Merge {
            set: field("b", 2),
            remove: vec!["a".into()],
        };
        let ticket = pending.add_data(world, at, merge.clone());
        assert_eq!(read(&pending, "a"), None);
        assert_eq!(read(&pending, "b"), Some(Tag::Int(2)));
        assert!(!pending.is_empty());

        // The region makes the write: the answer stays, now from the world.
        pending.make_data(place, ticket, || write_data(&source, at, &merge));
        assert!(pending.is_empty());
        assert_eq!(read(&pending, "a"), None);
        assert_eq!(read(&pending, "b"), Some(Tag::Int(2)));

        // Another block has none of it, only what was written after it.
        pending.add(world, at, state("minecraft:barrel"));
        assert_eq!(pending.block(&source, at).unwrap().0, "minecraft:barrel");
        assert_eq!(read(&pending, "b"), None);
        pending.add_data(world, at, DataWrite::Replace(field("c", 3)));
        assert_eq!(read(&pending, "c"), Some(Tag::Int(3)));
    }
}
