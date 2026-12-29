//! Region-bounded fluid access to loaded chunk columns.
use super::{
    anvil::AnvilChunkSource,
    fx::{FxMap, FxSet},
    region::{Signal, Tracking},
};
use ferrite_fluid::FluidWorld;
use ferrite_net::game::Outbound;
use ferrite_protocol::{
    VarInt, encode_packet,
    packets::play::{BlockUpdate, SectionBlocksUpdate},
    types::BlockPos,
};
use ferrite_region::ChunkPos;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    sync::Arc,
};
use tokio::sync::mpsc::UnboundedSender;

type CachedChunkSlot = Option<((i32, i32), Arc<ferrite_world::Chunk>)>;

/// The block updates one chunk collected this tick. Fan-out happens once at flush time under a
/// single `tracking` lock, encoding each update only when the chunk has viewers and
/// pre-framing each chunk's updates into one `SharedFramedBytes` buffer when the server's
/// shared compression encoder is active.
#[derive(Default)]
struct ChunkBatch {
    updates: Vec<([i32; 3], u32)>,
}

/// A section and its changed blocks: the place inside it and the new state.
type SectionChanges = ([i32; 3], Vec<(u16, u32)>);

/// `ChunkHolder.broadcastChanges`: the changes of one tick section by section, the last state of
/// each block only. A section with a single change sends a plain block update.
pub(super) fn for_each_update(changes: &[([i32; 3], u32)], mut send: impl FnMut(BlockUpdates)) {
    let mut sections: Vec<SectionChanges> = Vec::new();
    let mut places: FxMap<([i32; 3], u16), usize> = FxMap::default();
    let mut index: FxMap<[i32; 3], usize> = FxMap::default();
    for &(at, state) in changes {
        let section = at.map(|axis| axis >> 4);
        let place = SectionBlocksUpdate::relative(at);
        let slot = *index.entry(section).or_insert_with(|| {
            sections.push((section, Vec::new()));
            sections.len() - 1
        });
        let blocks = &mut sections[slot].1;
        match places.entry((section, place)) {
            std::collections::hash_map::Entry::Occupied(seen) => {
                blocks[*seen.get()].1 = state;
            }
            std::collections::hash_map::Entry::Vacant(new) => {
                new.insert(blocks.len());
                blocks.push((place, state));
            }
        }
    }
    for (section, blocks) in sections {
        let update = SectionBlocksUpdate { section, blocks };
        if let [_] = update.blocks[..] {
            for (at, state) in update.changes() {
                send(BlockUpdates::One(BlockUpdate {
                    location: BlockPos::new(at[0], at[1], at[2]).pack(),
                    block_state: VarInt(state as i32),
                }));
            }
        } else {
            send(BlockUpdates::Section(update));
        }
    }
}

/// One packet of [`for_each_update`].
pub(super) enum BlockUpdates {
    One(BlockUpdate),
    Section(SectionBlocksUpdate),
}

impl BlockUpdates {
    fn encode(&self, buf: &mut Vec<u8>) {
        match self {
            Self::One(update) => encode_packet(update, buf),
            Self::Section(update) => encode_packet(update, buf),
        }
    }
}

/// Sends the changes to everyone who has their chunks loaded.
pub(super) fn broadcast_updates(
    tracking: &super::region::ChunkObservers,
    world: super::WorldId,
    changes: &[([i32; 3], u32)],
) {
    for_each_update(changes, |update| {
        let (chunk, message) = match &update {
            BlockUpdates::One(update) => {
                let at = BlockPos::unpack(update.location);
                ((at.x >> 4, at.z >> 4), ferrite_net::game::packet(update))
            }
            BlockUpdates::Section(update) => (
                (update.section[0], update.section[2]),
                ferrite_net::game::packet(update),
            ),
        };
        super::region::broadcast_tracked_chunk(tracking, world, chunk, &message);
    });
}

/// Per-tick chunk read cache backed by shared [`Arc<ferrite_world::Chunk>`] handles and an
/// 8x8 direct-mapped slot front-cache so neighbor and entity lookups skip hashing.
pub(super) struct ChunkReadCache {
    slots: [CachedChunkSlot; 64],
    chunks: FxMap<(i32, i32), Arc<ferrite_world::Chunk>>,
}

impl Default for ChunkReadCache {
    fn default() -> Self {
        Self {
            slots: std::array::from_fn(|_| None),
            chunks: FxMap::default(),
        }
    }
}

impl ChunkReadCache {
    #[inline]
    pub(super) fn clear(&mut self) {
        if self.chunks.is_empty() {
            return;
        }
        self.slots.fill(None);
        self.chunks.clear();
    }

    #[inline]
    fn slot_index(cx: i32, cz: i32) -> usize {
        ((cx & 7) | ((cz & 7) << 3)) as usize
    }

    pub(super) fn chunk_arc(
        &mut self,
        source: &AnvilChunkSource,
        cx: i32,
        cz: i32,
    ) -> Option<&Arc<ferrite_world::Chunk>> {
        let idx = Self::slot_index(cx, cz);
        if !self.slots[idx]
            .as_ref()
            .is_some_and(|(k, _)| *k == (cx, cz))
        {
            let arc = match self.chunks.entry((cx, cz)) {
                std::collections::hash_map::Entry::Occupied(cached) => Arc::clone(cached.get()),
                std::collections::hash_map::Entry::Vacant(slot) => {
                    let loaded = source.chunk_arc(cx, cz)?;
                    slot.insert(Arc::clone(&loaded));
                    loaded
                }
            };
            self.slots[idx] = Some(((cx, cz), arc));
        }
        self.slots[idx].as_ref().map(|(_, c)| c)
    }

    #[inline]
    pub(super) fn block(
        &mut self,
        source: &AnvilChunkSource,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<u32> {
        let cx = x >> 4;
        let cz = z >> 4;
        self.chunk_arc(source, cx, cz)?
            .block((x & 15) as u8, y, (z & 15) as u8)
    }

    #[inline]
    pub(super) fn blocks_y3(
        &mut self,
        source: &AnvilChunkSource,
        x: i32,
        y0: i32,
        y1: i32,
        y2: i32,
        z: i32,
    ) -> (Option<u16>, u16, u16) {
        let cx = x >> 4;
        let cz = z >> 4;
        let Some(chunk) = self.chunk_arc(source, cx, cz) else {
            return (None, 0, 0);
        };
        let lx = (x & 15) as u8;
        let lz = (z & 15) as u8;
        let b0 = chunk.block(lx, y0, lz).and_then(|s| u16::try_from(s).ok());
        let b1 = if y1 == y0 {
            b0.unwrap_or(0)
        } else {
            chunk
                .block(lx, y1, lz)
                .and_then(|s| u16::try_from(s).ok())
                .unwrap_or(0)
        };
        let b2 = if y2 == y0 {
            b0.unwrap_or(0)
        } else if y2 == y1 {
            b1
        } else {
            chunk
                .block(lx, y2, lz)
                .and_then(|s| u16::try_from(s).ok())
                .unwrap_or(0)
        };
        (b0, b1, b2)
    }

    #[inline]
    pub(super) fn heightmap_y(
        &mut self,
        source: &AnvilChunkSource,
        x: i32,
        z: i32,
        kind: ferrite_world::HeightmapKind,
    ) -> Option<i32> {
        let cx = x >> 4;
        let cz = z >> 4;
        let stored =
            self.chunk_arc(source, cx, cz)?
                .height(kind, (x & 15) as u8, (z & 15) as u8)?;
        Some(i32::from(stored) + source.dimension().min_y() - 1)
    }

    pub(super) fn invalidate(&mut self, cx: i32, cz: i32) {
        let idx = Self::slot_index(cx, cz);
        if self.slots[idx]
            .as_ref()
            .is_some_and(|(k, _)| *k == (cx, cz))
        {
            self.slots[idx] = None;
        }
        self.chunks.remove(&(cx, cz));
    }
}

pub(super) struct RegionFluidWorld<'a, H = std::collections::hash_map::RandomState> {
    pub(super) source: &'a AnvilChunkSource,
    held: &'a HashMap<ChunkPos, usize, H>,
    tracking: &'a Tracking,
    chunks: RefCell<ChunkReadCache>,
    water_conversion: bool,
    lava_conversion: bool,
    /// The `spread_vines` game rule, read by the random-tick vine handler.
    spread_vines: bool,
    /// Where cross-region placements and redstone wakes are handed to the world loop.
    pub(super) signals: Option<&'a UnboundedSender<Signal>>,
    /// Blocks flowing water destroyed (`WaterFluid.beforeDestroyingBlock` drops their loot).
    pub(super) washed: Vec<([i32; 3], u16)>,
    /// Every block written, with what was there before.
    pub(super) flowed: Vec<([i32; 3], u16)>,
    /// See [`FluidWorld::missed`].
    missed: Vec<ferrite_fluid::Position>,
    /// Where still water formed: a bubble column may rise there.
    pub(super) sources: Vec<[i32; 3]>,
    /// When set, block updates are queued per viewer and sent as one batch by [`Self::flush_updates`].
    batch_updates: bool,
    chunk_batches: FxMap<(i32, i32), ChunkBatch>,
    dirty_chunks: FxSet<(i32, i32)>,
    write_gen: u32,
    /// Single-entry cache for [`Self::owns`] so consecutive lookups in the same chunk skip
    /// `HashMap` probing.
    last_owned: Cell<(i32, i32, bool)>,
    /// The block-ticking chunks when some held chunk is frozen (outside the simulation
    /// distance); `None` means every held chunk ticks.
    block_ticking: Option<&'a FxSet<ChunkPos>>,
    /// Plugins that decide about what blocks do by themselves.
    natural: Option<&'a super::plugin_blocks::BlockGuard>,
}
impl<H> RegionFluidWorld<'_, H> {
    pub(super) fn recycle_cache(&mut self) {
        let mut cache = std::mem::take(self.chunks.get_mut());
        cache.clear();
        FLUID_CHUNK_CACHE_POOL.with(|pool| {
            let mut pool = pool.borrow_mut();
            if pool.len() < 4 {
                pool.push(cache);
            }
        });
    }
}

thread_local! {
    static FLUID_CHUNK_CACHE_POOL: RefCell<Vec<ChunkReadCache>> = const { RefCell::new(Vec::new()) };
}

impl<'a, H: std::hash::BuildHasher> RegionFluidWorld<'a, H> {
    pub fn new(
        source: &'a AnvilChunkSource,
        held: &'a HashMap<ChunkPos, usize, H>,
        tracking: &'a Tracking,
    ) -> Self {
        Self::with_source_rules(source, held, tracking, true, false)
    }
    pub fn with_source_rules(
        source: &'a AnvilChunkSource,
        held: &'a HashMap<ChunkPos, usize, H>,
        tracking: &'a Tracking,
        water_conversion: bool,
        lava_conversion: bool,
    ) -> Self {
        let cache = FLUID_CHUNK_CACHE_POOL
            .with(|pool| pool.borrow_mut().pop())
            .unwrap_or_default();
        Self {
            source,
            held,
            tracking,
            chunks: RefCell::new(cache),
            water_conversion,
            lava_conversion,
            spread_vines: true,
            signals: None,
            washed: Vec::new(),
            flowed: Vec::new(),
            missed: Vec::new(),
            sources: Vec::new(),
            batch_updates: false,
            chunk_batches: FxMap::default(),
            dirty_chunks: FxSet::default(),
            write_gen: 0,
            last_owned: Cell::new((i32::MIN, i32::MIN, false)),
            block_ticking: None,
            natural: None,
        }
    }
    /// Restricts schedulers that ask [`Self::ticking`] to the block-ticking chunks.
    pub fn with_ticking(mut self, ticking: &'a super::chunk_level::TickingChunks) -> Self {
        self.block_ticking = ticking.block_set();
        self
    }
    /// Lets plugins decide about what blocks do by themselves.
    pub fn with_plugins(mut self, natural: Option<&'a super::plugin_blocks::BlockGuard>) -> Self {
        self.natural = natural;
        self
    }
    #[inline]
    pub(super) fn asks_plugins(&self) -> bool {
        self.natural.is_some()
    }
    /// What the plugins say to `question`. They may have changed blocks, so nothing read
    /// before counts any more.
    pub(super) fn decide<T>(
        &mut self,
        otherwise: T,
        question: impl FnOnce(&super::plugin_blocks::BlockGuard) -> T,
    ) -> T {
        let Some(natural) = self.natural else {
            return otherwise;
        };
        let answer = question(natural);
        self.chunks.get_mut().clear();
        self.write_gen = self.write_gen.wrapping_add(1);
        answer
    }
    /// Whether the column at `(x, z)` is block ticking (inside the simulation distance + 1).
    #[inline]
    pub(super) fn ticking(&self, x: i32, z: i32) -> bool {
        self.block_ticking
            .is_none_or(|set| set.contains(&ChunkPos(x.div_euclid(16), z.div_euclid(16))))
    }
    #[inline]
    pub(super) fn write_gen(&self) -> u32 {
        self.write_gen
    }
    /// Queues fluid block updates per viewer instead of sending one message per block.
    pub fn with_batched_updates(mut self) -> Self {
        self.batch_updates = true;
        self
    }
    /// Sends the queued fluid block updates as one batch per viewer (or one zero-copy
    /// `SharedFramedBytes` per chunk when the server's shared wire encoder is configured).
    pub fn flush_updates(&mut self) {
        if !self.dirty_chunks.is_empty() {
            let coords: Vec<(i32, i32)> = self.dirty_chunks.drain().collect();
            if let Err(error) = self.source.reencode_dirty_chunks(&coords) {
                tracing::warn!(%error, "deferred fluid chunk re-encode failed");
            }
        }
        self.recycle_cache();
        let batches = std::mem::take(&mut self.chunk_batches);
        if batches.is_empty() {
            return;
        }
        let world_id = self.source.world_id();
        if let Some(encoder) = self.source.shared_encoder_if_configured() {
            // Encode all per-chunk batches before acquiring the global tracking mutex so lock
            // hold time is strictly bounded to channel sends.
            thread_local! {
                static FRAMED_SCRATCH: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
            }
            let mut encoded = FRAMED_SCRATCH.with(|cell| {
                let mut framed_buf = cell.borrow_mut();
                let mut encoded = Vec::with_capacity(batches.len());
                let mut raw_buf = Vec::new();
                for (chunk, batch) in batches {
                    if batch.updates.is_empty() {
                        continue;
                    }
                    framed_buf.clear();
                    for_each_update(&batch.updates, |update| {
                        raw_buf.clear();
                        update.encode(&mut raw_buf);
                        encoder.encode(&raw_buf, &mut framed_buf);
                    });
                    encoded.push((chunk, Arc::from(framed_buf.as_slice())));
                }
                encoded
            });
            if encoded.is_empty() {
                return;
            }
            if encoded.len() == 1 {
                let (chunk, shared) = encoded.pop().unwrap();
                let observers = self.tracking.lock().unwrap();
                for uuid in observers.viewers_of(world_id, chunk) {
                    if let Some((_, _, outbound)) = observers.get(uuid) {
                        let _ = outbound.send(Outbound::SharedFramedBytes(Arc::clone(&shared)));
                    }
                }
                return;
            }
            // Group multi-chunk updates per viewer so each viewer pays 1 `observers.get` lookup
            // and 1 outbound mutex lock/wakeup instead of `O(chunks)` per tick.
            // Keep the per-viewer lists alive across ticks so their map entries and Vec
            // capacities are reused; at 800 viewers draining the map allocated 800 Vecs a tick.
            type ViewerChunks = (FxMap<uuid::Uuid, Vec<Arc<[u8]>>>, Vec<uuid::Uuid>);
            thread_local! {
                static VIEWER_CHUNKS: RefCell<ViewerChunks> =
                    RefCell::new((FxMap::default(), Vec::new()));
            }
            VIEWER_CHUNKS.with(|cell| {
                let mut state = cell.borrow_mut();
                let (per_viewer, active) = &mut *state;
                active.clear();
                let observers = self.tracking.lock().unwrap();
                for (chunk, shared) in encoded {
                    for &uuid in observers.viewers_of(world_id, chunk) {
                        let chunks = per_viewer.entry(uuid).or_default();
                        if chunks.is_empty() {
                            active.push(uuid);
                        }
                        chunks.push(Arc::clone(&shared));
                    }
                }
                for &uuid in active.iter() {
                    if let Some(chunks) = per_viewer.get_mut(&uuid) {
                        if let Some((_, _, outbound)) = observers.get(&uuid) {
                            if chunks.len() == 1 {
                                let _ = outbound
                                    .send(Outbound::SharedFramedBytes(chunks.pop().unwrap()));
                            } else {
                                let batch = std::mem::take(chunks);
                                let _ = outbound.send(Outbound::SharedFramedBatch(batch));
                            }
                        }
                        chunks.clear();
                    }
                }
                if per_viewer.len() > active.len().saturating_add(256) {
                    per_viewer.retain(|key, _| active.contains(key));
                }
            });
            return;
        }
        let observers = self.tracking.lock().unwrap();
        let mut per_viewer: FxMap<uuid::Uuid, Vec<Arc<[u8]>>> = FxMap::default();
        thread_local! {
            static RAW_PACKET: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
        }
        for (chunk, batch) in batches {
            if batch.updates.is_empty() {
                continue;
            }
            let viewers = observers.viewers_of(world_id, chunk);
            if viewers.is_empty() {
                continue;
            }
            let packets: Vec<Arc<[u8]>> = RAW_PACKET.with(|cell| {
                let mut buf = cell.borrow_mut();
                let mut packets = Vec::new();
                for_each_update(&batch.updates, |update| {
                    buf.clear();
                    update.encode(&mut buf);
                    packets.push(Arc::from(buf.as_slice()));
                });
                packets
            });
            for &uuid in viewers {
                per_viewer
                    .entry(uuid)
                    .or_default()
                    .extend(packets.iter().cloned());
            }
        }
        for (uuid, packets) in per_viewer {
            if let Some((_, _, outbound)) = observers.get(&uuid) {
                let _ = outbound.send(Outbound::Batch(packets));
            }
        }
    }
    /// Lets the world hand cross-region writes to the chunk owner instead of dropping them.
    pub fn with_signals(mut self, signals: &'a UnboundedSender<Signal>) -> Self {
        self.signals = Some(signals);
        self
    }
    /// Sets the `spread_vines` game rule for random ticks.
    pub fn with_spread_vines(mut self, spread_vines: bool) -> Self {
        self.spread_vines = spread_vines;
        self
    }
    pub(super) fn brightness(&self, x: i32, y: i32, z: i32) -> u8 {
        if self.owns(x, z) {
            self.source.light_level(x, y, z).unwrap_or(0)
        } else {
            0
        }
    }
    pub(super) fn daylight(&self, [x, y, z]: [i32; 3], inverted: bool) -> u8 {
        if self.owns(x, z) {
            self.source.daylight(x, y, z, inverted).unwrap_or(0)
        } else {
            0
        }
    }
    #[inline]
    pub(super) fn owns(&self, x: i32, z: i32) -> bool {
        let cx = x >> 4;
        let cz = z >> 4;
        let (lx, lz, owned) = self.last_owned.get();
        if lx == cx && lz == cz {
            return owned;
        }
        let res = self.held.contains_key(&ChunkPos(cx, cz));
        self.last_owned.set((cx, cz, res));
        res
    }
    pub(super) fn spread_vines(&self) -> bool {
        self.spread_vines
    }
    pub(super) fn read_block_opt(&self, x: i32, y: i32, z: i32) -> Option<u32> {
        self.chunks.borrow_mut().block(self.source, x, y, z)
    }
    pub(super) fn heightmap_y(
        &self,
        x: i32,
        z: i32,
        kind: ferrite_world::HeightmapKind,
    ) -> Option<i32> {
        self.chunks
            .borrow_mut()
            .heightmap_y(self.source, x, z, kind)
    }
    pub(super) fn cached_chunk_arc(&self, cx: i32, cz: i32) -> Option<Arc<ferrite_world::Chunk>> {
        self.chunks
            .borrow_mut()
            .chunk_arc(self.source, cx, cz)
            .cloned()
    }
}
impl<H: std::hash::BuildHasher> FluidWorld for RegionFluidWorld<'_, H> {
    fn block(&self, x: i32, y: i32, z: i32) -> u32 {
        // A loaded chunk another region owns is still the authoritative world state. Reading
        // it is safe and lets a fluid decide to spread across the boundary; only writes move
        // through the region scheduler.
        if let Some(state) = self.read_block_opt(x, y, z) {
            return state;
        }
        static STONE: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
        *STONE.get_or_init(|| {
            u32::from(ferrite_data::blocks::default_state("stone").expect("vanilla stone"))
        })
    }
    fn static_collision_shape(&self, x: i32, y: i32, z: i32) -> Option<&'static [[f64; 6]]> {
        static FULL_CUBE: [[f64; 6]; 1] = [[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]];
        let state = self.block(x, y, z);
        match u16::try_from(state) {
            Ok(id) if usize::from(id) < ferrite_data::block_props::STATE_COUNT => {
                Some(ferrite_data::block_props::collision_shape(id))
            }
            _ => Some(&FULL_CUBE),
        }
    }
    fn is_stable_source_water(&self, x: i32, y: i32, z: i32) -> bool {
        // Interior locations keep all five reads in one chunk, so one cache lookup and one
        // `Arc` clone replace five `read_block_opt` calls. Chunk-edge sources take the generic
        // path (false only means "not proven stable", never "not stable").
        let lx = x & 15;
        let lz = z & 15;
        if lx == 0 || lx == 15 || lz == 0 || lz == 15 {
            return false;
        }
        let Some(below) = y.checked_sub(1) else {
            return false;
        };
        // Keep the cache borrow instead of cloning the `Arc<Chunk>` on every source-water tick.
        let mut cache = self.chunks.borrow_mut();
        let Some(chunk) = cache.chunk_arc(self.source, x >> 4, z >> 4) else {
            return false;
        };
        // One byte table answers the whole source-water predicate per neighbour instead of
        // resolving the state's props and the liquid table separately for each of the five.
        static SOURCE_WATER: std::sync::OnceLock<Box<[bool]>> = std::sync::OnceLock::new();
        let source_water = SOURCE_WATER.get_or_init(|| {
            (0..ferrite_data::block_props::STATE_COUNT)
                .map(|index| {
                    let state = index as u32;
                    let fluid = ferrite_fluid::fluid_state(state);
                    fluid.kind == ferrite_fluid::FluidKind::Water
                        && fluid.source
                        && ferrite_fluid::is_liquid_block(state)
                })
                .collect::<Vec<_>>()
                .into_boxed_slice()
        });
        let is_source = |state: u32| source_water.get(state as usize).copied().unwrap_or(false);
        let at =
            |xx: i32, yy: i32, zz: i32| chunk.block(xx as u8, yy, zz as u8).is_some_and(is_source);
        at(lx, below, lz)
            && at(lx, y, lz - 1)
            && at(lx, y, lz + 1)
            && at(lx - 1, y, lz)
            && at(lx + 1, y, lz)
    }
    fn set_block(&mut self, x: i32, y: i32, z: i32, state: u32) {
        if !self.owns(x, z) {
            // Folia ownership: only the owning region writes its chunks. A placement into a
            // loaded neighbour is handed to that region through the world loop.
            if let (Some(signals), Some(expected)) = (self.signals, self.read_block_opt(x, y, z)) {
                let _ = signals.send(Signal::FluidPlace {
                    dimension: self.source.dimension(),
                    x,
                    y,
                    z,
                    expected,
                    state,
                });
            }
            return;
        }
        let Some(old) = self.read_block_opt(x, y, z) else {
            return;
        };
        if old == state {
            return;
        }
        let cx = x >> 4;
        let cz = z >> 4;
        // Release our cached `Arc<Chunk>` BEFORE mutating so `Arc::make_mut` inside
        // `compare_set_block*` sees `strong_count == 1` and mutates the dirty chunk in place
        // instead of deep-cloning all 24 chunk sections on every fluid write.
        self.chunks.get_mut().invalidate(cx, cz);
        let write_res = if self.batch_updates {
            self.source
                .compare_set_block_deferred(x, y, z, Some(old), state)
        } else {
            self.source.compare_set_block(x, y, z, Some(old), state)
        };
        if let Err(error) = write_res {
            tracing::warn!(x,y,z,%error,"fluid block update failed");
            return;
        }
        if self.batch_updates {
            self.dirty_chunks.insert((cx, cz));
        }
        self.write_gen = self.write_gen.wrapping_add(1);
        if self.batch_updates
            && let Ok(old) = u16::try_from(old)
        {
            self.flowed.push(([x, y, z], old));
            let told = super::redstone::told_of_leaving([x, y, z], old);
            self.missed
                .extend(told.into_iter().map(|[x, y, z]| (x, y, z)));
        }
        // `WaterFluid.beforeDestroyingBlock`: water that takes the place of a plant, torch,
        // button or similar block drops what it would have dropped when broken. Lava only
        // burns it, and waterlogging keeps the block.
        if ferrite_fluid::fluid_state(old).kind == ferrite_fluid::FluidKind::Empty
            && ferrite_fluid::is_liquid_block(state)
            && ferrite_fluid::fluid_state(state).kind == ferrite_fluid::FluidKind::Water
            && let Ok(old_id) = u16::try_from(old)
            && usize::from(old_id) < ferrite_data::blocks::STATE_COUNT
            && !ferrite_data::block_props::get(old_id).is_air
        {
            self.washed.push(([x, y, z], old_id));
        }
        if super::neighbors::is_still_water(state) {
            self.sources.push([x, y, z]);
        }
        let chunk = (x.div_euclid(16), z.div_euclid(16));
        if self.batch_updates {
            self.chunk_batches
                .entry(chunk)
                .or_default()
                .updates
                .push(([x, y, z], state));
        } else {
            let packet = BlockUpdate {
                location: BlockPos::new(x, y, z).pack(),
                block_state: VarInt(state as i32),
            };
            let message = ferrite_net::game::packet(&packet);
            let Outbound::Packet(bytes) = message else {
                return;
            };
            super::region::broadcast_tracked_chunk(
                &self.tracking.lock().unwrap(),
                self.source.world_id(),
                chunk,
                &Outbound::Packet(bytes),
            );
        }
    }
    fn ultrawarm(&self) -> bool {
        self.source.dimension().shape() == super::dimension::Dimension::Nether
    }
    fn lava_conversion(&self) -> bool {
        self.lava_conversion
    }
    fn water_conversion(&self) -> bool {
        self.water_conversion
    }
    fn flows(&mut self, from: ferrite_fluid::Position, to: ferrite_fluid::Position) -> bool {
        self.decide(true, |plugins| {
            plugins.flows([from.0, from.1, from.2], [to.0, to.1, to.2])
        })
    }
    fn forms(&mut self, at: ferrite_fluid::Position, state: u32) -> Option<u32> {
        let at = [at.0, at.1, at.2];
        self.decide(Some(state), |plugins| {
            plugins.turns("block_form", at, at, state)
        })
    }
    fn owns(&self, x: i32, z: i32) -> bool {
        RegionFluidWorld::owns(self, x, z)
    }
    fn missed(&mut self) -> Vec<ferrite_fluid::Position> {
        std::mem::take(&mut self.missed)
    }

    fn ticking(&self, x: i32, z: i32) -> bool {
        RegionFluidWorld::ticking(self, x, z)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrite_fluid::FluidWorld;
    use std::{
        collections::HashMap,
        sync::{Arc, Mutex},
    };

    #[tokio::test]
    async fn fluid_world_uses_dimension_and_source_conversion_rules() {
        use super::super::dimension::Dimension;

        let overworld = AnvilChunkSource::new_memory_dimension(None, Dimension::Overworld);
        let nether = AnvilChunkSource::new_memory_dimension(None, Dimension::Nether);
        let held = HashMap::new();
        let tracking = Tracking::default();
        let normal = RegionFluidWorld::with_source_rules(&overworld, &held, &tracking, false, true);
        let hot = RegionFluidWorld::with_source_rules(&nether, &held, &tracking, true, false);

        assert!(!normal.ultrawarm());
        assert!(hot.ultrawarm());
        assert!(!normal.water_conversion());
        assert!(normal.lava_conversion());
        assert!(hot.water_conversion());
        assert!(!hot.lava_conversion());
        assert_eq!(
            ferrite_fluid::tick_delay(ferrite_fluid::FluidKind::Lava, normal.ultrawarm()),
            30
        );
        assert_eq!(
            ferrite_fluid::tick_delay(ferrite_fluid::FluidKind::Lava, hot.ultrawarm()),
            10
        );
    }
    #[tokio::test]
    async fn missing_and_unowned_chunks_are_solid_and_not_loaded() {
        let source = super::super::anvil::AnvilChunkSource::new_memory();
        let held = HashMap::from([(ferrite_region::ChunkPos(0, 0), 1)]);
        let tracking = Tracking::default();
        let mut world = RegionFluidWorld::new(&source, &held, &tracking);
        let stone = u32::from(ferrite_data::blocks::default_state("stone").unwrap());
        assert_eq!(world.block(0, 65, 0), stone);
        assert_eq!(world.block(16, 65, 0), stone);
        world.set_block(16, 65, 0, 0);
        assert_eq!(source.block(16, 65, 0), None);
        // A previously loaded but unheld cached chunk must remain inaccessible.
        loop {
            if let Some(result) = source.get(1, 0, 0) {
                result.unwrap();
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let before = source.block(16, 65, 0).unwrap();
        // A loaded neighbour is readable as a snapshot, but still not writable by this region.
        assert_eq!(world.block(16, 65, 0), before);
        world.set_block(
            16,
            65,
            0,
            u32::from(ferrite_data::blocks::default_state("water").unwrap()),
        );
        assert_eq!(source.block(16, 65, 0), Some(before));
    }
    #[tokio::test]
    async fn interior_ocean_source_is_stable_with_one_chunk_lookup() {
        let source = super::super::anvil::AnvilChunkSource::new_memory();
        loop {
            if let Some(result) = source.get(0, 0, 0) {
                result.unwrap();
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let water = u32::from(ferrite_data::blocks::default_state("water").unwrap());
        for x in 7..=9 {
            for z in 7..=9 {
                source.set_block(x, 65, z, water).unwrap();
            }
        }
        source.set_block(8, 64, 8, water).unwrap();
        let held = HashMap::from([(ChunkPos(0, 0), 1)]);
        let tracking = Tracking::default();
        let world = RegionFluidWorld::new(&source, &held, &tracking);

        assert!(world.is_stable_source_water(8, 65, 8));
        assert!(
            !world.is_stable_source_water(15, 65, 8),
            "chunk-edge sources defer to the generic neighbour scan"
        );
    }

    #[tokio::test]
    async fn water_that_replaces_a_plant_records_it_for_its_drops() {
        let source = super::super::anvil::AnvilChunkSource::new_memory();
        loop {
            if let Some(result) = source.get(0, 0, 0) {
                result.unwrap();
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let held = HashMap::from([(ferrite_region::ChunkPos(0, 0), 1)]);
        let tracking = Tracking::default();
        let id = |name: &str| u32::from(ferrite_data::blocks::default_state(name).unwrap());
        source.set_block(1, 65, 1, id("oak_sapling")).unwrap();
        source.set_block(2, 65, 1, id("oak_sapling")).unwrap();
        let mut world = RegionFluidWorld::new(&source, &held, &tracking);
        world.set_block(1, 65, 1, id("water"));
        // Lava only burns the plant: no drops.
        world.set_block(2, 65, 1, id("lava"));
        // Replacing air (or flowing water) over water records nothing.
        world.set_block(3, 65, 1, id("water"));
        assert_eq!(world.washed, vec![([1, 65, 1], id("oak_sapling") as u16)]);
    }
    #[tokio::test]
    async fn fluid_tick_never_loads_unheld_neighbor() {
        let source = super::super::anvil::AnvilChunkSource::new_memory();
        loop {
            if let Some(result) = source.get(0, 0, 0) {
                result.unwrap();
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let water = u32::from(ferrite_data::blocks::default_state("water").unwrap());
        let stone = u32::from(ferrite_data::blocks::default_state("stone").unwrap());
        source.set_block(15, 65, 0, water).unwrap();
        source.set_block(15, 64, 0, stone).unwrap();
        assert_eq!(source.block(16, 65, 0), None);
        let held = HashMap::from([(ChunkPos(0, 0), 1)]);
        let tracking = Tracking::default();
        let mut world = RegionFluidWorld::new(&source, &held, &tracking);
        let mut ticks = ferrite_fluid::FluidTicks::default();
        ticks.schedule((15, 65, 0), 0);
        ticks.run_until(&mut world, 20);
        assert_eq!(source.block(16, 65, 0), None);
        assert_eq!(world.block(16, 65, 0), stone);
    }

    #[tokio::test]
    async fn cross_region_fluid_writes_are_handed_off() {
        let source = super::super::anvil::AnvilChunkSource::new_memory();
        loop {
            if let Some(result) = source.get(1, 0, 0) {
                result.unwrap();
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let before = source.block(16, 65, 0).unwrap();
        let held = HashMap::from([(ferrite_region::ChunkPos(0, 0), 1)]);
        let tracking = Tracking::default();
        let (signals, mut received) = tokio::sync::mpsc::unbounded_channel();
        let mut world = RegionFluidWorld::new(&source, &held, &tracking).with_signals(&signals);
        let water = u32::from(ferrite_data::blocks::default_state("water").unwrap());
        world.set_block(16, 65, 0, water);
        assert_eq!(source.block(16, 65, 0), Some(before));
        match received.try_recv().expect("hand-off signal") {
            Signal::FluidPlace {
                dimension,
                x,
                y,
                z,
                expected,
                state,
            } => {
                assert_eq!(dimension, source.dimension());
                assert_eq!(expected, before);
                assert_eq!((x, y, z, state), (16, 65, 0, water));
            }
            _ => panic!("unexpected hand-off signal"),
        }
    }

    async fn two_loaded_chunks() -> Arc<AnvilChunkSource> {
        let source = AnvilChunkSource::new_memory();
        for chunk in [0, 1] {
            loop {
                if let Some(result) = source.get(chunk, 0, 0) {
                    result.unwrap();
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        }
        let water = u32::from(ferrite_data::blocks::default_state("water").unwrap());
        let stone = u32::from(ferrite_data::blocks::default_state("stone").unwrap());
        let air = u32::from(ferrite_data::blocks::default_state("air").unwrap());
        for x in 12..=20 {
            source.set_block(x, 64, 0, stone).unwrap();
            source.set_block(x, 65, 0, air).unwrap();
        }
        source.set_block(15, 65, 0, water).unwrap();
        source
    }

    #[tokio::test]
    async fn delayed_fluid_handoff_does_not_overwrite_a_new_solid_block() {
        let source = two_loaded_chunks().await;
        let tracking = Tracking::default();
        let stone = u32::from(ferrite_data::blocks::default_state("stone").unwrap());
        let water = u32::from(ferrite_data::blocks::default_state("water").unwrap());
        let mut east = super::super::region::Region::default();
        east.hold_chunk(ChunkPos(1, 0));
        // The sending region saw air; the destination changed before its message arrived.
        let expected = source.block(16, 65, 0).unwrap();
        source.set_block(16, 65, 0, stone).unwrap();
        let (signals, _rx) = tokio::sync::mpsc::unbounded_channel();
        east.apply_fluid_place(&source, &tracking, &signals, (16, 65, 0), expected, water);
        assert_eq!(source.block(16, 65, 0), Some(stone));
    }

    #[tokio::test]
    async fn a_handed_off_water_washes_a_plant_and_drops_its_loot() {
        let source = two_loaded_chunks().await;
        let tracking = Tracking::default();
        let sapling = u32::from(ferrite_data::blocks::default_state("oak_sapling").unwrap());
        let water = u32::from(ferrite_data::blocks::default_state("water").unwrap());
        source.set_block(16, 66, 1, sapling).unwrap();
        let mut east = super::super::region::Region::default();
        east.hold_chunk(ChunkPos(1, 0));
        let (signals, _rx) = tokio::sync::mpsc::unbounded_channel();
        east.apply_fluid_place(&source, &tracking, &signals, (16, 66, 1), sapling, water);
        assert_eq!(source.block(16, 66, 1), Some(water));
        assert_eq!(
            east.entities.len(),
            1,
            "the owner that applied the hand-off also drops the washed sapling"
        );
    }

    /// Same region: one region holds both chunks, so water crosses the chunk border directly.
    #[tokio::test]
    async fn water_crosses_a_chunk_border_inside_one_region() {
        let source = two_loaded_chunks().await;
        let held = HashMap::from([(ChunkPos(0, 0), 1), (ChunkPos(1, 0), 1)]);
        let tracking = Tracking::default();
        let mut world = RegionFluidWorld::new(&source, &held, &tracking);
        let mut ticks = ferrite_fluid::FluidTicks::default();
        ticks.schedule((15, 65, 0), 0);
        ticks.run_until(&mut world, 30);
        let flowed = ferrite_fluid::fluid_state(source.block(16, 65, 0).unwrap());
        assert_eq!(flowed.kind, ferrite_fluid::FluidKind::Water);
        assert!(!flowed.source);
    }

    /// Cross region: the east chunk is loaded but owned by another region. The west region may
    /// only hand the placement over; the east region applies it and keeps the water flowing.
    #[tokio::test]
    async fn water_crosses_a_region_border_through_the_hand_off() {
        let source = two_loaded_chunks().await;
        let air = source.block(16, 65, 0).unwrap();
        let tracking = Tracking::default();
        let (signals, mut received) = tokio::sync::mpsc::unbounded_channel();

        let mut west = super::super::region::Region::default();
        west.hold_chunk(ChunkPos(0, 0));
        west.schedule_fluid((15, 65, 0));
        west.tick_fluids(&source, &tracking, &signals, true, false);
        assert_eq!(
            source.block(16, 65, 0),
            Some(air),
            "west must not write east"
        );
        let mut placed = None;
        while let Ok(signal) = received.try_recv() {
            if let Signal::FluidPlace { x, y, z, state, .. } = signal
                && (x, y, z) == (16, 65, 0)
            {
                placed = Some(state);
            }
        }
        let state = placed.expect("a hand-off for the east cell");

        let mut east = super::super::region::Region::default();
        east.hold_chunk(ChunkPos(1, 0));
        let (place_signals, _place_rx) = tokio::sync::mpsc::unbounded_channel();
        east.apply_fluid_place(&source, &tracking, &place_signals, (16, 65, 0), air, state);
        assert_eq!(source.block(16, 65, 0), Some(state));
        let (signals, _unused) = tokio::sync::mpsc::unbounded_channel();
        for _ in 0..30 {
            east.settle_fluids(&source, &tracking, &signals);
            east.fluid_ticks.begin_tick();
            east.tick_fluids(&source, &tracking, &signals, true, false);
        }
        let further = ferrite_fluid::fluid_state(source.block(17, 65, 0).unwrap());
        assert_eq!(
            further.kind,
            ferrite_fluid::FluidKind::Water,
            "east keeps flowing"
        );
    }

    /// Batched updates are grouped per chunk and fanned out to the chunk's viewers at flush
    /// time: each viewer gets exactly the updates of the chunks it observes, in write order per
    /// chunk, as one message.
    #[tokio::test]
    async fn batched_updates_reach_only_the_viewers_of_each_chunk() {
        use ferrite_protocol::packets::play::SectionBlocksUpdate;
        let source = super::super::anvil::AnvilChunkSource::new_memory();
        for cx in 0..2 {
            loop {
                if let Some(result) = source.get(cx, 0, 0) {
                    result.unwrap();
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        }
        use ferrite_net::game::OutboundSender;
        use uuid::Uuid;
        let held = HashMap::from([(ChunkPos(0, 0), 1), (ChunkPos(1, 0), 1)]);
        let (both_tx, mut both_rx) = OutboundSender::channel(1 << 20);
        let (east_tx, mut east_rx) = OutboundSender::channel(1 << 20);
        let (none_tx, mut none_rx) = OutboundSender::channel(1 << 20);
        let world_id = source.world_id();
        let chunks = |list: &[(i32, i32)]| Arc::new(list.iter().copied().collect::<FxSet<_>>());
        let tracking: Tracking = Arc::new(Mutex::new(
            HashMap::from([
                (
                    Uuid::from_u128(1),
                    (world_id, chunks(&[(0, 0), (1, 0)]), both_tx),
                ),
                (Uuid::from_u128(2), (world_id, chunks(&[(1, 0)]), east_tx)),
                (Uuid::from_u128(3), (world_id, chunks(&[(5, 5)]), none_tx)),
            ])
            .into(),
        ));
        let water = u32::from(ferrite_data::blocks::default_state("water").unwrap());
        let expected = |x: i32| match ferrite_net::game::packet(&SectionBlocksUpdate {
            section: [x >> 4, 4, 0],
            blocks: [x, x + 1]
                .map(|x| (SectionBlocksUpdate::relative([x, 65, 1]), water))
                .to_vec(),
        }) {
            Outbound::Packet(bytes) => bytes,
            _ => unreachable!(),
        };
        let bodies = |message: Outbound| match message {
            Outbound::Batch(packets) => packets,
            _ => panic!("expected one batch per viewer"),
        };
        let mut world = RegionFluidWorld::new(&source, &held, &tracking).with_batched_updates();
        // Interleave the two chunks to prove grouping keeps the per-chunk order.
        for x in [1, 17, 2, 18] {
            world.set_block(x, 65, 1, water);
        }
        assert!(both_rx.try_recv().is_none(), "nothing is sent before flush");
        world.flush_updates();
        let both = bodies(both_rx.try_recv().unwrap());
        assert_eq!(both.len(), 2);
        for x in [1, 17] {
            assert!(both.contains(&expected(x)), "missing update for x={x}");
        }
        assert!(both_rx.try_recv().is_none(), "one message per viewer");
        let east = bodies(east_rx.try_recv().unwrap());
        assert_eq!(east, vec![expected(17)]);
        assert!(none_rx.try_recv().is_none());
    }
}
