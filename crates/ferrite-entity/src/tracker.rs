//! The vanilla entity tracker (`ChunkMap.TrackedEntity` + `ServerEntity`), per region.
//!
//! Each tick [`track`] pairs every entity of a store with the players of the same region that
//! should see it (horizontal distance within the type's tracking range capped by the player's
//! view distance, and the entity's chunk sent to that player), then sends what changed:
//!
//! - start/stop tracking: `add_entity` plus the non-default data values, `remove_entities`;
//! - movement on the type's update interval (or when forced): `move_entity_pos`,
//!   `move_entity_pos_rot` and `move_entity_rot` deltas in 1/4096 block units against the last
//!   sent position, falling back to a full `entity_position_sync` when a delta overflows, the
//!   on-ground state changes, 400 updates pass, or an item entity resting against a block
//!   would lose precision; a forced position refresh every 60 ticks;
//! - `set_entity_motion` for types that track deltas, when the velocity changed;
//! - `set_entity_data` with only the dirty values; `rotate_head`; `teleport_entity`.
//!
//! Players never leave the tracker while they cross into a chunk owned by the same region, but
//! a region hand-off removes them from the region's player list for a moment, so a pairing
//! whose player is missing is kept for [`ABSENT_GRACE_TICKS`] before it is dropped.

use crate::store::{EntityStore, Flags, chunk_of};
use ferrite_math::{FloorInt, Vec3};
use ferrite_protocol::{
    FrameEncoder, Packet, VarInt, encode_packet,
    packets::play::{
        AddEntity, AttributeSnapshot, EntityHeadRotation, EntityMove, EntityMoveRotation,
        EntityRotation, EntityTeleport, RemoveEntities, SetEntityData, SetEntityLink,
        SetEntityMotion, SetEquipment, SetPassengers, TeleportEntity, UpdateAttributes,
        UpdateMobEffect,
    },
    types::LpVec3,
};
use std::collections::HashSet;
use std::sync::Arc;
use uuid::Uuid;

type FastMap<K, V> = ferrite_math::fx::FxMap<K, V>;

/// A tracking player: UUID plus a session number, so a reconnect is a new viewer.
pub type ViewerKey = (Uuid, u64);

/// Ticks a pairing survives while its player is missing from the region.
pub const ABSENT_GRACE_TICKS: u8 = 20;
/// Vanilla `ServerEntity.TOLERANCE_LEVEL_POSITION` (a float constant widened to double).
const POSITION_TOLERANCE: f64 = 7.629_394_5E-6_f32 as f64;
const FORCED_POS_UPDATE_PERIOD: u32 = 60;
const FORCED_TELEPORT_PERIOD: u32 = 400;

/// `(added, removed)` chunk coordinates since the previous tick.
pub type ChunkDelta<'a> = (&'a [(i32, i32)], &'a [(i32, i32)]);

/// A player as the tracker sees it.
pub struct Viewer<'a, S = std::collections::hash_map::RandomState> {
    pub key: ViewerKey,
    pub pos: Vec3,
    /// View distance in chunks.
    pub view_distance: i32,
    /// Chunks already sent to the player (vanilla `isChunkTracked`).
    pub chunks: &'a HashSet<(i32, i32), S>,
    /// Version of `chunks`: it must differ whenever the set's content differs. `0` means
    /// unknown, which keeps the tick's visibility bits from being reused.
    pub chunks_epoch: u64,
    /// Optional `(added, removed)` chunks since the previous tick; when `Some`, incremental
    /// visibility refresh updates only those rows in O(delta) instead of probing every chunk row.
    pub chunks_delta: Option<ChunkDelta<'a>>,
}

/// Where tracker packets go: `(player, encoded packet with its id)`.
pub type Sink<'a> = dyn FnMut(ViewerKey, &[u8]) + 'a;

/// Zero-copy shared-buffer sink: `(player, Arc<[u8]> of encoded packet with its id)`.
pub type ArcSink<'a> = dyn FnMut(ViewerKey, &Arc<[u8]>) + 'a;

/// Entity types created with `dontTrackDeltas()` in vanilla's `EntityTypes`.
const NO_DELTA_TYPES: [&str; 11] = [
    "minecraft:bat",
    "minecraft:cushion",
    "minecraft:end_crystal",
    "minecraft:evoker_fangs",
    "minecraft:glow_item_frame",
    "minecraft:item_frame",
    "minecraft:leash_knot",
    "minecraft:llama_spit",
    "minecraft:painting",
    "minecraft:wither",
    "minecraft:player",
];

/// Tracking parameters of an entity type.
#[derive(Debug, Clone, Copy)]
pub struct TrackingInfo {
    /// Range in blocks (`clientTrackingRange * 16`); zero means untracked.
    pub range: i32,
    /// Update interval in ticks; `None` never updates on a schedule.
    pub interval: Option<u32>,
    pub track_deltas: bool,
    pub is_item: bool,
}

impl TrackingInfo {
    /// Tracking parameters of an entity type. The tracker asks once per entity per tick,
    /// so the string comparisons (11 no-delta names plus the item key) are resolved into a
    /// per-type table on first use instead of on every entity tick.
    pub fn of(kind: u16) -> Self {
        if usize::from(kind) >= ferrite_data::entity_props::ENTITY_TYPE_COUNT {
            return Self {
                range: 0,
                interval: None,
                track_deltas: false,
                is_item: false,
            };
        }
        tracking_table()[usize::from(kind)]
    }

    fn compute(kind: u16) -> Self {
        let props = ferrite_data::entity_props::get(kind);
        Self {
            range: props.client_tracking_range * 16,
            interval: u32::try_from(props.update_interval)
                .ok()
                .filter(|i| *i > 0 && props.update_interval != i32::MAX),
            track_deltas: !NO_DELTA_TYPES.contains(&props.key),
            is_item: props.key == "minecraft:item",
        }
    }
}

fn tracking_table() -> &'static [TrackingInfo] {
    static TABLE: std::sync::OnceLock<Box<[TrackingInfo]>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        (0..ferrite_data::entity_props::ENTITY_TYPE_COUNT)
            .map(|kind| TrackingInfo::compute(kind as u16))
            .collect()
    })
}

type CachedPacket = Option<Arc<[u8]>>;
type CachedEquipPacket = Option<((u64, u64), CachedPacket)>;

/// Per-entity tracker state (vanilla `ServerEntity` plus the `seenBy` set).
///
/// Active viewers in the current region roster are stored in a dense bitset (`seen_bits`)
/// paired with an `Arc`-shared roster slice, cutting per-entity memory from ~25 KiB to ~104 B
/// at 800 viewers so the whole entity store stays L2-resident.
#[derive(Debug, Clone, Default)]
pub struct TrackerState {
    seen_bits: Vec<u64>,
    seen_roster: Option<Arc<[ViewerKey]>>,
    seen_roster_id: u64,
    /// Previously paired viewers absent from the region's current roster (grace period across
    /// region hand-offs). Normally empty.
    absent: Vec<(ViewerKey, u8)>,
    has_paired: bool,
    last_pair_x: f64,
    last_pair_z: f64,
    last_pair_chunk: (i32, i32),
    last_row_rev: u64,
    /// Conservative lower bound on `min_v |dist(E, v) - range(E, v)|` over all viewers in
    /// `last_pair_chunk`'s visibility row. While `entity_step + max_viewer_step < safe_margin`
    /// and the chunk's visibility row revision is unchanged, no viewer can cross the range
    /// boundary (exact by triangle inequality).
    safe_margin: f64,
    started: bool,
    base: Vec3,
    last_yaw: u8,
    last_pitch: u8,
    last_head_yaw: u8,
    last_motion: Vec3,
    tick_count: u32,
    teleport_delay: u32,
    was_on_ground: bool,
    /// Passenger network ids published by the owning region for `sendPairingData`. The ride
    /// table is keyed by UUID; the region resolves these each tick.
    pub passengers: Vec<i32>,
    /// Cached wire-encoded `UpdateAttributes` pairing packet (`None` = not yet computed,
    /// `Some(None)` = entity has no syncable default attributes, `Some(Some(pkt))` = cached).
    cached_attributes_pkt: Option<CachedPacket>,
    /// Cached wire-encoded `SetEntityData` pairing packet keyed by `metadata.revision()`.
    cached_meta_pkt: Option<(u64, CachedPacket)>,
    /// Cached wire-encoded `SetEquipment` pairing packet keyed by `(equipment.revision(), fallback_tag)`.
    cached_equip_pkt: CachedEquipPacket,
}

impl TrackerState {
    /// Makes the next viewer get the entity's attributes as they now are.
    pub fn attributes_changed(&mut self) {
        self.cached_attributes_pkt = None;
    }

    /// Players currently tracking the entity.
    pub fn viewers(&self) -> impl Iterator<Item = ViewerKey> + '_ {
        let roster = self.seen_roster.as_deref().unwrap_or(&[]);
        let active = self
            .seen_bits
            .iter()
            .enumerate()
            .flat_map(move |(w, &word)| {
                let mut bits = word;
                let base = w << 6;
                std::iter::from_fn(move || {
                    if bits == 0 {
                        return None;
                    }
                    let tz = bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    roster.get(base | tz).copied()
                })
            });
        active.chain(self.absent.iter().map(|(k, _)| *k))
    }

    pub fn is_seen_by(&self, viewer: ViewerKey) -> bool {
        if self.absent.iter().any(|(k, _)| *k == viewer) {
            return true;
        }
        if let Some(roster) = self.seen_roster.as_deref()
            && let Some(vi) = roster.iter().position(|&k| k == viewer)
        {
            return self
                .seen_bits
                .get(vi >> 6)
                .is_some_and(|&w| (w >> (vi & 63)) & 1 != 0);
        }
        false
    }

    #[inline]
    fn has_any_seen(&self) -> bool {
        !self.absent.is_empty() || self.seen_bits.iter().any(|&w| w != 0)
    }
}

/// Vanilla `Mth.packDegrees`.
pub fn pack_degrees(angle: f32) -> u8 {
    (angle * 256.0 / 360.0).floor_i32() as u8
}

/// Vanilla `VecDeltaCodec.encode`: Java `Math.round(v * 4096)`.
fn quantize(v: f64) -> i64 {
    (v * 4096.0 + 0.5).floor() as i64
}

fn precision_loss(v: f64) -> f64 {
    quantize(v) as f64 / 4096.0 - v
}

fn encode<P: Packet>(packet: &P) -> Vec<u8> {
    let mut out = Vec::new();
    encode_packet(packet, &mut out);
    out
}

#[inline]
fn encode_arc<P: Packet>(packet: &P, buf: &mut Vec<u8>) -> Arc<[u8]> {
    buf.clear();
    encode_packet(packet, buf);
    Arc::from(buf.as_slice())
}

/// Below this many viewers a plain scan is cheaper than the grid.
const GRID_MIN_VIEWERS: usize = 16;

/// Above this viewer count, computing the per-viewer safe margin costs more than the skip ticks
/// it enables: the smallest margin over that many viewers is almost always below one tick of
/// movement, so the pairing is re-evaluated every tick anyway.
const MARGIN_MAX_VIEWERS: usize = 64;
#[cfg(test)]
const GRID_CELL: f64 = 64.0;

/// Viewers bucketed by position, in `GRID_CELL`-block cells (retained for unit tests).
#[cfg(test)]
struct ViewerGrid {
    cells: FastMap<(i32, i32), Vec<usize>>,
    index_of: std::sync::OnceLock<FastMap<ViewerKey, usize>>,
}

#[cfg(test)]
impl ViewerGrid {
    fn cell(x: f64) -> i32 {
        (x / GRID_CELL).floor_i32()
    }

    fn new<S>(viewers: &[Viewer<'_, S>]) -> Self {
        let mut grid = Self {
            cells: FastMap::with_capacity_and_hasher(viewers.len().div_ceil(8), Default::default()),
            index_of: std::sync::OnceLock::new(),
        };
        if viewers.len() >= GRID_MIN_VIEWERS {
            for (i, viewer) in viewers.iter().enumerate() {
                grid.cells
                    .entry((Self::cell(viewer.pos.x), Self::cell(viewer.pos.z)))
                    .or_default()
                    .push(i);
            }
        }
        grid
    }

    #[inline]
    fn index_of_viewer<S>(&self, viewers: &[Viewer<'_, S>], key: ViewerKey) -> Option<usize> {
        if let Some(index) = self.index_of.get() {
            return index.get(&key).copied();
        }
        if viewers.len() < GRID_MIN_VIEWERS {
            return viewers.iter().position(|v| v.key == key);
        }
        let index = self.index_of.get_or_init(|| {
            viewers
                .iter()
                .enumerate()
                .map(|(i, viewer)| (viewer.key, i))
                .collect()
        });
        index.get(&key).copied()
    }
}

/// Runs one tracker tick over every entity in `store` for the players of its region.
pub fn track<S: std::hash::BuildHasher + Sync>(
    store: &mut EntityStore,
    viewers: &[Viewer<'_, S>],
    sink: &mut Sink<'_>,
) {
    track_arc(store, viewers, &mut |viewer, bytes| sink(viewer, bytes));
}

/// Zero-copy [`track`] sending shared `Arc<[u8]>` buffers.
pub fn track_arc<S: std::hash::BuildHasher + Sync>(
    store: &mut EntityStore,
    viewers: &[Viewer<'_, S>],
    sink: &mut ArcSink<'_>,
) {
    track_arc_batched(store, viewers, &mut |_vi, key, pkts| {
        for pkt in pkts.iter() {
            sink(key, pkt);
        }
    });
}

/// Persistent worker pool for [`track_arc_batched`], eliminating per-tick OS thread
/// spawn/join overhead and keeping each worker's [`TrackScratch`] and per-viewer batch buffers
/// warm across ticks.
struct TrackerWorkItem {
    ctx: usize,
    run: unsafe fn(usize, &mut TrackScratch, &mut SingleBatchBuf),
    job: u64,
}

struct TrackerJobState {
    done: Vec<SingleBatchBuf>,
    active: usize,
    panicked: bool,
}

struct TrackerPoolState {
    pending: Vec<TrackerWorkItem>,
    /// Jobs from concurrently ticking regions. Workers may interleave their tasks; each caller
    /// waits only for its own job, so one region no longer blocks every other region from
    /// parallel tracking.
    jobs: FastMap<u64, TrackerJobState>,
    recycled: Vec<SingleBatchBuf>,
}

struct TrackerPool {
    state: std::sync::Arc<(
        std::sync::Mutex<TrackerPoolState>,
        std::sync::Condvar,
        std::sync::Condvar,
    )>,
}

impl TrackerPool {
    fn global() -> &'static Self {
        static POOL: std::sync::OnceLock<TrackerPool> = std::sync::OnceLock::new();
        POOL.get_or_init(|| {
            let max_workers = std::thread::available_parallelism()
                .map_or(1, |n| n.get())
                .min(8)
                .saturating_sub(1)
                .max(1);
            let state = std::sync::Arc::new((
                std::sync::Mutex::new(TrackerPoolState {
                    pending: Vec::with_capacity(max_workers),
                    jobs: FastMap::default(),
                    recycled: Vec::with_capacity(max_workers),
                }),
                std::sync::Condvar::new(),
                std::sync::Condvar::new(),
            ));
            for i in 0..max_workers {
                let s = std::sync::Arc::clone(&state);
                let _ = std::thread::Builder::new()
                    .name(format!("ferrite-tracker-{i}"))
                    .spawn(move || {
                        let (lock, work_cv, done_cv) = &*s;
                        let mut scratch = TrackScratch::default();
                        loop {
                            let (item, mut batch) = {
                                let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                                loop {
                                    if let Some(item) = guard.pending.pop() {
                                        if let Some(job) = guard.jobs.get_mut(&item.job) {
                                            job.active += 1;
                                        }
                                        let batch = guard.recycled.pop().unwrap_or_default();
                                        break (item, batch);
                                    }
                                    guard = work_cv.wait(guard).unwrap_or_else(|e| e.into_inner());
                                }
                            };
                            let res =
                                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                    // SAFETY: `track_arc_batched` blocks on `done_cv` until all
                                    // workers complete before returning and invalidating `item.ctx`.
                                    unsafe { (item.run)(item.ctx, &mut scratch, &mut batch) };
                                }));
                            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                            if let Some(job) = guard.jobs.get_mut(&item.job) {
                                if res.is_err() {
                                    job.panicked = true;
                                }
                                job.done.push(batch);
                                job.active -= 1;
                                if job.active == 0 {
                                    done_cv.notify_all();
                                }
                            } else {
                                guard.recycled.push(batch);
                            }
                        }
                    });
            }
            TrackerPool { state }
        })
    }
}

/// Parallelized, zero-copy [`track`] delivering per-viewer packet batches.
///
/// `on_batch(Some(vi), viewers[vi].key, pkts)` receives batches for `viewers[vi]`;
/// `on_batch(None, key, pkts)` receives remove packets for previously paired viewers
/// that are no longer in `viewers`.
///
/// The batch is handed over as `&mut Vec`: a callback that keeps the packets can drain them
/// (a move, no refcount traffic on the buffers shared by every viewer); whatever it leaves is
/// cleared afterwards.
pub fn track_arc_batched<S: std::hash::BuildHasher + Sync>(
    store: &mut EntityStore,
    viewers: &[Viewer<'_, S>],
    on_batch: &mut impl FnMut(Option<usize>, ViewerKey, &mut Vec<Arc<[u8]>>),
) {
    SHARED_VIS.with(|cell| {
        track_arc_batched_cached(store, viewers, &mut cell.borrow_mut(), on_batch);
    });
}

/// [`track_arc_batched`] reusing `cache` between ticks: a region keeps one so the per-chunk
/// viewer bitsets are only recomputed for viewers whose loaded set changed.
pub fn track_arc_batched_cached<S: std::hash::BuildHasher + Sync>(
    store: &mut EntityStore,
    viewers: &[Viewer<'_, S>],
    cache: &mut VisibilityCache,
    on_batch: &mut impl FnMut(Option<usize>, ViewerKey, &mut Vec<Arc<[u8]>>),
) {
    if store.is_empty() {
        return;
    }
    let n_entities = store.len();
    let work = n_entities.saturating_mul(viewers.len());
    let (pos, vel, flags, data) = store.tracking_slices_mut();
    cache.refresh(pos, viewers);
    let view = cache.as_view();
    let threads = if work < 24_576 || n_entities < 96 || viewers.len() < GRID_MIN_VIEWERS {
        1
    } else {
        static AVAIL_THREADS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        (*AVAIL_THREADS.get_or_init(|| std::thread::available_parallelism().map_or(1, |n| n.get())))
            .min(8)
            .min(n_entities / 32)
            .max(1)
    };
    if threads <= 1 {
        SINGLE_BATCH.with(|cell| {
            let mut batch = cell.borrow_mut();
            let SingleBatchBuf {
                per_viewer,
                offline,
                ..
            } = &mut *batch;
            if per_viewer.len() < viewers.len() {
                per_viewer.resize_with(viewers.len(), Vec::new);
            }
            for v in &mut per_viewer[..viewers.len()] {
                v.clear();
            }
            offline.clear();
            TRACK_SCRATCH.with(|sc| {
                let mut scratch = sc.borrow_mut();
                track_slice_with(
                    pos,
                    vel,
                    flags,
                    data,
                    viewers,
                    &view,
                    &mut scratch,
                    &mut |target, pkt| emit_target_to_batch(target, pkt, per_viewer, offline),
                );
            });
            for (vi, pkts) in per_viewer[..viewers.len()].iter_mut().enumerate() {
                if !pkts.is_empty() {
                    on_batch(Some(vi), viewers[vi].key, pkts);
                    pkts.clear();
                }
            }
            for (key, pkt) in offline.drain(..) {
                on_batch(None, key, &mut vec![pkt]);
            }
        });
        return;
    }
    let pool = TrackerPool::global();

    struct SliceTask<'a, S> {
        pos: &'a [Vec3],
        vel: &'a [Vec3],
        flags: *mut Flags,
        data: *mut crate::store::EntityData,
        len: usize,
        viewers: &'a [Viewer<'a, S>],
        view: &'a RosterView<'a>,
    }

    unsafe fn run_task<S: std::hash::BuildHasher + Sync>(
        ctx: usize,
        scratch: &mut TrackScratch,
        batch: &mut SingleBatchBuf,
    ) {
        // SAFETY: `ctx` points to a disjoint `SliceTask` element alive for the duration of this
        // synchronized dispatch, and each task owns a non-overlapping mutable subslice of
        // `flags` and `data`.
        let task = unsafe { &*(ctx as *const SliceTask<'_, S>) };
        let flags_slice = unsafe { std::slice::from_raw_parts_mut(task.flags, task.len) };
        let data_slice = unsafe { std::slice::from_raw_parts_mut(task.data, task.len) };
        let SingleBatchBuf {
            per_viewer,
            offline,
            ..
        } = batch;
        let n_viewers = task.viewers.len();
        if per_viewer.len() < n_viewers {
            per_viewer.resize_with(n_viewers, Vec::new);
        }
        for v in &mut per_viewer[..n_viewers] {
            v.clear();
        }
        offline.clear();
        track_slice_with(
            task.pos,
            task.vel,
            flags_slice,
            data_slice,
            task.viewers,
            task.view,
            scratch,
            &mut |target, pkt| emit_target_to_batch(target, pkt, per_viewer, offline),
        );
    }

    {
        let chunk_len = n_entities.div_ceil(threads);
        let mut chunks: Vec<_> = pos
            .chunks(chunk_len)
            .zip(vel.chunks(chunk_len))
            .zip(flags.chunks_mut(chunk_len).zip(data.chunks_mut(chunk_len)))
            .map(|((p, v), (f, d))| (p, v, f, d))
            .collect();
        let (p0, v0, f0, d0) = chunks.remove(0);
        let tasks: Vec<SliceTask<'_, S>> = chunks
            .into_iter()
            .map(|(p, v, f, d)| SliceTask {
                pos: p,
                vel: v,
                flags: f.as_mut_ptr(),
                data: d.as_mut_ptr(),
                len: d.len(),
                viewers,
                view: &view,
            })
            .collect();

        static NEXT_JOB: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let job = NEXT_JOB.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let (lock, work_cv, done_cv) = &*pool.state;
        {
            let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
            st.jobs.insert(
                job,
                TrackerJobState {
                    done: Vec::with_capacity(tasks.len()),
                    active: 0,
                    panicked: false,
                },
            );
            for task in &tasks {
                st.pending.push(TrackerWorkItem {
                    ctx: (task as *const SliceTask<'_, S>) as usize,
                    run: run_task::<S>,
                    job,
                });
            }
            for _ in 0..tasks.len() {
                work_cv.notify_one();
            }
        }

        // Calling thread processes chunk 0 concurrently with persistent workers, then merges
        // all worker batches so each viewer receives AT MOST ONE `on_batch` send per tick.
        SINGLE_BATCH.with(|cell| {
            let mut batch = cell.borrow_mut();
            let SingleBatchBuf {
                per_viewer,
                offline,
                ..
            } = &mut *batch;
            if per_viewer.len() < viewers.len() {
                per_viewer.resize_with(viewers.len(), Vec::new);
            }
            for v in &mut per_viewer[..viewers.len()] {
                v.clear();
            }
            offline.clear();
            TRACK_SCRATCH.with(|sc| {
                let mut scratch = sc.borrow_mut();
                track_slice_with(
                    p0,
                    v0,
                    f0,
                    d0,
                    viewers,
                    &view,
                    &mut scratch,
                    &mut |target, pkt| emit_target_to_batch(target, pkt, per_viewer, offline),
                );
            });

            // Wait for this job only: other regions' jobs may still be running.
            let mut completed = {
                let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    let finished = st.jobs.get(&job).is_some_and(|state| state.active == 0)
                        && !st.pending.iter().any(|item| item.job == job);
                    if finished {
                        break;
                    }
                    st = done_cv.wait(st).unwrap_or_else(|e| e.into_inner());
                }
                let mut state = st.jobs.remove(&job).expect("tracking job state");
                if state.panicked {
                    st.recycled.extend(state.done);
                    panic!("tracker worker panicked");
                }
                std::mem::take(&mut state.done)
            };
            for w_batch in &mut completed {
                for (vi, pkts) in w_batch
                    .per_viewer
                    .iter_mut()
                    .take(viewers.len())
                    .enumerate()
                {
                    if !pkts.is_empty() {
                        per_viewer[vi].append(pkts);
                    }
                }
                offline.append(&mut w_batch.offline);
            }
            {
                let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                st.recycled.extend(completed);
            }
            for (vi, pkts) in per_viewer[..viewers.len()].iter_mut().enumerate() {
                if !pkts.is_empty() {
                    on_batch(Some(vi), viewers[vi].key, pkts);
                    pkts.clear();
                }
            }
            for (key, pkt) in offline.drain(..) {
                on_batch(None, key, &mut vec![pkt]);
            }
        });
    }
}

/// Pre-framed variant of [`track_arc_batched_cached`]: wire-frames each entity packet once with
/// `encoder` and coalesces each viewer's output into one contiguous `Vec<u8>`, eliminating
/// per-viewer `Arc` refcount contention and redundant per-socket compression.
pub fn track_framed_cached<S: std::hash::BuildHasher + Sync>(
    store: &mut EntityStore,
    viewers: &[Viewer<'_, S>],
    cache: &mut VisibilityCache,
    encoder: &FrameEncoder,
    on_framed: &mut impl FnMut(usize, ViewerKey, &mut Vec<u8>, Option<&Arc<[u8]>>),
    on_offline: &mut impl FnMut(ViewerKey, &Arc<[u8]>),
) {
    if store.is_empty() {
        return;
    }
    let n_entities = store.len();
    let work = n_entities.saturating_mul(viewers.len());
    let (pos, vel, flags, data) = store.tracking_slices_mut();
    cache.refresh(pos, viewers);
    let view = cache.as_view();
    let threads = if work < 24_576 || n_entities < 96 || viewers.len() < GRID_MIN_VIEWERS {
        1
    } else {
        static AVAIL_THREADS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        (*AVAIL_THREADS.get_or_init(|| std::thread::available_parallelism().map_or(1, |n| n.get())))
            .min(8)
            .min(n_entities / 32)
            .max(1)
    };
    if threads <= 1 {
        SINGLE_BATCH.with(|cell| {
            let mut batch = cell.borrow_mut();
            let SingleBatchBuf {
                per_viewer_framed,
                offline,
                shared_framed,
                ..
            } = &mut *batch;
            if per_viewer_framed.len() < viewers.len() {
                per_viewer_framed.resize_with(viewers.len(), Vec::new);
            }
            for v in &mut per_viewer_framed[..viewers.len()] {
                v.clear();
            }
            offline.clear();
            shared_framed.clear();
            {
                let mut emit = FramedEmit {
                    encoder,
                    per_viewer_framed,
                    offline,
                    framed_pkt: Vec::with_capacity(64),
                    last_key: (std::ptr::null(), 0),
                    shared: shared_framed,
                    viewer_count: viewers.len(),
                };
                TRACK_SCRATCH.with(|sc| {
                    let mut scratch = sc.borrow_mut();
                    track_slice_with(
                        pos,
                        vel,
                        flags,
                        data,
                        viewers,
                        &view,
                        &mut scratch,
                        &mut |target, pkt| emit.emit(target, pkt),
                    );
                });
            }
            let shared_arc = if shared_framed.is_empty() {
                None
            } else {
                let arc: Arc<[u8]> = Arc::from(shared_framed.as_slice());
                shared_framed.clear();
                Some(arc)
            };
            for (vi, buf) in per_viewer_framed[..viewers.len()].iter_mut().enumerate() {
                if !buf.is_empty() || shared_arc.is_some() {
                    on_framed(vi, viewers[vi].key, buf, shared_arc.as_ref());
                    buf.clear();
                }
            }
            for (key, pkt) in offline.drain(..) {
                on_offline(key, &pkt);
            }
        });
        return;
    }
    let pool = TrackerPool::global();

    struct FramedSliceTask<'a, S> {
        pos: &'a [Vec3],
        vel: &'a [Vec3],
        flags: *mut Flags,
        data: *mut crate::store::EntityData,
        len: usize,
        viewers: &'a [Viewer<'a, S>],
        view: &'a RosterView<'a>,
        encoder: &'a FrameEncoder,
    }

    unsafe fn run_framed_task<S: std::hash::BuildHasher + Sync>(
        ctx: usize,
        scratch: &mut TrackScratch,
        batch: &mut SingleBatchBuf,
    ) {
        let task = unsafe { &*(ctx as *const FramedSliceTask<'_, S>) };
        let flags_slice = unsafe { std::slice::from_raw_parts_mut(task.flags, task.len) };
        let data_slice = unsafe { std::slice::from_raw_parts_mut(task.data, task.len) };
        let SingleBatchBuf {
            per_viewer_framed,
            offline,
            shared_framed,
            ..
        } = batch;
        let n_viewers = task.viewers.len();
        if per_viewer_framed.len() < n_viewers {
            per_viewer_framed.resize_with(n_viewers, Vec::new);
        }
        for v in &mut per_viewer_framed[..n_viewers] {
            v.clear();
        }
        offline.clear();
        shared_framed.clear();
        let mut emit = FramedEmit {
            encoder: task.encoder,
            per_viewer_framed,
            offline,
            framed_pkt: Vec::with_capacity(64),
            last_key: (std::ptr::null(), 0),
            shared: shared_framed,
            viewer_count: n_viewers,
        };
        track_slice_with(
            task.pos,
            task.vel,
            flags_slice,
            data_slice,
            task.viewers,
            task.view,
            scratch,
            &mut |target, pkt| emit.emit(target, pkt),
        );
    }

    let chunk_len = n_entities.div_ceil(threads);
    let mut chunks: Vec<_> = pos
        .chunks(chunk_len)
        .zip(vel.chunks(chunk_len))
        .zip(flags.chunks_mut(chunk_len).zip(data.chunks_mut(chunk_len)))
        .map(|((p, v), (f, d))| (p, v, f, d))
        .collect();
    let (p0, v0, f0, d0) = chunks.remove(0);
    let tasks: Vec<FramedSliceTask<'_, S>> = chunks
        .into_iter()
        .map(|(p, v, f, d)| FramedSliceTask {
            pos: p,
            vel: v,
            flags: f.as_mut_ptr(),
            data: d.as_mut_ptr(),
            len: d.len(),
            viewers,
            view: &view,
            encoder,
        })
        .collect();

    static NEXT_JOB: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let job = NEXT_JOB.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let (lock, work_cv, done_cv) = &*pool.state;
    {
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        st.jobs.insert(
            job,
            TrackerJobState {
                done: Vec::with_capacity(tasks.len()),
                active: 0,
                panicked: false,
            },
        );
        for task in &tasks {
            st.pending.push(TrackerWorkItem {
                ctx: (task as *const FramedSliceTask<'_, S>) as usize,
                run: run_framed_task::<S>,
                job,
            });
        }
        for _ in 0..tasks.len() {
            work_cv.notify_one();
        }
    }

    SINGLE_BATCH.with(|cell| {
        let mut batch = cell.borrow_mut();
        let SingleBatchBuf {
            per_viewer_framed,
            offline,
            shared_framed,
            ..
        } = &mut *batch;
        if per_viewer_framed.len() < viewers.len() {
            per_viewer_framed.resize_with(viewers.len(), Vec::new);
        }
        for v in &mut per_viewer_framed[..viewers.len()] {
            v.clear();
        }
        offline.clear();
        shared_framed.clear();
        {
            let mut emit = FramedEmit {
                encoder,
                per_viewer_framed,
                offline,
                framed_pkt: Vec::with_capacity(64),
                last_key: (std::ptr::null(), 0),
                shared: shared_framed,
                viewer_count: viewers.len(),
            };
            TRACK_SCRATCH.with(|sc| {
                let mut scratch = sc.borrow_mut();
                track_slice_with(
                    p0,
                    v0,
                    f0,
                    d0,
                    viewers,
                    &view,
                    &mut scratch,
                    &mut |target, pkt| emit.emit(target, pkt),
                );
            });
        }

        let mut completed = {
            let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                let finished = st.jobs.get(&job).is_some_and(|state| state.active == 0)
                    && !st.pending.iter().any(|item| item.job == job);
                if finished {
                    break;
                }
                st = done_cv.wait(st).unwrap_or_else(|e| e.into_inner());
            }
            let mut state = st.jobs.remove(&job).expect("tracking job state");
            if state.panicked {
                st.recycled.extend(state.done);
                panic!("tracker worker panicked");
            }
            std::mem::take(&mut state.done)
        };
        for w_batch in &mut completed {
            offline.append(&mut w_batch.offline);
        }
        let shared_arc = {
            let mut total_shared = shared_framed.len();
            for w_batch in &completed {
                total_shared += w_batch.shared_framed.len();
            }
            if total_shared == 0 {
                None
            } else {
                shared_framed.reserve(total_shared.saturating_sub(shared_framed.len()));
                for w_batch in &mut completed {
                    shared_framed.extend_from_slice(&w_batch.shared_framed);
                    w_batch.shared_framed.clear();
                }
                let arc: Arc<[u8]> = Arc::from(shared_framed.as_slice());
                shared_framed.clear();
                Some(arc)
            }
        };
        for (vi, main_buf) in per_viewer_framed[..viewers.len()].iter_mut().enumerate() {
            let mut total = main_buf.len();
            let mut single_worker: Option<usize> = None;
            let mut worker_count = 0usize;
            for (wi, w_batch) in completed.iter().enumerate() {
                if let Some(bytes) = w_batch.per_viewer_framed.get(vi)
                    && !bytes.is_empty()
                {
                    total += bytes.len();
                    single_worker = Some(wi);
                    worker_count += 1;
                }
            }
            let shared = shared_arc.as_ref();
            if total == 0 {
                if shared.is_some() {
                    on_framed(vi, viewers[vi].key, main_buf, shared);
                }
                continue;
            }
            if worker_count == 0 {
                on_framed(vi, viewers[vi].key, main_buf, shared);
                main_buf.clear();
            } else if main_buf.is_empty() && worker_count == 1 {
                let buf = &mut completed[single_worker.unwrap()].per_viewer_framed[vi];
                on_framed(vi, viewers[vi].key, buf, shared);
                buf.clear();
            } else {
                main_buf.reserve(total.saturating_sub(main_buf.len()));
                for w_batch in &mut completed {
                    if let Some(bytes) = w_batch.per_viewer_framed.get_mut(vi)
                        && !bytes.is_empty()
                    {
                        main_buf.extend_from_slice(bytes);
                        bytes.clear();
                    }
                }
                on_framed(vi, viewers[vi].key, main_buf, shared);
                main_buf.clear();
            }
        }
        {
            let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
            st.recycled.extend(completed);
        }
        for (key, pkt) in offline.drain(..) {
            on_offline(key, &pkt);
        }
    });
}

/// A stack of one `minecraft:saddle`, resolved once; `ItemStack::from_name` is a registry lookup.
pub fn saddle_stack() -> Option<ferrite_item::ItemStack> {
    static SADDLE: std::sync::OnceLock<Option<ferrite_item::ItemStack>> =
        std::sync::OnceLock::new();
    SADDLE
        .get_or_init(|| ferrite_item::ItemStack::from_name("minecraft:saddle"))
        .clone()
}

fn build_pairing_packets(
    data: &mut crate::store::EntityData,
    pos: Vec3,
    pkt_buf: &mut Vec<u8>,
    paired_equipment: &mut Vec<(u8, ferrite_item::ItemStack)>,
) -> Vec<Arc<[u8]>> {
    let mut packets = Vec::with_capacity(4);
    packets.push(encode_arc(
        &AddEntity {
            id: VarInt(data.id),
            uuid: data.uuid,
            entity_type: VarInt(i32::from(data.kind)),
            x: pos.x,
            y: pos.y,
            z: pos.z,
            velocity: LpVec3([
                data.tracker.last_motion.x,
                data.tracker.last_motion.y,
                data.tracker.last_motion.z,
            ]),
            pitch: pack_degrees(data.pitch),
            yaw: pack_degrees(data.yaw),
            head_yaw: pack_degrees(data.head_yaw),
            data: VarInt(data.spawn_data),
        },
        pkt_buf,
    ));
    let meta_rev = data.metadata.revision();
    let meta_pkt = match &data.tracker.cached_meta_pkt {
        Some((rev, cached)) if *rev == meta_rev => cached.clone(),
        _ => {
            let values = crate::store::with_item_components(
                data.metadata.non_default(),
                data.item.as_ref(),
                data.framed.as_deref(),
                data.thrown_potion.as_ref(),
            );
            let encoded = (!values.is_empty()).then(|| {
                encode_arc(
                    &SetEntityData {
                        id: VarInt(data.id),
                        values,
                    },
                    pkt_buf,
                )
            });
            data.tracker.cached_meta_pkt = Some((meta_rev, encoded.clone()));
            encoded
        }
    };
    if let Some(pkt) = meta_pkt {
        packets.push(pkt);
    }
    // Vanilla `ServerEntity.sendPairingData` sends a living entity's syncable
    // attributes before its equipment. Default attributes are static per entity, so cache
    // the wire-encoded packet on `TrackerState`.
    let attr_pkt = match &data.tracker.cached_attributes_pkt {
        Some(cached) => cached.clone(),
        None => {
            let attributes = default_attributes(data);
            let encoded = (!attributes.is_empty()).then(|| {
                encode_arc(
                    &UpdateAttributes {
                        entity_id: VarInt(data.id),
                        attributes,
                    },
                    pkt_buf,
                )
            });
            data.tracker.cached_attributes_pkt = Some(encoded.clone());
            encoded
        }
    };
    if let Some(pkt) = attr_pkt {
        packets.push(pkt);
    }
    // A viewer that starts tracking later still needs the entity's active
    // effects; the trader's night invisibility is one of them.
    for effect in data.effects.iter() {
        packets.push(encode_arc(
            &UpdateMobEffect {
                entity_id: VarInt(data.id),
                effect: VarInt(effect.effect),
                amplifier: VarInt(effect.amplifier),
                duration: VarInt(effect.duration),
                flags: effect.flags(),
            },
            pkt_buf,
        ));
    }
    let mob_equip_tag = data.mob.as_ref().map_or(0u64, |state| {
        let mut h = u64::from(state.armor)
            | (u64::from(state.saddled) << 16)
            | (u64::from(state.equipment[0]) << 17);
        for (idx, &item) in state.equipment.iter().enumerate().skip(1) {
            h ^= u64::from(item).rotate_left((idx as u32) * 9);
        }
        h
    });
    let equip_key = (data.equipment.revision(), mob_equip_tag);
    let equip_pkt = match &data.tracker.cached_equip_pkt {
        Some((k, cached)) if *k == equip_key => cached.clone(),
        _ => {
            paired_equipment.clear();
            for slot in crate::EquipmentSlot::ALL {
                if let Some(stack) = data.equipment.get(slot) {
                    paired_equipment.push((slot.as_wire_slot(), stack.clone()));
                } else if let Some(state) = &data.mob {
                    let idx = slot.as_index();
                    if idx < crate::mob::EQUIPMENT_SLOTS {
                        let item = state.equipment[idx];
                        if item != 0 {
                            paired_equipment.push((
                                slot.as_wire_slot(),
                                ferrite_item::ItemStack::with_count(item, 1),
                            ));
                        }
                    } else if slot == crate::EquipmentSlot::Body
                        && crate::mob::can_use_equipment_slot(state.kind, slot)
                        && state.armor != 0
                    {
                        paired_equipment.push((
                            slot.as_wire_slot(),
                            ferrite_item::ItemStack::with_count(state.armor, 1),
                        ));
                    } else if slot == crate::EquipmentSlot::Saddle
                        && crate::mob::can_use_equipment_slot(state.kind, slot)
                        && state.saddled
                        && let Some(saddle) = saddle_stack()
                    {
                        paired_equipment.push((slot.as_wire_slot(), saddle));
                    }
                }
            }
            let encoded = (!paired_equipment.is_empty()).then(|| {
                encode_arc(
                    &SetEquipment {
                        entity_id: VarInt(data.id),
                        slots: paired_equipment.clone(),
                    },
                    pkt_buf,
                )
            });
            data.tracker.cached_equip_pkt = Some((equip_key, encoded.clone()));
            encoded
        }
    };
    if let Some(pkt) = equip_pkt {
        packets.push(pkt);
    }
    if let Some(state) = &data.mob
        && let Some((_, holder)) = state.leash
    {
        packets.push(encode_arc(
            &SetEntityLink {
                attached: data.id,
                holder,
            },
            pkt_buf,
        ));
    }
    if !data.tracker.passengers.is_empty() {
        packets.push(encode_arc(
            &SetPassengers {
                vehicle: VarInt(data.id),
                passengers: data
                    .tracker
                    .passengers
                    .iter()
                    .copied()
                    .map(VarInt)
                    .collect(),
            },
            pkt_buf,
        ));
    }
    packets
}

#[derive(Default)]
struct TrackScratch {
    pkt_buf: Vec<u8>,
    paired_equipment: Vec<(u8, ferrite_item::ItemStack)>,
    remap_bits: Vec<u64>,
}

#[derive(Default)]
struct SingleBatchBuf {
    per_viewer: Vec<Vec<Arc<[u8]>>>,
    per_viewer_framed: Vec<Vec<u8>>,
    offline: Vec<(ViewerKey, Arc<[u8]>)>,
    shared_framed: Vec<u8>,
}

/// One packet delivery target produced by the tracker core.
enum EmitTarget<'a> {
    Offline(ViewerKey),
    Bits { words: &'a [u64], base: usize },
}

#[inline]
fn emit_target_to_batch(
    target: EmitTarget<'_>,
    pkt: &Arc<[u8]>,
    per_viewer: &mut [Vec<Arc<[u8]>>],
    offline: &mut Vec<(ViewerKey, Arc<[u8]>)>,
) {
    match target {
        EmitTarget::Offline(key) => offline.push((key, Arc::clone(pkt))),
        EmitTarget::Bits { words, base } => {
            for (w, &word) in words.iter().enumerate() {
                let mut m = word;
                let b = base + (w << 6);
                while m != 0 {
                    let tz = m.trailing_zeros() as usize;
                    m &= m - 1;
                    if let Some(pkts) = per_viewer.get_mut(b + tz) {
                        pkts.push(Arc::clone(pkt));
                    }
                }
            }
        }
    }
}

#[inline]
fn bits_cover_all(words: &[u64], base: usize, n: usize) -> bool {
    if n == 0 || base != 0 {
        return false;
    }
    let needed = n.div_ceil(64);
    if words.len() < needed {
        return false;
    }
    let full = n / 64;
    for (w, &word) in words.iter().take(needed).enumerate() {
        let expected = if w < full {
            u64::MAX
        } else {
            (1u64 << (n % 64)) - 1
        };
        if word != expected {
            return false;
        }
    }
    true
}

struct FramedEmit<'a> {
    encoder: &'a FrameEncoder,
    per_viewer_framed: &'a mut [Vec<u8>],
    offline: &'a mut Vec<(ViewerKey, Arc<[u8]>)>,
    framed_pkt: Vec<u8>,
    last_key: (*const u8, usize),
    shared: &'a mut Vec<u8>,
    viewer_count: usize,
}

impl FramedEmit<'_> {
    fn frame(&mut self, pkt: &Arc<[u8]>) {
        let pk = (pkt.as_ptr(), pkt.len());
        if pk != self.last_key {
            self.last_key = pk;
            self.framed_pkt.clear();
            self.encoder.encode(pkt, &mut self.framed_pkt);
        }
    }

    fn emit(&mut self, target: EmitTarget<'_>, pkt: &Arc<[u8]>) {
        match target {
            EmitTarget::Offline(key) => self.offline.push((key, Arc::clone(pkt))),
            EmitTarget::Bits { words, base } => {
                if bits_cover_all(words, base, self.viewer_count) {
                    self.frame(pkt);
                    self.shared.extend_from_slice(&self.framed_pkt);
                    return;
                }
                self.frame(pkt);
                let FramedEmit {
                    per_viewer_framed,
                    framed_pkt,
                    ..
                } = self;
                let framed = framed_pkt.as_slice();
                for (w, &word) in words.iter().enumerate() {
                    let b = base + (w << 6);
                    if word == 0 || b >= per_viewer_framed.len() {
                        continue;
                    }
                    // Most tracked entities are visible to whole words of viewers; copying
                    // the frame into 64 buffers directly avoids 64 bit-extraction steps.
                    if word == u64::MAX && b + 64 <= per_viewer_framed.len() {
                        for buf in &mut per_viewer_framed[b..b + 64] {
                            buf.extend_from_slice(framed);
                        }
                        continue;
                    }
                    let mut m = word;
                    while m != 0 {
                        let tz = m.trailing_zeros() as usize;
                        m &= m - 1;
                        if let Some(buf) = per_viewer_framed.get_mut(b + tz) {
                            buf.extend_from_slice(framed);
                        }
                    }
                }
            }
        }
    }
}

/// Read-only snapshot of the current tick's viewer roster, SoA coordinates, dirty mask, and
/// chunk visibility bitsets shared across all tracker worker threads.
struct RosterView<'a> {
    vis: &'a SharedVis,
    vis_words: usize,
    roster_id: u64,
    roster: &'a Arc<[ViewerKey]>,
    roster_index: &'a FastMap<ViewerKey, usize>,
    vx: &'a [f64],
    vz: &'a [f64],
    vrange: &'a [i32],
    v_changed_bits: &'a [u64],
    any_viewer_changed: bool,
    all_viewers_changed: bool,
    min_vrange: i32,
    max_viewer_step: f64,
    any_vrange_changed: bool,
    min_x: f64,
    max_x: f64,
    min_z: f64,
    max_z: f64,
}

/// Per-entity-chunk viewer bitsets, built once per region tick and shared by the tracker
/// workers instead of each worker repeating the same viewer/chunk membership tests.
#[derive(Default)]
struct SharedVis {
    slots: FastMap<(i32, i32), usize>,
    bits: Vec<Vec<u64>>,
    revs: Vec<u64>,
    next_rev: u64,
}

impl SharedVis {
    fn clear(&mut self, pool: &mut Vec<Vec<u64>>) {
        for mut bits in self.bits.drain(..) {
            bits.clear();
            pool.push(bits);
        }
        self.revs.clear();
        self.slots.clear();
    }

    #[inline]
    fn bump_rev(&mut self) -> u64 {
        self.next_rev = self.next_rev.wrapping_add(1).max(1);
        self.next_rev
    }

    fn get(&self, chunk: &(i32, i32)) -> Option<(&[u64], u64)> {
        self.slots
            .get(chunk)
            .map(|&slot| (self.bits[slot].as_slice(), self.revs[slot]))
    }
}

/// Viewer visibility bits that survive from one tracker tick to the next.
///
/// A row (one per unique entity chunk) holds one bit per viewer: whether that viewer has the
/// chunk loaded. Rows depend only on the viewers' loaded sets, so while a viewer's
/// [`Viewer::chunks_epoch`] is unchanged its column is still right and only changed viewers
/// are re-probed.
pub struct VisibilityCache {
    vis: SharedVis,
    pool: Vec<Vec<u64>>,
    /// The viewers (and their set versions) the rows were computed for.
    viewers: Vec<(ViewerKey, u64)>,
    used: Vec<bool>,
    by_slot: Vec<(i32, i32)>,
    changed: Vec<usize>,
    row_dirty_scratch: Vec<bool>,
    remap_scratch: Vec<usize>,
    /// Whether the last [`Self::refresh`] had to recompute every row from scratch.
    last_full: bool,
    roster_id: u64,
    roster: Arc<[ViewerKey]>,
    roster_index: FastMap<ViewerKey, usize>,
    vx: Vec<f64>,
    vz: Vec<f64>,
    vrange: Vec<i32>,
    v_changed_bits: Vec<u64>,
    any_viewer_changed: bool,
    all_viewers_changed: bool,
    min_vrange: i32,
    max_viewer_step: f64,
    any_vrange_changed: bool,
    min_x: f64,
    max_x: f64,
    min_z: f64,
    max_z: f64,
}

impl Default for VisibilityCache {
    fn default() -> Self {
        Self {
            vis: SharedVis::default(),
            pool: Vec::new(),
            viewers: Vec::new(),
            used: Vec::new(),
            by_slot: Vec::new(),
            changed: Vec::new(),
            row_dirty_scratch: Vec::new(),
            remap_scratch: Vec::new(),
            last_full: false,
            roster_id: 0,
            roster: Arc::from([]),
            roster_index: FastMap::default(),
            vx: Vec::new(),
            vz: Vec::new(),
            vrange: Vec::new(),
            v_changed_bits: Vec::new(),
            any_viewer_changed: true,
            all_viewers_changed: true,
            min_vrange: 0,
            max_viewer_step: f64::INFINITY,
            any_vrange_changed: true,
            min_x: f64::INFINITY,
            max_x: f64::NEG_INFINITY,
            min_z: f64::INFINITY,
            max_z: f64::NEG_INFINITY,
        }
    }
}

impl VisibilityCache {
    pub fn new() -> Self {
        Self::default()
    }

    fn as_view(&self) -> RosterView<'_> {
        RosterView {
            vis: &self.vis,
            vis_words: self.roster.len().div_ceil(64),
            roster_id: self.roster_id,
            roster: &self.roster,
            roster_index: &self.roster_index,
            vx: &self.vx,
            vz: &self.vz,
            vrange: &self.vrange,
            v_changed_bits: &self.v_changed_bits,
            any_viewer_changed: self.any_viewer_changed,
            all_viewers_changed: self.all_viewers_changed,
            min_vrange: self.min_vrange,
            max_viewer_step: self.max_viewer_step,
            any_vrange_changed: self.any_vrange_changed,
            min_x: self.min_x,
            max_x: self.max_x,
            min_z: self.min_z,
            max_z: self.max_z,
        }
    }

    fn row_bits<S: std::hash::BuildHasher>(
        words: &mut [u64],
        chunk: (i32, i32),
        viewers: &[Viewer<'_, S>],
    ) {
        for (vi, viewer) in viewers.iter().enumerate() {
            if viewer.chunks.contains(&chunk) {
                words[vi >> 6] |= 1u64 << (vi & 63);
            }
        }
    }

    fn new_row(&mut self, chunk: (i32, i32), vis_words: usize) -> usize {
        let mut words = self.pool.pop().unwrap_or_default();
        words.clear();
        words.resize(vis_words, 0);
        let slot = self.vis.bits.len();
        let rev = self.vis.bump_rev();
        self.vis.slots.insert(chunk, slot);
        self.vis.bits.push(words);
        self.vis.revs.push(rev);
        slot
    }

    /// Brings the rows up to date for the unique chunks of `pos` and the given viewers.
    fn refresh<S: std::hash::BuildHasher>(&mut self, pos: &[Vec3], viewers: &[Viewer<'_, S>]) {
        static NEXT_ROSTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let n = viewers.len();
        let vis_words = n.div_ceil(64);
        let same = self.roster_id != 0
            && self.viewers.len() == n
            && viewers
                .iter()
                .zip(&self.viewers)
                .all(|(viewer, (key, _))| viewer.key == *key);
        self.last_full = !same;
        if same {
            self.refresh_incremental(pos, viewers, vis_words);
            self.v_changed_bits.clear();
            self.v_changed_bits.resize(vis_words, 0);
            let mut any_chg = false;
            let mut changed_count = 0usize;
            let mut min_vr = i32::MAX;
            let mut max_step = 0.0f64;
            let mut any_vr = false;
            let (mut min_x, mut max_x) = (f64::INFINITY, f64::NEG_INFINITY);
            let (mut min_z, mut max_z) = (f64::INFINITY, f64::NEG_INFINITY);
            // The previous viewer coordinates live in `vx/vz/vrange` until this loop replaces
            // them in place, so a steady roster needs no second copy of the arrays.
            for (vi, viewer) in viewers.iter().enumerate() {
                let x = viewer.pos.x;
                let z = viewer.pos.z;
                let r = viewer.view_distance * 16;
                if r < min_vr {
                    min_vr = r;
                }
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_z = min_z.min(z);
                max_z = max_z.max(z);
                let prev_r = self.vrange[vi];
                let dx = (x - self.vx[vi]).abs();
                let dz = (z - self.vz[vi]).abs();
                let step = dx + dz;
                if step > max_step {
                    max_step = step;
                }
                if r != prev_r {
                    any_vr = true;
                }
                let chunk_chg =
                    viewer.chunks_epoch == 0 || viewer.chunks_epoch != self.viewers[vi].1;
                if chunk_chg || step > 0.0 || r != prev_r {
                    self.v_changed_bits[vi >> 6] |= 1u64 << (vi & 63);
                    any_chg = true;
                    changed_count += 1;
                }
                self.vx[vi] = x;
                self.vz[vi] = z;
                self.vrange[vi] = r;
            }
            self.any_viewer_changed = any_chg;
            self.all_viewers_changed = changed_count == n;
            self.min_vrange = if n == 0 { 0 } else { min_vr };
            self.max_viewer_step = max_step;
            self.any_vrange_changed = any_vr;
            self.min_x = min_x;
            self.max_x = max_x;
            self.min_z = min_z;
            self.max_z = max_z;
        } else {
            self.refresh_full(pos, viewers, vis_words);
            self.roster_id = NEXT_ROSTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            self.roster = Arc::from(viewers.iter().map(|v| v.key).collect::<Vec<_>>());
            self.roster_index.clear();
            self.roster_index.reserve(n);
            self.vx.clear();
            self.vz.clear();
            self.vrange.clear();
            let mut min_vr = i32::MAX;
            let (mut min_x, mut max_x) = (f64::INFINITY, f64::NEG_INFINITY);
            let (mut min_z, mut max_z) = (f64::INFINITY, f64::NEG_INFINITY);
            for (vi, viewer) in viewers.iter().enumerate() {
                let r = viewer.view_distance * 16;
                if r < min_vr {
                    min_vr = r;
                }
                min_x = min_x.min(viewer.pos.x);
                max_x = max_x.max(viewer.pos.x);
                min_z = min_z.min(viewer.pos.z);
                max_z = max_z.max(viewer.pos.z);
                self.roster_index.insert(viewer.key, vi);
                self.vx.push(viewer.pos.x);
                self.vz.push(viewer.pos.z);
                self.vrange.push(r);
            }
            self.min_x = min_x;
            self.max_x = max_x;
            self.min_z = min_z;
            self.max_z = max_z;
            self.v_changed_bits.clear();
            self.v_changed_bits.resize(vis_words, !0u64);
            self.any_viewer_changed = true;
            self.all_viewers_changed = true;
            self.min_vrange = if n == 0 { 0 } else { min_vr };
            self.max_viewer_step = f64::INFINITY;
            self.any_vrange_changed = true;
        }
        self.viewers.clear();
        self.viewers
            .extend(viewers.iter().map(|v| (v.key, v.chunks_epoch)));
    }

    fn refresh_full<S: std::hash::BuildHasher>(
        &mut self,
        pos: &[Vec3],
        viewers: &[Viewer<'_, S>],
        vis_words: usize,
    ) {
        self.vis.clear(&mut self.pool);
        for &p in pos {
            let chunk = chunk_of(p);
            if !self.vis.slots.contains_key(&chunk) {
                self.new_row(chunk, vis_words);
            }
        }
        // Pick the cheaper direction: scan every viewer for each unique entity chunk, or walk
        // each viewer's loaded chunks once. 1,000 bots at view 2 have far more viewer/chunk
        // pairs than loaded chunks.
        let vis = &mut self.vis;
        let unique_chunks = vis.bits.len();
        let loaded_total: usize = viewers.iter().map(|viewer| viewer.chunks.len()).sum();
        if unique_chunks.saturating_mul(viewers.len()) <= loaded_total {
            // Viewer-major: one viewer's chunk set stays cache-hot while it is probed with every
            // unique entity chunk. Chunk-major probed 800 different sets for each chunk in turn
            // and missed the cache on nearly every lookup.
            let SharedVis { slots, bits, .. } = vis;
            let by_slot = &mut self.by_slot;
            by_slot.clear();
            by_slot.resize(bits.len(), (0, 0));
            for (&chunk, &slot) in slots.iter() {
                by_slot[slot] = chunk;
            }
            for (vi, viewer) in viewers.iter().enumerate() {
                let bit = 1u64 << (vi & 63);
                let word = vi >> 6;
                for (slot, chunk) in by_slot.iter().enumerate() {
                    if viewer.chunks.contains(chunk) {
                        bits[slot][word] |= bit;
                    }
                }
            }
        } else {
            for (vi, viewer) in viewers.iter().enumerate() {
                let bit = 1u64 << (vi & 63);
                let word = vi >> 6;
                for &chunk in viewer.chunks {
                    if let Some(slot) = vis.slots.get(&chunk) {
                        vis.bits[*slot][word] |= bit;
                    }
                }
            }
        }
    }

    fn refresh_incremental<S: std::hash::BuildHasher>(
        &mut self,
        pos: &[Vec3],
        viewers: &[Viewer<'_, S>],
        vis_words: usize,
    ) {
        let old_rows = self.vis.bits.len();
        self.used.clear();
        self.used.resize(old_rows, false);
        // Rows for chunks entities moved into; their bits are filled below.
        for &p in pos {
            let chunk = chunk_of(p);
            match self.vis.slots.get(&chunk) {
                Some(&slot) => {
                    if slot < old_rows {
                        self.used[slot] = true;
                    }
                }
                None => {
                    self.new_row(chunk, vis_words);
                }
            }
        }
        // Viewers whose loaded set changed since the rows were computed.
        self.changed.clear();
        for (vi, viewer) in viewers.iter().enumerate() {
            if viewer.chunks_epoch == 0 || viewer.chunks_epoch != self.viewers[vi].1 {
                self.changed.push(vi);
            }
        }
        if !self.changed.is_empty() && old_rows > 0 {
            let mut need_full = false;
            for &vi in &self.changed {
                if viewers[vi].chunks_delta.is_none() {
                    need_full = true;
                    break;
                }
            }
            if need_full {
                self.by_slot.clear();
                self.by_slot.resize(self.vis.bits.len(), (0, 0));
                for (&chunk, &slot) in self.vis.slots.iter() {
                    self.by_slot[slot] = chunk;
                }
            }
            let mut row_dirty = std::mem::take(&mut self.row_dirty_scratch);
            row_dirty.clear();
            row_dirty.resize(old_rows, false);
            for &vi in &self.changed {
                let bit = 1u64 << (vi & 63);
                let word = vi >> 6;
                if let Some((added, removed)) = viewers[vi].chunks_delta {
                    for &c in added.iter().chain(removed.iter()) {
                        let Some(&slot) = self.vis.slots.get(&c) else {
                            continue;
                        };
                        if slot >= old_rows || !self.used[slot] {
                            continue;
                        }
                        let has = viewers[vi].chunks.contains(&c);
                        let cell = &mut self.vis.bits[slot][word];
                        let prev = *cell;
                        let next = if has { prev | bit } else { prev & !bit };
                        if next != prev {
                            *cell = next;
                            row_dirty[slot] = true;
                        }
                    }
                } else {
                    for slot in 0..old_rows {
                        if !self.used[slot] {
                            continue;
                        }
                        let has = viewers[vi].chunks.contains(&self.by_slot[slot]);
                        let cell = &mut self.vis.bits[slot][word];
                        let prev = *cell;
                        let next = if has { prev | bit } else { prev & !bit };
                        if next != prev {
                            *cell = next;
                            row_dirty[slot] = true;
                        }
                    }
                }
            }
            for (slot, dirty) in row_dirty.iter().copied().enumerate() {
                if dirty {
                    let rev = self.vis.bump_rev();
                    self.vis.revs[slot] = rev;
                }
            }
            self.row_dirty_scratch = row_dirty;
        }
        // New rows see every viewer's current set.
        if self.vis.bits.len() > old_rows {
            let new_rows: Vec<((i32, i32), usize)> = self
                .vis
                .slots
                .iter()
                .filter(|(_, slot)| **slot >= old_rows)
                .map(|(chunk, slot)| (*chunk, *slot))
                .collect();
            for (chunk, slot) in new_rows {
                Self::row_bits(&mut self.vis.bits[slot], chunk, viewers);
            }
        }
        // Forget rows no entity stands in any more; their bits would go stale.
        if self.used.iter().any(|used| !used) {
            self.used.resize(self.vis.bits.len(), true);
            let mut remap = std::mem::take(&mut self.remap_scratch);
            remap.clear();
            remap.resize(self.used.len(), usize::MAX);
            let mut kept = Vec::with_capacity(self.used.len());
            let mut kept_revs = Vec::with_capacity(self.used.len());
            let old_bits = std::mem::take(&mut self.vis.bits);
            let old_revs = std::mem::take(&mut self.vis.revs);
            for (slot, (words, rev)) in old_bits.into_iter().zip(old_revs).enumerate() {
                if self.used[slot] {
                    remap[slot] = kept.len();
                    kept.push(words);
                    kept_revs.push(rev);
                } else {
                    let mut words = words;
                    words.clear();
                    self.pool.push(words);
                }
            }
            self.vis.bits = kept;
            self.vis.revs = kept_revs;
            self.vis.slots.retain(|_, slot| {
                let to = remap[*slot];
                *slot = to;
                to != usize::MAX
            });
            self.remap_scratch = remap;
        }
    }
}

type SharedVisCache = VisibilityCache;

thread_local! {
    static TRACK_SCRATCH: std::cell::RefCell<TrackScratch> =
        std::cell::RefCell::new(TrackScratch::default());
    static SINGLE_BATCH: std::cell::RefCell<SingleBatchBuf> =
        const {
            std::cell::RefCell::new(SingleBatchBuf {
                per_viewer: Vec::new(),
                per_viewer_framed: Vec::new(),
                offline: Vec::new(),
                shared_framed: Vec::new(),
            })
        };
    static SHARED_VIS: std::cell::RefCell<SharedVisCache> =
        std::cell::RefCell::new(VisibilityCache::default());
}

/// Bit `j` is set when viewer `j` of a full 64-viewer word is within squared radius `r2`
/// horizontally. A full word is contiguous in `vx`/`vz`, so AVX2 tests four viewers per step.
#[inline]
fn viewer_word_mask(xs: &[f64], zs: &[f64], px: f64, pz: f64, r2: f64) -> u64 {
    debug_assert!(xs.len() >= 64 && zs.len() >= 64);
    #[cfg(target_arch = "x86_64")]
    {
        if std::arch::is_x86_feature_detected!("avx2") {
            // SAFETY: the caller passes full 64-element slices and AVX2 was detected.
            return unsafe { viewer_word_mask_avx2(xs.as_ptr(), zs.as_ptr(), px, pz, r2) };
        }
    }
    let mut mask = 0u64;
    for j in 0..64 {
        let dx = xs[j] - px;
        let dz = zs[j] - pz;
        if dx * dx + dz * dz <= r2 {
            mask |= 1u64 << j;
        }
    }
    mask
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn viewer_word_mask_avx2(xs: *const f64, zs: *const f64, px: f64, pz: f64, r2: f64) -> u64 {
    use std::arch::x86_64::*;
    unsafe {
        let pxv = _mm256_set1_pd(px);
        let pzv = _mm256_set1_pd(pz);
        let r2v = _mm256_set1_pd(r2);
        let mut mask = 0u64;
        let mut j = 0usize;
        while j < 64 {
            let x = _mm256_loadu_pd(xs.add(j));
            let z = _mm256_loadu_pd(zs.add(j));
            let dx = _mm256_sub_pd(x, pxv);
            let dz = _mm256_sub_pd(z, pzv);
            let d2 = _mm256_add_pd(_mm256_mul_pd(dx, dx), _mm256_mul_pd(dz, dz));
            let cmp = _mm256_cmp_pd::<_CMP_LE_OQ>(d2, r2v);
            mask |= (_mm256_movemask_pd(cmp) as u64) << j;
            j += 4;
        }
        mask
    }
}

#[allow(clippy::too_many_arguments)]
fn track_slice_with<S: std::hash::BuildHasher>(
    positions: &[Vec3],
    velocities: &[Vec3],
    flags_slice: &mut [Flags],
    data_slice: &mut [crate::store::EntityData],
    viewers: &[Viewer<'_, S>],
    view: &RosterView<'_>,
    scratch: &mut TrackScratch,
    emit: &mut impl FnMut(EmitTarget<'_>, &Arc<[u8]>),
) {
    let TrackScratch {
        pkt_buf,
        paired_equipment,
        remap_bits,
    } = scratch;
    let vis_words = view.vis_words;
    let roster_id = view.roster_id;
    let vx = view.vx;
    let vz = view.vz;
    let vrange = view.vrange;
    let v_changed_bits = view.v_changed_bits;
    let any_viewer_changed = view.any_viewer_changed;
    // Dense order often keeps entities of one chunk adjacent; reuse the immutable visibility
    // row instead of hashing the same chunk coordinates again for every entity in it.
    let mut last_chunk = (i32::MIN, i32::MIN);
    let mut last_vis_row: Option<(&[u64], u64)> = None;

    for i in 0..data_slice.len() {
        let pos = positions[i];
        let vel = velocities[i];
        let mut flags = flags_slice[i];
        let data = &mut data_slice[i];
        let info = TrackingInfo::of(data.kind);
        if info.range == 0 {
            continue;
        }
        let any_seen = data.tracker.has_any_seen();
        if viewers.is_empty() && !any_seen {
            continue;
        }
        let mut synced_meta = any_seen;
        if synced_meta {
            crate::mob::sync_state_metadata(data);
        }
        let state = &mut data.tracker;
        if !state.started {
            state.started = true;
            state.base = pos;
            state.last_motion = vel;
            state.last_yaw = pack_degrees(data.yaw);
            state.last_pitch = pack_degrees(data.pitch);
            state.last_head_yaw = pack_degrees(data.head_yaw);
            state.was_on_ground = flags.has(Flags::ON_GROUND);
        }
        // Remap `seen_bits` only when the region's viewer roster changed or this entity arrived
        // from another region. On steady ticks `seen_roster_id == roster_id` skips this in O(1).
        if state.seen_roster_id != roster_id {
            remap_bits.clear();
            remap_bits.resize(vis_words, 0);
            if let Some(old_roster) = state.seen_roster.as_deref() {
                for (w, &word) in state.seen_bits.iter().enumerate() {
                    let mut m = word;
                    let base = w << 6;
                    while m != 0 {
                        let tz = m.trailing_zeros() as usize;
                        m &= m - 1;
                        if let Some(&key) = old_roster.get(base | tz) {
                            if let Some(&new_vi) = view.roster_index.get(&key) {
                                remap_bits[new_vi >> 6] |= 1u64 << (new_vi & 63);
                            } else {
                                state.absent.push((key, 0));
                            }
                        }
                    }
                }
            }
            if !state.absent.is_empty() {
                state.absent.retain(|&(key, _)| {
                    if let Some(&new_vi) = view.roster_index.get(&key) {
                        remap_bits[new_vi >> 6] |= 1u64 << (new_vi & 63);
                        false
                    } else {
                        true
                    }
                });
            }
            state.seen_bits.clear();
            state.seen_bits.extend_from_slice(remap_bits);
            state.seen_roster = Some(Arc::clone(view.roster));
            state.seen_roster_id = roster_id;
            state.has_paired = false;
        }
        if flags.has(Flags::REMOVED) {
            if any_seen {
                let packet = encode_arc(
                    &RemoveEntities {
                        ids: vec![VarInt(data.id)],
                    },
                    pkt_buf,
                );
                for (w, word) in state.seen_bits.iter_mut().enumerate() {
                    let m = std::mem::take(word);
                    if m != 0 {
                        let bits = [m];
                        emit(
                            EmitTarget::Bits {
                                words: &bits,
                                base: w << 6,
                            },
                            &packet,
                        );
                    }
                }
                for (key, _) in state.absent.drain(..) {
                    emit(EmitTarget::Offline(key), &packet);
                }
            }
            continue;
        }
        let mut remove_packet: Option<Arc<[u8]>> = None;
        // Players missing from the region: keep them through a hand-off, then let go.
        if !state.absent.is_empty() {
            let entity_id = data.id;
            state.absent.retain_mut(|(key, absent)| {
                *absent += 1;
                if *absent > ABSENT_GRACE_TICKS {
                    let pkt = remove_packet.get_or_insert_with(|| {
                        encode_arc(
                            &RemoveEntities {
                                ids: vec![VarInt(entity_id)],
                            },
                            pkt_buf,
                        )
                    });
                    emit(EmitTarget::Offline(*key), pkt);
                    false
                } else {
                    true
                }
            });
        }
        // Pairing (vanilla `TrackedEntity.updatePlayer`) via dense bitsets and SoA viewer coords.
        let chunk = chunk_of(pos);
        let vis_row = if chunk == last_chunk {
            last_vis_row
        } else {
            let row = view.vis.get(&chunk);
            last_chunk = chunk;
            last_vis_row = row;
            row
        };
        let row_rev = vis_row.map_or(0, |(_, rev)| rev);
        let px = pos.x;
        let pz = pos.z;
        let entity_step = if state.has_paired {
            (px - state.last_pair_x).abs() + (pz - state.last_pair_z).abs()
        } else {
            f64::INFINITY
        };
        let total_step = entity_step + view.max_viewer_step;
        let can_skip_margin = state.has_paired
            && chunk == state.last_pair_chunk
            && row_rev == state.last_row_rev
            && !view.any_vrange_changed
            && total_step < state.safe_margin;
        if can_skip_margin {
            state.safe_margin -= total_step;
            state.last_pair_x = px;
            state.last_pair_z = pz;
        } else {
            let entity_moved = !state.has_paired
                || entity_step > 0.0
                || chunk != state.last_pair_chunk
                || row_rev != state.last_row_rev;
            if (entity_moved || any_viewer_changed) && vis_words > 0 {
                if state.seen_bits.len() != vis_words {
                    state.seen_bits.resize(vis_words, 0);
                }
                let vis_bits = vis_row.map(|(bits, _)| bits);
                let mut pairing_packets: Option<Vec<Arc<[u8]>>> = None;
                let erange = info.range;
                let uniform_range = view.min_vrange >= erange;
                let ur = f64::from(erange);
                let ur2 = ur * ur;
                let ur2_4 = 4.0 * ur2;
                let u_inv_2r = 0.5 / ur;
                let u_inv_3r = 1.0 / (3.0 * ur);
                // Conservative range bounds from the roster's viewer bounding box: if every
                // viewer is within range (or none is), the per-viewer scan can be skipped and
                // clusters of many viewers still get a safe margin to skip whole ticks later.
                let max_dx = (px - view.min_x).abs().max((px - view.max_x).abs());
                let max_dz = (pz - view.min_z).abs().max((pz - view.max_z).abs());
                let max_d2 = max_dx * max_dx + max_dz * max_dz;
                let min_dx = (view.min_x - px).max(px - view.max_x).max(0.0);
                let min_dz = (view.min_z - pz).max(pz - view.max_z).max(0.0);
                let min_d2 = min_dx * min_dx + min_dz * min_dz;
                let all_in_range = uniform_range && !vx.is_empty() && max_d2 <= ur2;
                let all_out_of_range = uniform_range && !vx.is_empty() && min_d2 > ur2;
                let bbox_margin = if all_in_range {
                    Some(ur - max_d2.sqrt())
                } else if all_out_of_range {
                    Some(min_d2.sqrt() - ur)
                } else {
                    None
                };
                // Compute a full-row `safe_margin` whenever we evaluate all viewers in `vis_bits`
                // (either the entity moved or every viewer in the roster changed this tick). The
                // bbox gives a margin for any roster size; the exact per-viewer scan is kept for
                // small rosters where the bbox cannot decide.
                let full_margin = (entity_moved || view.all_viewers_changed)
                    && (bbox_margin.is_some() || vx.len() <= MARGIN_MAX_VIEWERS);
                let mut min_margin = bbox_margin.unwrap_or(f64::INFINITY);
                // When the entity moved and the bounding box decides every viewer's range,
                // each word's target mask is already known. If the stored pairing bits equal
                // it, no viewer starts or stops tracking, so the per-word pass is skipped.
                let steady_bits = entity_moved
                    && if all_in_range {
                        match vis_bits {
                            Some(bits) => {
                                bits.len() >= vis_words
                                    && state.seen_bits[..vis_words] == bits[..vis_words]
                            }
                            None => state.seen_bits[..vis_words].iter().all(|&w| w == 0),
                        }
                    } else if all_out_of_range {
                        state.seen_bits[..vis_words].iter().all(|&w| w == 0)
                    } else {
                        false
                    };
                if !steady_bits {
                    for w in 0..vis_words {
                        let old_w = data.tracker.seen_bits[w];
                        let vis_w = vis_bits.map_or(0, |bits| bits[w]);
                        if old_w == 0 && vis_w == 0 {
                            continue;
                        }
                        if !entity_moved && ((old_w | vis_w) & v_changed_bits[w]) == 0 {
                            continue;
                        }
                        let base_vi = w << 6;
                        let mut new_w = if !entity_moved {
                            old_w & !v_changed_bits[w]
                        } else {
                            0u64
                        };
                        let mut m = if !entity_moved {
                            vis_w & v_changed_bits[w]
                        } else {
                            vis_w
                        };
                        if all_in_range {
                            new_w = if entity_moved { vis_w } else { new_w | vis_w };
                        } else if all_out_of_range {
                            new_w = if entity_moved { 0 } else { new_w };
                        } else if uniform_range
                            && !full_margin
                            && vis_w != 0
                            && base_vi + 64 <= vx.len()
                        {
                            // Compare all 64 viewers of a full word directly (AVX2 four at a time
                            // where available) and keep only those whose chunk is visible.
                            let xs = &vx[base_vi..base_vi + 64];
                            let zs = &vz[base_vi..base_vi + 64];
                            new_w = viewer_word_mask(xs, zs, px, pz, ur2) & vis_w;
                        } else if uniform_range {
                            while m != 0 {
                                let tz = m.trailing_zeros() as usize;
                                m &= m - 1;
                                let vi = base_vi | tz;
                                let dx = vx[vi] - px;
                                let dz = vz[vi] - pz;
                                let d2 = dx * dx + dz * dz;
                                if d2 <= ur2 {
                                    new_w |= 1u64 << tz;
                                    if full_margin {
                                        let margin = (ur2 - d2) * u_inv_2r;
                                        if margin < min_margin {
                                            min_margin = margin;
                                        }
                                    }
                                } else if full_margin {
                                    let margin = if d2 >= ur2_4 {
                                        ur
                                    } else {
                                        (d2 - ur2) * u_inv_3r
                                    };
                                    if margin < min_margin {
                                        min_margin = margin;
                                    }
                                }
                            }
                        } else {
                            while m != 0 {
                                let tz = m.trailing_zeros() as usize;
                                m &= m - 1;
                                let vi = base_vi | tz;
                                let dx = vx[vi] - px;
                                let dz = vz[vi] - pz;
                                let d2 = dx * dx + dz * dz;
                                let r = f64::from(erange.min(vrange[vi]));
                                let r2 = r * r;
                                if d2 <= r2 {
                                    new_w |= 1u64 << tz;
                                    if full_margin {
                                        // Exact lower bound: r - sqrt(d2) = (r2 - d2)/(r + sqrt(d2)) >= (r2 - d2)/(2r).
                                        let margin = (r2 - d2) / (2.0 * r);
                                        if margin < min_margin {
                                            min_margin = margin;
                                        }
                                    }
                                } else if full_margin {
                                    // Exact lower bound: sqrt(d2) - r >= min(r, (d2 - r2)/(3r)).
                                    let margin = if d2 >= 4.0 * r2 {
                                        r
                                    } else {
                                        (d2 - r2) / (3.0 * r)
                                    };
                                    if margin < min_margin {
                                        min_margin = margin;
                                    }
                                }
                            }
                        }
                        let started_w = new_w & !old_w;
                        let stopped_w = old_w & !new_w;
                        if started_w != 0 {
                            let pkts = pairing_packets.get_or_insert_with(|| {
                                if !synced_meta {
                                    crate::mob::sync_state_metadata(data);
                                    synced_meta = true;
                                }
                                build_pairing_packets(data, pos, pkt_buf, paired_equipment)
                            });
                            let bit_words = [started_w];
                            for pkt in pkts.iter() {
                                emit(
                                    EmitTarget::Bits {
                                        words: &bit_words,
                                        base: base_vi,
                                    },
                                    pkt,
                                );
                            }
                        }
                        if stopped_w != 0 {
                            let pkt = remove_packet.get_or_insert_with(|| {
                                encode_arc(
                                    &RemoveEntities {
                                        ids: vec![VarInt(data.id)],
                                    },
                                    pkt_buf,
                                )
                            });
                            let bit_words = [stopped_w];
                            emit(
                                EmitTarget::Bits {
                                    words: &bit_words,
                                    base: base_vi,
                                },
                                pkt,
                            );
                        }
                        data.tracker.seen_bits[w] = new_w;
                    }
                }
                data.tracker.has_paired = true;
                data.tracker.last_pair_x = px;
                data.tracker.last_pair_z = pz;
                data.tracker.last_pair_chunk = chunk;
                data.tracker.last_row_rev = row_rev;
                data.tracker.safe_margin = if full_margin { min_margin } else { 0.0 };
            }
        }
        send_changes_arc(
            data,
            pos,
            vel,
            &mut flags,
            info,
            pkt_buf,
            &mut |bits, pkt| {
                emit(
                    EmitTarget::Bits {
                        words: bits,
                        base: 0,
                    },
                    pkt,
                )
            },
        );
        flags_slice[i] = flags;
    }
}

/// The syncable default attributes of a living entity. An equine's rolled movement speed and
/// jump strength replace the type's defaults, as `AbstractHorse.randomizeAttributes` does.
pub fn default_attributes(data: &crate::store::EntityData) -> Vec<AttributeSnapshot> {
    let Some(state) = &data.mob else {
        return Vec::new();
    };
    let tuned = state.tuned;
    let kind_attributes = ferrite_data::entity_props::get(data.kind).attributes;
    // A scale someone set is sent even where the type's list leaves the default out.
    let scale = tuned.scale.filter(|_| {
        kind_attributes
            .iter()
            .all(|(name, _)| !name.ends_with("scale"))
    });
    kind_attributes
        .iter()
        .copied()
        .chain(scale.map(|scale| ("minecraft:scale", f64::from(scale))))
        .filter_map(|(name, base)| {
            let attribute = ferrite_data::registries::id("minecraft:attribute", name)?;
            let short = name.strip_prefix("minecraft:").unwrap_or(name);
            let value = match short {
                "max_health" if tuned.max_health.is_some() => f64::from(state.max_health()),
                "movement_speed" if tuned.movement_speed.is_some() => {
                    tuned.movement_speed.unwrap_or(base)
                }
                "armor" => (base + f64::from(tuned.armor_bonus)).clamp(0.0, 30.0),
                "armor_toughness" => (base + f64::from(tuned.toughness_bonus)).clamp(0.0, 20.0),
                "scale" => tuned.scale.map_or(base, f64::from),
                "movement_speed" if state.speed > 0.0 => f64::from(state.speed),
                "jump_strength" if state.jump > 0.0 => f64::from(state.jump),
                _ => base,
            };
            Some(AttributeSnapshot {
                attribute: VarInt(attribute),
                base: value,
                modifiers: Vec::new(),
            })
        })
        .collect()
}

/// Vanilla `ServerEntity.sendChanges`.
#[allow(clippy::too_many_arguments)]
fn send_changes_arc(
    data: &mut crate::store::EntityData,
    pos: Vec3,
    vel: Vec3,
    flags: &mut Flags,
    info: TrackingInfo,
    pkt_buf: &mut Vec<u8>,
    emit_bits: &mut impl FnMut(&[u64], &Arc<[u8]>),
) {
    let id = VarInt(data.id);
    let on_ground = flags.has(Flags::ON_GROUND);
    let seen_bits = &data.tracker.seen_bits;
    let bits_any = |bits: &[u64]| bits.iter().any(|&w| w != 0);
    let mut broadcast_pkt = |packet: &Arc<[u8]>| {
        emit_bits(seen_bits, packet);
    };
    // `track_slice` already synced the state-backed metadata for this tick before pairing.
    let base = &mut data.tracker.base;
    let last_yaw = &mut data.tracker.last_yaw;
    let last_pitch = &mut data.tracker.last_pitch;
    let last_head_yaw = &mut data.tracker.last_head_yaw;
    let last_motion = &mut data.tracker.last_motion;
    let tick_count = &mut data.tracker.tick_count;
    let teleport_delay = &mut data.tracker.teleport_delay;
    let was_on_ground = &mut data.tracker.was_on_ground;
    if flags.has(Flags::TELEPORTED) {
        flags.set(Flags::TELEPORTED, false);
        if bits_any(seen_bits) {
            let pkt = encode_arc(
                &TeleportEntity {
                    id,
                    x: pos.x,
                    y: pos.y,
                    z: pos.z,
                    velocity_x: vel.x,
                    velocity_y: vel.y,
                    velocity_z: vel.z,
                    yaw: data.yaw,
                    pitch: data.pitch,
                    relatives: 0,
                    on_ground,
                },
                pkt_buf,
            );
            broadcast_pkt(&pkt);
        }
        *base = pos;
        *last_yaw = pack_degrees(data.yaw);
        *last_pitch = pack_degrees(data.pitch);
        *was_on_ground = on_ground;
        *teleport_delay = 0;
    }
    let scheduled = info
        .interval
        .is_some_and(|i| (*tick_count).is_multiple_of(i));
    if flags.has(Flags::NEEDS_SYNC)
        || scheduled
        || data.metadata.is_dirty()
        || data.equipment.is_dirty()
    {
        let has_present = bits_any(seen_bits);
        let yaw = pack_degrees(data.yaw);
        let pitch = pack_degrees(data.pitch);
        let send_rotation = yaw != *last_yaw || pitch != *last_pitch;
        *teleport_delay += 1;
        let changed = (pos - *base).length_sqr() >= POSITION_TOLERANCE;
        let send_position = changed || (*tick_count).is_multiple_of(FORCED_POS_UPDATE_PERIOD);
        let delta = [
            quantize(pos.x) - quantize(base.x),
            quantize(pos.y) - quantize(base.y),
            quantize(pos.z) - quantize(base.z),
        ];
        let fits = delta.iter().all(|d| i16::try_from(*d).is_ok());
        let precise = info.is_item && {
            let (has_x, has_z) = (delta[0] != 0, delta[2] != 0);
            (flags.has(Flags::VERTICAL_COLLISION)
                && (has_x && precision_loss(pos.x) != 0.0 || has_z && precision_loss(pos.z) != 0.0))
                || (flags.has(Flags::HORIZONTAL_COLLISION)
                    && (has_x && precision_loss(pos.z) != 0.0
                        || has_z && precision_loss(pos.x) != 0.0))
        };
        // (packet, has position, has rotation)
        let movement = if *teleport_delay > FORCED_TELEPORT_PERIOD
            || *was_on_ground != on_ground
            || (send_position && (!fits || precise))
        {
            *was_on_ground = on_ground;
            *teleport_delay = 0;
            Some((
                has_present.then(|| {
                    encode_arc(
                        &EntityTeleport {
                            id,
                            path_type: VarInt(0),
                            x: pos.x,
                            y: pos.y,
                            z: pos.z,
                            yaw: data.yaw,
                            pitch: data.pitch,
                            on_ground,
                        },
                        pkt_buf,
                    )
                }),
                true,
                true,
            ))
        } else if send_position {
            let properties = VarInt(i32::from(on_ground));
            let (dx, dy, dz) = (delta[0] as i16, delta[1] as i16, delta[2] as i16);
            Some(if send_rotation {
                (
                    has_present.then(|| {
                        encode_arc(
                            &EntityMoveRotation {
                                id,
                                properties,
                                dx,
                                dy,
                                dz,
                                yaw,
                                pitch,
                            },
                            pkt_buf,
                        )
                    }),
                    true,
                    true,
                )
            } else {
                (
                    has_present.then(|| {
                        encode_arc(
                            &EntityMove {
                                id,
                                properties,
                                dx,
                                dy,
                                dz,
                            },
                            pkt_buf,
                        )
                    }),
                    true,
                    false,
                )
            })
        } else if send_rotation {
            Some((
                has_present.then(|| {
                    encode_arc(
                        &EntityRotation {
                            id,
                            on_ground,
                            yaw,
                            pitch,
                        },
                        pkt_buf,
                    )
                }),
                false,
                true,
            ))
        } else {
            None
        };
        if flags.has(Flags::NEEDS_SYNC) || info.track_deltas {
            let diff = (vel - *last_motion).length_sqr();
            if diff > 1.0E-7 || diff > 0.0 && vel.length_sqr() == 0.0 {
                *last_motion = vel;
                if has_present {
                    let pkt = encode_arc(
                        &SetEntityMotion {
                            id,
                            velocity: LpVec3([vel.x, vel.y, vel.z]),
                        },
                        pkt_buf,
                    );
                    broadcast_pkt(&pkt);
                }
            }
        }
        if let Some((packet, has_position, has_rotation)) = movement {
            if let Some(pkt) = packet {
                broadcast_pkt(&pkt);
            }
            if has_position {
                *base = pos;
            }
            if has_rotation {
                *last_yaw = yaw;
                *last_pitch = pitch;
            }
        }
        if has_present {
            if let Some(values) = data.metadata.pack_dirty() {
                let values = crate::store::with_item_components(
                    values,
                    data.item.as_ref(),
                    data.framed.as_deref(),
                    data.thrown_potion.as_ref(),
                );
                let pkt = encode_arc(&SetEntityData { id, values }, pkt_buf);
                broadcast_pkt(&pkt);
            }
            if data.equipment.is_dirty() {
                let dirty_equipment = data.equipment.take_dirty_wire_slots();
                if !dirty_equipment.is_empty() {
                    let pkt = encode_arc(
                        &SetEquipment {
                            entity_id: VarInt(data.id),
                            slots: dirty_equipment,
                        },
                        pkt_buf,
                    );
                    broadcast_pkt(&pkt);
                }
            }
        }
        let head = pack_degrees(data.head_yaw);
        if head != *last_head_yaw {
            if bits_any(seen_bits) {
                let pkt = encode_arc(&EntityHeadRotation { id, yaw: head }, pkt_buf);
                broadcast_pkt(&pkt);
            }
            *last_head_yaw = head;
        }
        flags.set(Flags::NEEDS_SYNC, false);
    }
    *tick_count += 1;
}

/// Moves an entity with an explicit teleport (`Entity.teleportTo`): the next tracker tick
/// sends `teleport_entity` instead of a movement delta.
pub fn teleport(store: &mut EntityStore, key: crate::EntityKey, pos: Vec3, vel: Vec3) {
    if store.data(key).is_none() {
        return;
    }
    store.set_pos(key, pos);
    store.set_vel(key, vel);
    if let Some(flags) = store.flags_mut(key) {
        flags.set(Flags::TELEPORTED, true);
        flags.set(Flags::NEEDS_SYNC, true);
    }
}

/// Flags an entity for removal, so its trackers receive `remove_entities` on the next tick.
pub fn remove(store: &mut EntityStore, key: crate::EntityKey) {
    if let Some(flags) = store.flags_mut(key) {
        flags.set(Flags::REMOVED, true);
    }
}

/// Sends a packet to every player tracking an entity (vanilla `sendToTrackingPlayers`).
pub fn broadcast<P: Packet>(
    store: &EntityStore,
    key: crate::EntityKey,
    packet: &P,
    sink: &mut Sink<'_>,
) {
    if let Some(data) = store.data(key) {
        let bytes: Arc<[u8]> = encode(packet).into();
        for viewer in data.tracker.viewers() {
            sink(viewer, &bytes);
        }
    }
}

/// Zero-copy [`broadcast`] sending a shared `Arc<[u8]>` buffer.
pub fn broadcast_arc<P: Packet>(
    store: &EntityStore,
    key: crate::EntityKey,
    packet: &P,
    sink: &mut ArcSink<'_>,
) {
    if let Some(data) = store.data(key) {
        let bytes: Arc<[u8]> = encode(packet).into();
        for viewer in data.tracker.viewers() {
            sink(viewer, &bytes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effect::{Effect, MobEffectInstance};
    use crate::id::{allocate_id, random_uuid};
    use crate::metadata::item::ITEM;
    use crate::store::{EntityData, EntityRecord};
    use ferrite_protocol::{
        Decode,
        packets::play::{ItemStack, MetaValue, UpdateMobEffect},
    };

    fn item_kind() -> u16 {
        ferrite_data::entity_props::by_name("item").unwrap().id
    }

    fn spawn(store: &mut EntityStore, pos: Vec3) -> crate::EntityKey {
        let mut data = EntityData::new(allocate_id(), random_uuid(), item_kind(), 0.25, 0.25);
        data.metadata
            .define(ITEM, MetaValue::ItemStack(ItemStack::default()));
        data.metadata.set(
            ITEM,
            MetaValue::ItemStack(ItemStack {
                count: 1,
                item_id: 1,
            }),
        );
        store.insert(EntityRecord {
            pos,
            vel: Vec3::ZERO,
            flags: Flags::default(),
            data,
        })
    }

    type Sent = Vec<(ViewerKey, i32, Vec<u8>)>;

    /// Runs one tracker tick and returns what each viewer received.
    fn tick(store: &mut EntityStore, viewers: &[Viewer]) -> Sent {
        let mut out = Vec::new();
        track(store, viewers, &mut |viewer, packet: &[u8]| {
            let mut body = packet;
            let id = VarInt::decode(&mut body).unwrap().0;
            out.push((viewer, id, body.to_vec()));
        });
        out
    }

    fn ids(packets: &Sent) -> Vec<i32> {
        packets.iter().map(|p| p.1).collect()
    }

    fn viewer(
        key: ViewerKey,
        x: f64,
        z: f64,
        view: i32,
        chunks: &HashSet<(i32, i32)>,
    ) -> Viewer<'_> {
        Viewer {
            key,
            pos: Vec3::new(x, 64.0, z),
            view_distance: view,
            chunks,
            chunks_epoch: 0,
            chunks_delta: None,
        }
    }

    #[test]
    fn framed_tracking_shares_full_broadcasts_and_sends_partial_views_to_their_viewers() {
        let chunks = HashSet::from([(0, 0)]);
        let keys = [
            (Uuid::from_u128(1), 0),
            (Uuid::from_u128(2), 0),
            (Uuid::from_u128(3), 0),
        ];
        let encoder = FrameEncoder::new_compressed(None, 6, false);

        // All viewers see the entity: one shared framed stream, no per-viewer bytes.
        let mut store = EntityStore::default();
        spawn(&mut store, Vec3::new(8.0, 64.0, 8.0));
        let viewers = [
            viewer(keys[0], 10.0, 10.0, 10, &chunks),
            viewer(keys[1], 10.0, 10.0, 10, &chunks),
        ];
        let mut cache = VisibilityCache::new();
        let mut shared: [Option<Arc<[u8]>>; 2] = [None, None];
        let mut personal: [Vec<u8>; 2] = [Vec::new(), Vec::new()];
        track_framed_cached(
            &mut store,
            &viewers,
            &mut cache,
            &encoder,
            &mut |vi, _, buf, shared_pkt| {
                shared[vi] = shared_pkt.cloned();
                personal[vi] = buf.clone();
            },
            &mut |_, _| {},
        );
        assert!(shared[0].as_ref().is_some_and(|b| !b.is_empty()));
        assert!(Arc::ptr_eq(
            shared[0].as_ref().unwrap(),
            shared[1].as_ref().unwrap()
        ));
        assert!(personal.iter().all(Vec::is_empty));

        // A third loaded viewer outside range gets none of the pairing stream: the remaining
        // two viewers receive their own framed copy instead of a shared broadcast.
        let mut store = EntityStore::default();
        spawn(&mut store, Vec3::new(8.0, 64.0, 8.0));
        let viewers = [
            viewer(keys[0], 10.0, 10.0, 10, &chunks),
            viewer(keys[1], 10.0, 10.0, 10, &chunks),
            viewer(keys[2], 105.0, 8.0, 10, &chunks),
        ];
        let mut cache = VisibilityCache::new();
        let mut called = [false; 3];
        let mut shared_seen = [false; 3];
        let mut personal_lens = [0usize; 3];
        track_framed_cached(
            &mut store,
            &viewers,
            &mut cache,
            &encoder,
            &mut |vi, _, buf, shared_pkt| {
                called[vi] = true;
                shared_seen[vi] = shared_pkt.is_some();
                personal_lens[vi] = buf.len();
            },
            &mut |_, _| {},
        );
        assert!(called[0] && called[1] && !called[2]);
        assert!(!shared_seen[0] && !shared_seen[1]);
        assert!(personal_lens[0] > 0 && personal_lens[1] > 0);
    }

    #[test]
    fn pairs_by_range_and_loaded_chunk() {
        let mut store = EntityStore::default();
        spawn(&mut store, Vec3::new(8.0, 64.0, 8.0));
        let chunks = HashSet::from([(0, 0)]);
        let none = HashSet::new();
        let near = (Uuid::from_u128(1), 0);
        let viewers = [
            viewer(near, 10.0, 10.0, 10, &chunks),
            // The entity's chunk was never sent to this player.
            viewer((Uuid::from_u128(2), 0), 10.0, 10.0, 10, &none),
            // Item range is 6 chunks = 96 blocks.
            viewer((Uuid::from_u128(3), 0), 8.0, 105.0, 10, &chunks),
        ];
        let packets = tick(&mut store, &viewers);
        // Pairing first; then, like vanilla, the tick-0 forced position and the data that is
        // still dirty from spawning.
        assert_eq!(
            ids(&packets),
            [
                AddEntity::ID,
                SetEntityData::ID,
                EntityMove::ID,
                SetEntityData::ID
            ]
        );
        assert!(packets.iter().all(|p| p.0 == near));
        let add = AddEntity::decode(&mut packets[0].2.as_slice()).unwrap();
        assert_eq!(add.entity_type.0, i32::from(item_kind()));
        let data = SetEntityData::decode(&mut packets[1].2.as_slice()).unwrap();
        assert_eq!(data.values.len(), 1);
        assert_eq!(data.values[0].index, ITEM);
        // A short view distance caps the range; walking out of it removes the entity.
        let viewers = [viewer(near, 8.0, 48.0, 2, &chunks)];
        assert_eq!(ids(&tick(&mut store, &viewers)), [RemoveEntities::ID]);
    }

    #[test]
    fn reordering_the_viewer_list_keeps_pairings_without_respawning() {
        // Pairings remember the index of their viewer; a reordered list must resolve them
        // through the key lookup and neither respawn nor drop anyone.
        let mut store = EntityStore::default();
        spawn(&mut store, Vec3::new(8.0, 64.0, 8.0));
        let chunks = HashSet::from([(0, 0)]);
        let keys: Vec<ViewerKey> = (1..=24).map(|n| (Uuid::from_u128(n), 0)).collect();
        let viewers: Vec<Viewer> = keys
            .iter()
            .map(|key| viewer(*key, 10.0, 10.0, 10, &chunks))
            .collect();
        let first = tick(&mut store, &viewers);
        for key in &keys {
            assert_eq!(
                first
                    .iter()
                    .filter(|p| p.0 == *key && p.1 == AddEntity::ID)
                    .count(),
                1
            );
        }
        let mut reversed: Vec<Viewer> = viewers.iter().rev().map(|v| Viewer { ..*v }).collect();
        // The viewer that is now first walks out of range with a short view distance.
        let leaver = reversed[0].key;
        reversed[0].view_distance = 0;
        let second = tick(&mut store, &reversed);
        assert!(
            second.iter().all(|p| p.1 != AddEntity::ID),
            "{:?}",
            ids(&second)
        );
        let removed: Vec<ViewerKey> = second
            .iter()
            .filter(|p| p.1 == RemoveEntities::ID)
            .map(|p| p.0)
            .collect();
        assert_eq!(removed, [leaver]);
        // Back in the original order the others are still paired, so nothing is respawned.
        let third = tick(&mut store, &viewers);
        let adds: Vec<ViewerKey> = third
            .iter()
            .filter(|p| p.1 == AddEntity::ID)
            .map(|p| p.0)
            .collect();
        assert_eq!(adds, [leaver]);
    }

    #[test]
    fn a_draining_batch_callback_receives_the_same_packets_and_leaves_nothing_behind() {
        let chunks = HashSet::from([(0, 0)]);
        let keys: Vec<ViewerKey> = (1..=20).map(|n| (Uuid::from_u128(n), 0)).collect();
        let viewers: Vec<Viewer> = keys
            .iter()
            .map(|key| viewer(*key, 10.0, 10.0, 10, &chunks))
            .collect();
        let collect = |store: &mut EntityStore, drain: bool| {
            let mut got: Vec<(usize, Vec<Vec<u8>>)> = Vec::new();
            track_arc_batched(store, &viewers, &mut |vi, _key, pkts| {
                let taken: Vec<Arc<[u8]>> = if drain {
                    #[allow(clippy::drain_collect)]
                    let moved = pkts.drain(..).collect();
                    moved
                } else {
                    pkts.to_vec()
                };
                got.push((vi.unwrap(), taken.iter().map(|p| p.to_vec()).collect()));
            });
            got
        };
        let mut a = EntityStore::default();
        let mut b = EntityStore::default();
        // Same entity ids in both stores so the encoded bytes are comparable.
        let ka = spawn(&mut a, Vec3::new(8.0, 64.0, 8.0));
        let id = a.data(ka).unwrap().id;
        let kb = spawn(&mut b, Vec3::new(8.0, 64.0, 8.0));
        let uuid = a.data(ka).unwrap().uuid;
        {
            let data = b.data_mut(kb).unwrap();
            data.id = id;
            data.uuid = uuid;
        }
        let first_keep = collect(&mut a, false);
        let first_drain = collect(&mut b, true);
        assert_eq!(first_keep.len(), 20);
        assert_eq!(first_keep, first_drain);
        // Nothing is left behind in the per-viewer buffers: the next tick matches too.
        let second_keep = collect(&mut a, false);
        let second_drain = collect(&mut b, true);
        assert_eq!(second_keep, second_drain);
    }

    #[test]
    fn a_living_entity_sends_its_default_attributes_when_a_viewer_starts_tracking() {
        let mut store = EntityStore::default();
        let zombie = crate::mob::new_mob(
            crate::mob::MobKind::Zombie,
            Vec3::new(8.0, 64.0, 8.0),
            &mut crate::Rng::new(1),
        );
        let entity_id = zombie.data.id;
        store.insert(zombie);
        let chunks = HashSet::from([(0, 0)]);
        let viewers = [viewer((Uuid::from_u128(1), 0), 8.0, 8.0, 10, &chunks)];
        let packets = tick(&mut store, &viewers);
        let update = packets
            .iter()
            .find(|p| p.1 == UpdateAttributes::ID)
            .expect("a living entity sends its attributes");
        let update = UpdateAttributes::decode(&mut update.2.as_slice()).unwrap();
        assert_eq!(update.entity_id.0, entity_id);
        let health = update
            .attributes
            .iter()
            .find(|attribute| {
                Some(attribute.attribute.0)
                    == ferrite_data::registries::id("minecraft:attribute", "minecraft:max_health")
            })
            .expect("max health");
        assert!(
            (health.base - 20.0).abs() < 1e-9,
            "zombie health: {}",
            health.base
        );
        assert!(
            update
                .attributes
                .iter()
                .any(|attribute| Some(attribute.attribute.0)
                    == ferrite_data::registries::id(
                        "minecraft:attribute",
                        "minecraft:movement_speed"
                    )),
            "movement speed is synched"
        );
        // Items have no attributes, so they send no attribute packet.
        let mut store = EntityStore::default();
        spawn(&mut store, Vec3::new(8.0, 64.0, 8.0));
        assert!(
            tick(&mut store, &viewers)
                .iter()
                .all(|p| p.1 != UpdateAttributes::ID)
        );
    }

    #[test]
    fn a_skeleton_pairs_with_its_bow_in_the_main_hand() {
        let mut store = EntityStore::default();
        let skeleton = crate::mob::new_mob(
            crate::mob::MobKind::Skeleton,
            Vec3::new(8.0, 64.0, 8.0),
            &mut crate::Rng::new(1),
        );
        let id = skeleton.data.id;
        store.insert(skeleton);
        let chunks = HashSet::from([(0, 0)]);
        let viewers = [viewer((Uuid::from_u128(1), 0), 8.0, 8.0, 10, &chunks)];
        let packets = tick(&mut store, &viewers);
        let packet = packets
            .iter()
            .find(|p| p.1 == SetEquipment::<ferrite_item::ItemStack>::ID)
            .expect("a skeleton pairs with its bow");
        let decoded =
            SetEquipment::<ferrite_item::ItemStack>::decode(&mut packet.2.as_slice()).unwrap();
        assert_eq!(decoded.entity_id.0, id);
        assert_eq!(decoded.slots.len(), 1);
        assert_eq!(decoded.slots[0].0, crate::mob::MAIN_HAND);
        assert_eq!(
            decoded.slots[0].1.item,
            ferrite_item::item_id("minecraft:bow").unwrap()
        );
        assert_eq!(decoded.slots[0].1.count, 1);
    }

    #[test]
    fn any_mob_with_custom_six_slot_equipment_pairs_all_non_empty_slots() {
        let mut store = EntityStore::default();
        let zombie = crate::mob::new_mob(
            crate::mob::MobKind::Zombie,
            Vec3::new(8.0, 64.0, 8.0),
            &mut crate::Rng::new(2),
        );
        let id = zombie.data.id;
        let key = store.insert(zombie);
        let sword = ferrite_item::item_id("minecraft:iron_sword").unwrap();
        let helmet = ferrite_item::item_id("minecraft:diamond_helmet").unwrap();
        assert!(crate::mob::set_equipment(
            &mut store,
            key,
            crate::mob::MAIN_HAND as usize,
            sword
        ));
        assert!(crate::mob::set_equipment(&mut store, key, 5, helmet));
        let chunks = HashSet::from([(0, 0)]);
        let viewers = [viewer((Uuid::from_u128(1), 0), 8.0, 8.0, 10, &chunks)];
        let packets = tick(&mut store, &viewers);
        let packet = packets
            .iter()
            .find(|p| p.1 == SetEquipment::<ferrite_item::ItemStack>::ID)
            .expect("zombie pairs with custom equipment");
        let decoded =
            SetEquipment::<ferrite_item::ItemStack>::decode(&mut packet.2.as_slice()).unwrap();
        assert_eq!(decoded.entity_id.0, id);
        assert_eq!(decoded.slots.len(), 2);
        assert!(
            decoded
                .slots
                .iter()
                .any(|(slot, s)| *slot == 0 && s.item == sword)
        );
        assert!(
            decoded
                .slots
                .iter()
                .any(|(slot, s)| *slot == 5 && s.item == helmet)
        );
    }

    #[test]
    fn a_vehicle_sends_its_passengers_when_a_viewer_starts_tracking() {
        let mut store = EntityStore::default();
        let mut vehicle = crate::mob::new_mob(
            crate::mob::MobKind::Zombie,
            Vec3::new(8.0, 64.0, 8.0),
            &mut crate::Rng::new(1),
        );
        let vehicle_id = vehicle.data.id;
        vehicle.data.tracker.passengers = vec![77];
        store.insert(vehicle);
        let chunks = HashSet::from([(0, 0)]);
        let viewers = [viewer((Uuid::from_u128(1), 0), 8.0, 8.0, 10, &chunks)];
        let packets = tick(&mut store, &viewers);
        let packet = packets
            .iter()
            .find(|p| p.1 == SetPassengers::ID)
            .expect("a paired vehicle sends its passengers");
        let decoded = SetPassengers::decode(&mut packet.2.as_slice()).unwrap();
        assert_eq!(decoded.vehicle.0, vehicle_id);
        assert_eq!(
            decoded.passengers.iter().map(|id| id.0).collect::<Vec<_>>(),
            vec![77]
        );
    }

    #[test]
    fn a_bobber_spawn_packet_carries_its_owners_entity_id() {
        let mut store = EntityStore::default();
        let record = crate::bobber::cast(
            Uuid::from_u128(9),
            41,
            Vec3::new(8.0, 64.0, 8.0),
            0.0,
            0.0,
            0,
            &mut crate::Rng::new(1),
        );
        let kind = record.data.kind;
        store.insert(record);
        let chunks = HashSet::from([(0, 0)]);
        let viewers = [viewer((Uuid::from_u128(1), 0), 8.0, 8.0, 10, &chunks)];
        let packets = tick(&mut store, &viewers);
        let add = packets
            .iter()
            .find(|p| p.1 == AddEntity::ID)
            .expect("the bobber is spawned for a nearby viewer");
        let add = AddEntity::decode(&mut add.2.as_slice()).unwrap();
        assert_eq!(add.entity_type.0, i32::from(kind));
        assert_eq!(add.data.0, 41);
    }

    fn assert_rows_match_scan(cache: &VisibilityCache, pos: &[Vec3], viewers: &[Viewer<'_>]) {
        for &p in pos {
            let chunk = chunk_of(p);
            let row = cache.vis.get(&chunk).expect("row for every entity chunk");
            for (vi, viewer) in viewers.iter().enumerate() {
                assert_eq!(
                    (row.0[vi >> 6] >> (vi & 63)) & 1 != 0,
                    viewer.chunks.contains(&chunk),
                    "viewer {vi} chunk {chunk:?}"
                );
            }
        }
        let unique: HashSet<(i32, i32)> = pos.iter().map(|p| chunk_of(*p)).collect();
        assert_eq!(
            cache.vis.bits.len(),
            unique.len(),
            "no row outlives its chunk"
        );
    }

    fn epoch_viewers<'a>(
        sets: &'a [HashSet<(i32, i32)>],
        epochs: &[u64],
        skip: Option<usize>,
    ) -> Vec<Viewer<'a>> {
        sets.iter()
            .enumerate()
            .filter(|(i, _)| Some(*i) != skip)
            .map(|(i, set)| Viewer {
                key: (Uuid::from_u128(i as u128 + 1), 0),
                pos: Vec3::new(0.0, 64.0, 0.0),
                view_distance: 8,
                chunks: set,
                chunks_epoch: epochs[i],
                chunks_delta: None,
            })
            .collect()
    }

    fn grid_positions() -> Vec<Vec3> {
        (0..40)
            .map(|i| {
                Vec3::new(
                    f64::from(i % 10) * 16.0 + 3.0,
                    64.0,
                    f64::from(i / 10) * 16.0,
                )
            })
            .collect()
    }

    #[test]
    fn the_visibility_cache_equals_a_scan_through_every_kind_of_change() {
        let mut sets: Vec<HashSet<(i32, i32)>> = (0..70)
            .map(|i| {
                (-3..=3)
                    .flat_map(|x| (-3..=3).map(move |z| (x + i % 9, z + i / 9)))
                    .collect()
            })
            .collect();
        let mut epochs: Vec<u64> = (1..=70).collect();
        let mut next_epoch = 100;
        let mut pos = grid_positions();
        let mut cache = VisibilityCache::new();

        let viewers = epoch_viewers(&sets, &epochs, None);
        cache.refresh(&pos, &viewers);
        assert!(cache.last_full);
        assert_rows_match_scan(&cache, &pos, &viewers);

        // Nothing changed: reused as is.
        cache.refresh(&pos, &viewers);
        assert!(!cache.last_full);
        assert_rows_match_scan(&cache, &pos, &viewers);

        // A viewer's set changed (and its epoch with it), including one past a word boundary.
        for who in [3, 66] {
            sets[who].insert((2, 2));
            sets[who].remove(&(-3, -3));
            next_epoch += 1;
            epochs[who] = next_epoch;
            let viewers = epoch_viewers(&sets, &epochs, None);
            cache.refresh(&pos, &viewers);
            assert!(!cache.last_full);
            assert_rows_match_scan(&cache, &pos, &viewers);
        }

        // Entities walk into new chunks and leave old ones.
        pos = pos[..25].to_vec();
        pos.push(Vec3::new(500.0, 64.0, 500.0));
        pos.push(Vec3::new(-300.0, 64.0, 7.0));
        let viewers = epoch_viewers(&sets, &epochs, None);
        cache.refresh(&pos, &viewers);
        assert!(!cache.last_full);
        assert_rows_match_scan(&cache, &pos, &viewers);

        // Rows that were dropped come back with current bits, not their old ones.
        sets[0].insert((0, 0));
        next_epoch += 1;
        epochs[0] = next_epoch;
        pos = grid_positions();
        let viewers = epoch_viewers(&sets, &epochs, None);
        cache.refresh(&pos, &viewers);
        assert_rows_match_scan(&cache, &pos, &viewers);

        // Epoch 0 means unknown: never reused, always re-probed.
        let mut unknown = epochs.clone();
        unknown[10] = 0;
        let viewers = epoch_viewers(&sets, &unknown, None);
        cache.refresh(&pos, &viewers);
        sets[10].insert((9, 3));
        let viewers = epoch_viewers(&sets, &unknown, None);
        cache.refresh(&pos, &viewers);
        assert_rows_match_scan(&cache, &pos, &viewers);

        // A viewer leaves: every index shifts, so the rows are rebuilt.
        let viewers = epoch_viewers(&sets, &epochs, Some(5));
        cache.refresh(&pos, &viewers);
        assert!(cache.last_full);
        assert_rows_match_scan(&cache, &pos, &viewers);
        // ... and one joins back.
        let viewers = epoch_viewers(&sets, &epochs, None);
        cache.refresh(&pos, &viewers);
        assert!(cache.last_full);
        assert_rows_match_scan(&cache, &pos, &viewers);
    }

    #[test]
    fn a_pairing_to_a_viewer_missing_from_the_list_does_not_scan_the_list_each_time() {
        let sets: Vec<HashSet<(i32, i32)>> = (0..40).map(|_| HashSet::new()).collect();
        let epochs = vec![1; 40];
        let viewers = epoch_viewers(&sets, &epochs, None);
        let grid = ViewerGrid::new(&viewers);
        assert!(grid.index_of.get().is_none());
        let absent = (Uuid::from_u128(9_999), 0);
        assert_eq!(grid.index_of_viewer(&viewers, absent), None);
        assert!(grid.index_of.get().is_some(), "a miss builds the lookup");
        let present = viewers[17].key;
        assert_eq!(grid.index_of_viewer(&viewers, present), Some(17));
        // Small lists keep the plain scan and build nothing.
        let few = epoch_viewers(&sets[..4], &epochs, None);
        let small = ViewerGrid::new(&few);
        assert_eq!(small.index_of_viewer(&few, few[2].key), Some(2));
        assert_eq!(small.index_of_viewer(&few, absent), None);
        assert!(small.index_of.get().is_none());
    }

    /// Past `GRID_MIN_VIEWERS` the grid picks the candidates; it must pair the near viewers, skip
    /// the far ones (a cell away included) and still tell a viewer that walked off to stop.
    #[test]
    fn the_viewer_grid_pairs_the_same_viewers_as_a_full_scan() {
        let mut store = EntityStore::default();
        spawn(&mut store, Vec3::new(8.0, 64.0, 8.0));
        let chunks = HashSet::from([(0, 0)]);
        let key = |n: u128| (Uuid::from_u128(n), 0);
        let mut viewers: Vec<Viewer> = (0..GRID_MIN_VIEWERS as u128)
            .map(|n| viewer(key(n), 1000.0 + 100.0 * n as f64, 1000.0, 10, &chunks))
            .collect();
        viewers.push(viewer(key(100), 10.0, 10.0, 10, &chunks));
        // Item range is 96 blocks: this one is in the next grid cell but inside the range.
        viewers.push(viewer(key(101), 8.0, 90.0, 10, &chunks));
        let packets = tick(&mut store, &viewers);
        let seen: HashSet<ViewerKey> = packets
            .iter()
            .filter(|p| p.1 == AddEntity::ID)
            .map(|p| p.0)
            .collect();
        assert_eq!(seen, HashSet::from([key(100), key(101)]));
        // The first viewer leaves the range; the entity still has to remove itself from them.
        viewers[17] = viewer(key(101), 8.0, 400.0, 10, &chunks);
        let packets = tick(&mut store, &viewers);
        let removed: Vec<ViewerKey> = packets
            .iter()
            .filter(|p| p.1 == RemoveEntities::ID)
            .map(|p| p.0)
            .collect();
        assert_eq!(removed, [key(101)]);
    }

    #[test]
    fn movement_uses_deltas_then_full_sync() {
        let mut store = EntityStore::default();
        let key = spawn(&mut store, Vec3::new(8.0, 64.0, 8.0));
        let chunks = HashSet::from([(0, 0), (1, 0)]);
        let viewers = [viewer((Uuid::from_u128(1), 0), 8.0, 8.0, 10, &chunks)];
        tick(&mut store, &viewers);
        // Off-interval ticks send nothing even though the item moved.
        store.set_pos(key, Vec3::new(8.5, 64.0, 8.0));
        assert!(tick(&mut store, &viewers).is_empty());
        // A forced sync sends the delta (0.5 block = 2048 units) right away.
        store.flags_mut(key).unwrap().set(Flags::NEEDS_SYNC, true);
        let packets = tick(&mut store, &viewers);
        assert_eq!(ids(&packets), [EntityMove::ID]);
        let moved = EntityMove::decode(&mut packets[0].2.as_slice()).unwrap();
        assert_eq!((moved.dx, moved.dy, moved.dz), (2048, 0, 0));
        // A move longer than 8 blocks cannot be a delta.
        store.set_pos(key, Vec3::new(20.0, 64.0, 8.0));
        store.flags_mut(key).unwrap().set(Flags::NEEDS_SYNC, true);
        assert_eq!(ids(&tick(&mut store, &viewers)), [EntityTeleport::ID]);
        // Landing changes on-ground, which forces a full sync as well.
        let flags = store.flags_mut(key).unwrap();
        flags.set(Flags::ON_GROUND, true);
        flags.set(Flags::NEEDS_SYNC, true);
        assert_eq!(ids(&tick(&mut store, &viewers)), [EntityTeleport::ID]);
        // Items track velocity, and only changed data values are sent.
        store.set_vel(key, Vec3::new(0.0, 0.2, 0.0));
        store.data_mut(key).unwrap().metadata.set(
            ITEM,
            MetaValue::ItemStack(ItemStack {
                count: 2,
                item_id: 1,
            }),
        );
        let packets = tick(&mut store, &viewers);
        assert_eq!(ids(&packets), [SetEntityMotion::ID, SetEntityData::ID]);
        let data = SetEntityData::decode(&mut packets[1].2.as_slice()).unwrap();
        assert_eq!(data.values.len(), 1);
        // Explicit teleports use teleport_entity.
        store.set_pos(key, Vec3::new(9.0, 70.0, 9.0));
        store.flags_mut(key).unwrap().set(Flags::TELEPORTED, true);
        assert_eq!(ids(&tick(&mut store, &viewers)), [TeleportEntity::ID]);
    }

    #[test]
    fn active_effects_reach_a_viewer_that_starts_tracking() {
        use crate::mob::{MobKind, new_mob};
        let mut store = EntityStore::default();
        let key = store.insert(new_mob(
            MobKind::Cow,
            Vec3::new(8.0, 64.0, 8.0),
            &mut crate::Rng::new(1),
        ));
        store
            .data_mut(key)
            .unwrap()
            .effects
            .add(MobEffectInstance::new(Effect::Invisibility.id(), 3600, 0));
        let chunks = HashSet::from([(0, 0)]);
        let viewers = [viewer((Uuid::from_u128(1), 0), 8.0, 8.0, 10, &chunks)];
        let packets = tick(&mut store, &viewers);
        let effect = packets
            .iter()
            .find(|packet| packet.1 == UpdateMobEffect::ID)
            .expect("new viewer receives the active effect");
        let effect = UpdateMobEffect::decode(&mut effect.2.as_slice()).unwrap();
        assert_eq!(effect.entity_id.0, store.data(key).unwrap().id);
        assert_eq!(effect.effect.0, Effect::Invisibility.id());
        assert_eq!(effect.duration.0, 3600);
    }

    #[test]
    fn mobs_are_tracked_moved_teleported_and_removed() {
        use crate::mob::{MobKind, new_mob};
        let mut store = EntityStore::default();
        let key = store.insert(new_mob(
            MobKind::Cow,
            Vec3::new(8.0, 64.0, 8.0),
            &mut crate::Rng::new(1),
        ));
        let chunks = HashSet::from([(0, 0)]);
        let viewers = [viewer((Uuid::from_u128(1), 0), 8.0, 8.0, 10, &chunks)];
        let packets = tick(&mut store, &viewers);
        assert_eq!(packets[0].1, AddEntity::ID);
        let add = AddEntity::decode(&mut packets[0].2.as_slice()).unwrap();
        assert_eq!(add.entity_type.0, i32::from(MobKind::Cow.entity_type()));
        // A cow updates every 3 ticks; a forced sync sends the delta right away.
        store.set_pos(key, Vec3::new(9.0, 64.0, 8.0));
        store.flags_mut(key).unwrap().set(Flags::NEEDS_SYNC, true);
        assert!(
            tick(&mut store, &viewers)
                .iter()
                .any(|packet| matches!(packet.1, EntityMove::ID | EntityMoveRotation::ID))
        );
        // An explicit teleport is not a movement delta.
        teleport(&mut store, key, Vec3::new(12.0, 66.0, 8.0), Vec3::ZERO);
        assert!(
            tick(&mut store, &viewers)
                .iter()
                .any(|packet| packet.1 == TeleportEntity::ID)
        );
        // Removal reaches the viewer.
        remove(&mut store, key);
        assert!(
            tick(&mut store, &viewers)
                .iter()
                .any(|packet| packet.1 == RemoveEntities::ID)
        );
    }

    #[test]
    fn absent_viewers_get_a_grace_period_and_removal_reaches_all() {
        let mut store = EntityStore::default();
        let key = spawn(&mut store, Vec3::new(8.0, 64.0, 8.0));
        let chunks = HashSet::from([(0, 0)]);
        let a = (Uuid::from_u128(1), 0);
        let b = (Uuid::from_u128(2), 0);
        let both = [
            viewer(a, 8.0, 8.0, 10, &chunks),
            viewer(b, 8.0, 8.0, 10, &chunks),
        ];
        tick(&mut store, &both);
        // `b` is in transit between regions: kept for the grace period, then removed.
        for _ in 0..ABSENT_GRACE_TICKS {
            assert!(tick(&mut store, &both[..1]).iter().all(|p| p.0 == a));
        }
        let packets = tick(&mut store, &both[..1]);
        assert_eq!(
            packets.iter().map(|p| (p.0, p.1)).collect::<Vec<_>>(),
            [(b, RemoveEntities::ID)]
        );
        // A reconnect is a new viewer and gets a fresh spawn.
        let again = [viewer((a.0, 1), 8.0, 8.0, 10, &chunks)];
        assert!(
            tick(&mut store, &again)
                .iter()
                .any(|p| p.1 == AddEntity::ID)
        );
        // Removal reaches everyone still tracking the entity.
        store.flags_mut(key).unwrap().set(Flags::REMOVED, true);
        let packets = tick(&mut store, &both[..1]);
        assert_eq!(
            packets.iter().filter(|p| p.1 == RemoveEntities::ID).count(),
            2
        );
    }

    #[test]
    fn equipment_change_broadcasts_set_equipment_and_late_viewers_receive_current_slots() {
        let mut store = EntityStore::default();
        let mut rng = crate::Rng::default();
        let mut zombie = crate::mob::new_mob(
            crate::mob::MobKind::Zombie,
            Vec3::new(8.0, 64.0, 8.0),
            &mut rng,
        );
        // `Zombie.populateDefaultEquipmentSlots` hands 5% of Hard spawns a weapon; start empty.
        crate::mob::set_equipment_stack_on_data(
            &mut zombie.data,
            crate::EquipmentSlot::MainHand,
            None,
        );
        zombie.data.equipment.clear_dirty();
        let key = store.insert(zombie);
        let chunks = HashSet::from([(0, 0)]);
        let a = (Uuid::from_u128(1), 0);
        let b = (Uuid::from_u128(2), 0);

        // Initial tracking with empty equipment sends no SetEquipment.
        let initial = tick(&mut store, &[viewer(a, 8.0, 8.0, 10, &chunks)]);
        assert!(
            initial
                .iter()
                .all(|p| p.1 != SetEquipment::<ferrite_item::ItemStack>::ID),
            "{:?}",
            initial.iter().map(|p| (p.1, p.2.len())).collect::<Vec<_>>()
        );

        // Equipping a helmet broadcasts SetEquipment to existing viewer `a`.
        let helmet = ferrite_item::ItemStack::from_name("minecraft:iron_helmet").unwrap();
        assert!(crate::mob::set_equipment_stack(
            &mut store,
            key,
            crate::EquipmentSlot::Head,
            Some(helmet.clone()),
        ));
        let updated = tick(&mut store, &[viewer(a, 8.0, 8.0, 10, &chunks)]);
        let eq_packet = updated
            .iter()
            .find(|p| p.0 == a && p.1 == SetEquipment::<ferrite_item::ItemStack>::ID)
            .expect("SetEquipment broadcast on change");
        let decoded =
            SetEquipment::<ferrite_item::ItemStack>::decode(&mut eq_packet.2.as_slice()).unwrap();
        assert_eq!(decoded.slots, vec![(5, helmet.clone())]);

        // A late viewer `b` starting to track receives the current helmet.
        let both = [
            viewer(a, 8.0, 8.0, 10, &chunks),
            viewer(b, 8.0, 8.0, 10, &chunks),
        ];
        let late = tick(&mut store, &both);
        let b_packet = late
            .iter()
            .find(|p| p.0 == b && p.1 == SetEquipment::<ferrite_item::ItemStack>::ID)
            .expect("late viewer receives current equipment");
        let b_decoded =
            SetEquipment::<ferrite_item::ItemStack>::decode(&mut b_packet.2.as_slice()).unwrap();
        assert_eq!(b_decoded.slots, vec![(5, helmet)]);

        // Clearing the helmet broadcasts ItemStack::empty() for slot 5.
        assert!(crate::mob::set_equipment_stack(
            &mut store,
            key,
            crate::EquipmentSlot::Head,
            None,
        ));
        let cleared = tick(&mut store, &both);
        let clear_packet = cleared
            .iter()
            .find(|p| p.0 == a && p.1 == SetEquipment::<ferrite_item::ItemStack>::ID)
            .expect("SetEquipment broadcast on clear");
        let clear_decoded =
            SetEquipment::<ferrite_item::ItemStack>::decode(&mut clear_packet.2.as_slice())
                .unwrap();
        assert_eq!(
            clear_decoded.slots,
            vec![(5, ferrite_item::ItemStack::empty())]
        );
    }

    #[test]
    fn per_type_metadata_reaches_existing_and_late_viewers() {
        let mut store = EntityStore::default();
        let mut rng = crate::Rng::new(7);
        let dragon = crate::mob::new_mob(
            crate::mob::MobKind::EnderDragon,
            Vec3::new(8.0, 80.0, 8.0),
            &mut rng,
        );
        let dragon_id = dragon.data.id;
        let dragon_key = store.insert(dragon);

        let mut zombie = crate::mob::new_mob(
            crate::mob::MobKind::Zombie,
            Vec3::new(8.0, 64.0, 8.0),
            &mut rng,
        );
        zombie.data.mob.as_mut().unwrap().age = -24_000;
        let zombie_id = zombie.data.id;
        let zombie_key = store.insert(zombie);

        let mut parrot = crate::mob::new_mob(
            crate::mob::MobKind::Parrot,
            Vec3::new(8.0, 64.0, 8.0),
            &mut rng,
        );
        parrot.data.mob.as_mut().unwrap().variant = Some(2);
        let parrot_id = parrot.data.id;
        store.insert(parrot);

        let chunks = HashSet::from([(0, 0)]);
        let a = (Uuid::from_u128(1), 0);
        let b = (Uuid::from_u128(2), 0);

        let initial = tick(&mut store, &[viewer(a, 8.0, 64.0, 10, &chunks)]);
        let zombie_meta = initial
            .iter()
            .filter_map(|p| {
                if p.0 == a && p.1 == SetEntityData::ID {
                    SetEntityData::decode(&mut p.2.as_slice()).ok()
                } else {
                    None
                }
            })
            .find(|pkt| pkt.id.0 == zombie_id)
            .expect("baby zombie metadata sent on initial pairing");
        assert!(zombie_meta.values.iter().any(|e| {
            e.index == crate::mob::ZOMBIE_BABY_INDEX
                && e.value == ferrite_protocol::packets::play::MetaValue::Boolean(true)
        }));
        let parrot_meta = initial
            .iter()
            .filter_map(|p| {
                if p.0 == a && p.1 == SetEntityData::ID {
                    SetEntityData::decode(&mut p.2.as_slice()).ok()
                } else {
                    None
                }
            })
            .find(|pkt| pkt.id.0 == parrot_id)
            .expect("parrot variant metadata sent on initial pairing");
        assert!(parrot_meta.values.iter().any(|e| {
            e.index == crate::tame::PARROT_VARIANT_INDEX
                && e.value == ferrite_protocol::packets::play::MetaValue::Int(2)
        }));

        // Mutate dragon phase and zombie drowned-conversion state; existing viewer `a` receives updates.
        store
            .data_mut(dragon_key)
            .unwrap()
            .mob
            .as_mut()
            .unwrap()
            .dragon_phase = crate::dragon::DragonPhase::PerchFlaming;
        store
            .data_mut(zombie_key)
            .unwrap()
            .mob
            .as_mut()
            .unwrap()
            .in_water_time = crate::ai::DROWNED_CONVERSION_TICKS;

        let updated = tick(&mut store, &[viewer(a, 8.0, 64.0, 10, &chunks)]);
        let dragon_update = updated
            .iter()
            .filter_map(|p| {
                if p.0 == a && p.1 == SetEntityData::ID {
                    SetEntityData::decode(&mut p.2.as_slice()).ok()
                } else {
                    None
                }
            })
            .find(|pkt| pkt.id.0 == dragon_id)
            .expect("dragon phase update broadcast to existing viewer");
        assert!(dragon_update.values.iter().any(|e| {
            e.index == crate::dragon::PHASE_INDEX
                && e.value == ferrite_protocol::packets::play::MetaValue::Int(5)
        }));
        let zombie_update = updated
            .iter()
            .filter_map(|p| {
                if p.0 == a && p.1 == SetEntityData::ID {
                    SetEntityData::decode(&mut p.2.as_slice()).ok()
                } else {
                    None
                }
            })
            .find(|pkt| pkt.id.0 == zombie_id)
            .expect("zombie drowned conversion update broadcast");
        assert!(zombie_update.values.iter().any(|e| {
            e.index == crate::mob::ZOMBIE_DROWNED_CONVERSION_INDEX
                && e.value == ferrite_protocol::packets::play::MetaValue::Boolean(true)
        }));

        // Late viewer `b` receives current dragon phase and zombie flags on pairing.
        let late = tick(
            &mut store,
            &[
                viewer(a, 8.0, 64.0, 10, &chunks),
                viewer(b, 8.0, 64.0, 10, &chunks),
            ],
        );
        let late_dragon = late
            .iter()
            .filter_map(|p| {
                if p.0 == b && p.1 == SetEntityData::ID {
                    SetEntityData::decode(&mut p.2.as_slice()).ok()
                } else {
                    None
                }
            })
            .find(|pkt| pkt.id.0 == dragon_id)
            .expect("late viewer receives dragon phase");
        assert!(late_dragon.values.iter().any(|e| {
            e.index == crate::dragon::PHASE_INDEX
                && e.value == ferrite_protocol::packets::play::MetaValue::Int(5)
        }));
    }

    #[test]
    fn body_and_saddle_equipment_pairs_and_broadcasts_updates() {
        let mut store = EntityStore::default();
        let mut rng = crate::Rng::new(9);
        let horse = crate::mob::new_mob(
            crate::mob::MobKind::Horse,
            Vec3::new(8.0, 64.0, 8.0),
            &mut rng,
        );
        let horse_id = horse.data.id;
        let key = store.insert(horse);
        let chunks = HashSet::from([(0, 0)]);
        let a = (Uuid::from_u128(1), 0);
        let b = (Uuid::from_u128(2), 0);

        let _ = tick(&mut store, &[viewer(a, 8.0, 64.0, 10, &chunks)]);

        let armor = ferrite_item::ItemStack::from_name("minecraft:diamond_horse_armor").unwrap();
        let saddle = ferrite_item::ItemStack::from_name("minecraft:saddle").unwrap();
        assert!(crate::mob::set_equipment_stack(
            &mut store,
            key,
            crate::EquipmentSlot::Body,
            Some(armor.clone()),
        ));
        assert!(crate::mob::set_equipment_stack(
            &mut store,
            key,
            crate::EquipmentSlot::Saddle,
            Some(saddle.clone()),
        ));
        let mob_state = crate::mob::state(&store, key).unwrap();
        assert!(mob_state.saddled);
        assert_eq!(mob_state.armor, armor.item);

        let updated = tick(&mut store, &[viewer(a, 8.0, 64.0, 10, &chunks)]);
        let pkt = updated
            .iter()
            .find(|p| p.0 == a && p.1 == SetEquipment::<ferrite_item::ItemStack>::ID)
            .expect("SetEquipment broadcast for body and saddle");
        let decoded =
            SetEquipment::<ferrite_item::ItemStack>::decode(&mut pkt.2.as_slice()).unwrap();
        assert_eq!(decoded.entity_id.0, horse_id);
        assert_eq!(decoded.slots, vec![(6, armor.clone()), (7, saddle.clone())]);

        let late = tick(
            &mut store,
            &[
                viewer(a, 8.0, 64.0, 10, &chunks),
                viewer(b, 8.0, 64.0, 10, &chunks),
            ],
        );
        let late_pkt = late
            .iter()
            .find(|p| p.0 == b && p.1 == SetEquipment::<ferrite_item::ItemStack>::ID)
            .expect("late viewer receives body and saddle");
        let late_decoded =
            SetEquipment::<ferrite_item::ItemStack>::decode(&mut late_pkt.2.as_slice()).unwrap();
        assert_eq!(late_decoded.slots, vec![(6, armor), (7, saddle)]);
    }

    #[test]
    fn new_mob_metadata_wolf_body_and_pig_saddle_pair_on_start() {
        let mut store = EntityStore::default();
        let mut rng = crate::Rng::new(11);
        let chunks = HashSet::from([(0, 0)]);
        let viewer_key = (Uuid::from_u128(99), 0);

        // Wolf with wolf_armor in BODY slot.
        let wolf = crate::mob::new_mob(
            crate::mob::MobKind::Wolf,
            Vec3::new(4.0, 64.0, 4.0),
            &mut rng,
        );
        let wolf_id = wolf.data.id;
        let wolf_key = store.insert(wolf);
        let wolf_armor = ferrite_item::ItemStack::from_name("minecraft:wolf_armor").unwrap();
        assert!(crate::mob::set_equipment_stack(
            &mut store,
            wolf_key,
            crate::EquipmentSlot::Body,
            Some(wolf_armor.clone()),
        ));

        // Saddled Pig (SADDLE slot).
        let pig = crate::mob::new_mob(
            crate::mob::MobKind::Pig,
            Vec3::new(6.0, 64.0, 6.0),
            &mut rng,
        );
        let pig_id = pig.data.id;
        let pig_key = store.insert(pig);
        assert!(crate::pig::set_saddled(&mut store, pig_key, true));

        // Sheared SnowGolem (index 16 byte 0 != default 0x10).
        let mut golem = crate::mob::new_mob(
            crate::mob::MobKind::SnowGolem,
            Vec3::new(8.0, 64.0, 8.0),
            &mut rng,
        );
        golem.data.mob.as_mut().unwrap().sheared = true;
        let golem_id = golem.data.id;
        store.insert(golem);

        // Warm Frog (index 18 FrogVariant(2) != default 1).
        let mut frog = crate::mob::new_mob(
            crate::mob::MobKind::Frog,
            Vec3::new(10.0, 64.0, 10.0),
            &mut rng,
        );
        frog.data.mob.as_mut().unwrap().variant = Some(2);
        let frog_id = frog.data.id;
        store.insert(frog);

        // Baby Piglin (index 17 Boolean(true)).
        let mut piglin = crate::mob::new_mob(
            crate::mob::MobKind::Piglin,
            Vec3::new(12.0, 64.0, 12.0),
            &mut rng,
        );
        piglin.data.mob.as_mut().unwrap().age = -24000;
        let piglin_id = piglin.data.id;
        store.insert(piglin);

        let sent = tick(&mut store, &[viewer(viewer_key, 8.0, 64.0, 10, &chunks)]);

        let eq_for = |entity_id: i32| {
            sent.iter()
                .filter(|p| p.1 == SetEquipment::<ferrite_item::ItemStack>::ID)
                .filter_map(|p| {
                    SetEquipment::<ferrite_item::ItemStack>::decode(&mut p.2.as_slice()).ok()
                })
                .find(|pkt| pkt.entity_id.0 == entity_id)
                .map(|pkt| pkt.slots)
                .unwrap_or_default()
        };
        let meta_for = |entity_id: i32| {
            sent.iter()
                .filter(|p| p.1 == SetEntityData::ID)
                .filter_map(|p| SetEntityData::decode(&mut p.2.as_slice()).ok())
                .find(|pkt| pkt.id.0 == entity_id)
                .map(|pkt| pkt.values)
                .unwrap_or_default()
        };

        assert_eq!(eq_for(wolf_id), vec![(6, wolf_armor)]);
        assert_eq!(
            eq_for(pig_id),
            vec![(
                7,
                ferrite_item::ItemStack::from_name("minecraft:saddle").unwrap()
            )]
        );
        assert!(meta_for(golem_id).iter().any(|e| {
            e.index == crate::metadata::snow_golem::PUMPKIN && e.value == MetaValue::Byte(0)
        }));
        assert!(meta_for(frog_id).iter().any(|e| {
            e.index == crate::metadata::frog::VARIANT && e.value == MetaValue::FrogVariant(2)
        }));
        assert!(meta_for(piglin_id).iter().any(|e| {
            e.index == crate::metadata::piglin::BABY && e.value == MetaValue::Boolean(true)
        }));
    }

    #[test]
    fn viewer_word_mask_matches_scalar_distance_test() {
        let xs: Vec<f64> = (0..64).map(|i| (i as f64) * 1.7 - 20.0).collect();
        let zs: Vec<f64> = (0..64).map(|i| ((i * 37) % 23) as f64 - 5.0).collect();
        for (px, pz, r) in [(0.0, 0.0, 16.0), (3.5, -2.0, 48.0), (-10.0, 5.0, 0.0)] {
            let r2 = r * r;
            let mut expected = 0u64;
            for j in 0..64 {
                let dx = xs[j] - px;
                let dz = zs[j] - pz;
                if dx * dx + dz * dz <= r2 {
                    expected |= 1u64 << j;
                }
            }
            assert_eq!(viewer_word_mask(&xs, &zs, px, pz, r2), expected);
        }
    }

    #[test]
    fn changed_attributes_are_what_viewers_are_told() {
        let mut record = crate::mob::new_mob(
            crate::mob::MobKind::Pig,
            Vec3::new(0.0, 64.0, 0.0),
            &mut crate::Rng::new(1),
        );
        let value = |data: &crate::store::EntityData, name: &str| {
            let id = ferrite_data::registries::id("minecraft:attribute", name)?;
            default_attributes(data)
                .into_iter()
                .find(|attribute| attribute.attribute.0 == id)
                .map(|attribute| attribute.base)
        };
        assert_eq!(value(&record.data, "minecraft:max_health"), Some(10.0));
        let mob = record.data.mob.as_mut().expect("a mob");
        mob.tuned.max_health = Some(40.0);
        mob.tuned.scale = Some(4.0);
        assert_eq!(value(&record.data, "minecraft:max_health"), Some(40.0));
        assert_eq!(value(&record.data, "minecraft:scale"), Some(4.0));
    }
}
