//! Scheduled fluid simulation, based on `FlowingFluid.java#tick`, `#spread`,
//! `#getSpread` and `#getSlopeDistance`.
use crate::{
    Direction, FluidKind, FluidState, FluidWorld, block_for, can_hold_fluid_as, can_pass_at,
    fluid_state, get_new_liquid_with_rules, tick_delay,
};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::hash::{BuildHasherDefault, Hasher};

#[derive(Default)]
struct FluidFxHasher(u64);

impl Hasher for FluidFxHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut h = self.0;
        for &b in bytes {
            h = (h.rotate_left(5) ^ u64::from(b)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
        self.0 = h;
    }
    #[inline]
    fn write_isize(&mut self, i: isize) {
        self.0 = (self.0.rotate_left(5) ^ i as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    #[inline]
    fn write_i32(&mut self, i: i32) {
        self.0 = (self.0.rotate_left(5) ^ u64::from(i as u32)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

type FastCellMap<V> = HashMap<Cell, V, BuildHasherDefault<FluidFxHasher>>;

/// The fluid a tick was asked for. `LevelTicks` keeps one tick of each per block, and a tick does
/// nothing once another fluid is there, be it only a source that flows now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
enum Asked {
    /// Whatever is there: a tick that was read from a file, or for a chunk that was made just now.
    Any,
    Water,
    FlowingWater,
    Lava,
    FlowingLava,
}

impl Asked {
    const ALL: [Self; 5] = [
        Self::Any,
        Self::Water,
        Self::FlowingWater,
        Self::Lava,
        Self::FlowingLava,
    ];

    fn of(fluid: FluidState) -> Self {
        match (fluid.kind, fluid.source) {
            (FluidKind::Empty, _) => Self::Any,
            (FluidKind::Water, true) => Self::Water,
            (FluidKind::Water, false) => Self::FlowingWater,
            (FluidKind::Lava, true) => Self::Lava,
            (FluidKind::Lava, false) => Self::FlowingLava,
        }
    }
}

type Cell = (Position, Asked);

pub type Position = (i32, i32, i32);
const SIDES: [(i32, i32, i32); 4] = [(0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];
/// `NeighborUpdater.UPDATE_ORDER`: fluid ticks run in the order they were asked for, and the way a
/// flow dries up depends on it.
const NEIGHBORS: [(i32, i32, i32); 6] = [
    (-1, 0, 0),
    (1, 0, 0),
    (0, -1, 0),
    (0, 1, 0),
    (0, 0, -1),
    (0, 0, 1),
];
fn offset(p: Position, d: Position) -> Option<Position> {
    Some((
        p.0.checked_add(d.0)?,
        p.1.checked_add(d.1)?,
        p.2.checked_add(d.2)?,
    ))
}
fn direction(from: Position, to: Position) -> Direction {
    if to.0 < from.0 {
        Direction::West
    } else if to.0 > from.0 {
        Direction::East
    } else if to.1 < from.1 {
        Direction::Down
    } else if to.1 > from.1 {
        Direction::Up
    } else if to.2 < from.2 {
        Direction::North
    } else {
        Direction::South
    }
}
fn block(w: &impl FluidWorld, p: Position) -> u32 {
    w.block(p.0, p.1, p.2)
}
/// A tick-ordered queue; duplicate positions retain the first due tick.
/// [PATCH NOTE: FLUID-TIMING-WHEEL] 64-slot fixed timing wheel handles >99% of water (5t)
/// and lava (30t) ticks in O(1) without BinaryHeap sift-up/sift-down; ticks >=64 ahead overflow
/// cleanly into `queue`.
pub struct FluidTicks {
    now: u64,
    /// Every tick before this one has run.
    ran: u64,
    seq: u64,
    wheel: [Vec<(u64, u64, Cell)>; 64],
    wheel_mask: u64,
    queue: BinaryHeap<Reverse<(u64, u64, Cell)>>,
    pending: FastCellMap<(u64, u64)>,
    /// The entries of the tick being run, kept so that no tick allocates.
    scratch: Vec<(u64, u64, Cell)>,
    /// State of the generator behind `LavaFluid.getSpreadDelay`'s one-in-four roll.
    rolls: u64,
    /// Due ticks held back because their chunk was not block ticking, by chunk. Each entry
    /// keeps its `pending` slot (so it is not scheduled twice) but sits in no wheel or queue.
    parked: HashMap<(i32, i32), Vec<Cell>, BuildHasherDefault<FluidFxHasher>>,
    /// Ticking-set generation at the last parked-chunk scan.
    unpark_generation: u64,
}
impl Default for FluidTicks {
    fn default() -> Self {
        Self {
            now: 0,
            ran: 0,
            seq: 0,
            wheel: std::array::from_fn(|_| Vec::new()),
            wheel_mask: 0,
            queue: BinaryHeap::new(),
            pending: FastCellMap::default(),
            scratch: Vec::new(),
            rolls: 0,
            parked: HashMap::default(),
            unpark_generation: u64::MAX,
        }
    }
}
impl FluidTicks {
    /// `RandomSource.nextInt(4)`: a splitmix64 step, since only the odds matter here.
    fn roll_four(&mut self) -> u64 {
        self.rolls = self.rolls.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.rolls;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        (z ^ (z >> 31)) % 4
    }

    /// Whether a tick is already queued for `pos`.
    pub fn contains(&self, pos: Position) -> bool {
        Asked::ALL
            .iter()
            .any(|&asked| self.pending.contains_key(&(pos, asked)))
    }
    /// Schedules a tick of whatever fluid is at `pos` then.
    pub fn schedule(&mut self, pos: Position, delay: u64) {
        self.ask((pos, Asked::Any), delay);
    }
    fn ask(&mut self, cell: Cell, delay: u64) {
        let due = self.now.saturating_add(delay);
        let seq = self.seq;
        match self.pending.entry(cell) {
            std::collections::hash_map::Entry::Occupied(_) => return,
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert((due, seq));
            }
        }
        self.seq += 1;
        if delay < 64 {
            let slot = (due & 63) as usize;
            self.wheel[slot].push((due, seq, cell));
            self.wheel_mask |= 1u64 << slot;
        } else {
            self.queue.push(Reverse((due, seq, cell)));
        }
    }
    /// A tick that [`Self::delays`] told of, with the number it gave the fluid.
    pub fn restore(&mut self, pos: Position, fluid: u8, delay: u64) {
        let asked = Asked::ALL.get(usize::from(fluid)).copied();
        self.ask((pos, asked.unwrap_or(Asked::Any)), delay);
    }
    /// Every queued position with a number for the fluid it waits for and the ticks it has left,
    /// in the order they would run.
    pub fn delays(&self) -> Vec<(Position, u8, u64)> {
        let mut entries: Vec<_> = (self.pending.iter())
            .map(|(&cell, &(due, seq))| (due, seq, cell))
            .collect();
        entries.sort_unstable();
        (entries.into_iter())
            .map(|(due, _, (pos, asked))| (pos, asked as u8, due.saturating_sub(self.now)))
            .collect()
    }
    /// Transfer selected positions while preserving remaining delay and order.
    /// Existing destination entries retain their original due time.
    pub fn transfer_to(&mut self, destination: &mut Self, select: impl Fn(Position) -> bool) {
        let mut entries: Vec<_> = self
            .pending
            .iter()
            .filter(|((pos, _), _)| select(*pos))
            .map(|(&cell, &(due, seq))| (due, seq, cell))
            .collect();
        entries.sort_unstable();
        if !self.parked.is_empty() {
            for chunk in self.parked.values_mut() {
                chunk.retain(|&(pos, _)| !select(pos));
            }
            self.parked.retain(|_, chunk| !chunk.is_empty());
        }
        for (due, _, cell) in entries {
            self.pending.remove(&cell);
            destination.ask(cell, due.saturating_sub(self.now));
        }
    }
    /// Number of ticks parked because their chunk was not block ticking.
    pub fn parked_len(&self) -> usize {
        self.parked.values().map(Vec::len).sum()
    }
    /// Re-queues the parked ticks of every chunk for which `ticking` now holds. Cost is one
    /// call per parked chunk, not per tick. `generation` identifies the ticking set: while it is
    /// unchanged, a parked chunk cannot have become ticking, so the scan is skipped.
    pub fn unpark(&mut self, generation: u64, ticking: impl Fn(i32, i32) -> bool) {
        if self.parked.is_empty() || self.unpark_generation == generation {
            return;
        }
        self.unpark_generation = generation;
        let ready: Vec<(i32, i32)> = self
            .parked
            .keys()
            .copied()
            .filter(|&(cx, cz)| ticking(cx, cz))
            .collect();
        for chunk in ready {
            let mut cells = self.parked.remove(&chunk).unwrap_or_default();
            cells.sort_unstable();
            for cell in cells {
                if self.pending.remove(&cell).is_some() {
                    self.ask(cell, 1);
                }
            }
        }
    }
    /// Advance this region's clock by one game tick.
    pub fn advance(&mut self, world: &mut impl FluidWorld) {
        self.run_until(world, self.now.saturating_add(1));
    }
    /// Begins a game tick whose fluids [`Self::run_due`] runs later: what is scheduled from here
    /// on counts from this tick.
    pub fn begin_tick(&mut self) {
        self.now = self.now.saturating_add(1);
    }
    /// Whether nothing is due by now. `parked_handled` is as in [`Self::advance_if_idle`].
    pub fn idle(&mut self, parked_handled: bool) -> bool {
        let idle = (self.parked.is_empty() || parked_handled)
            && self.now.saturating_sub(self.ran) < 64
            && (self.ran..=self.now).all(|tick| self.wheel_mask & (1u64 << (tick & 63)) == 0)
            && !(self.queue.peek()).is_some_and(|&Reverse((due, _, _))| due <= self.now);
        if idle {
            self.ran = self.now;
        }
        idle
    }
    /// Runs what is due by now, after [`Self::begin_tick`].
    pub fn run_due(&mut self, world: &mut impl FluidWorld) {
        self.run_until(world, self.now);
    }
    /// Advances `now` by one tick without touching `world` if no ticks are due in
    /// `now..=now+1`. `parked_handled` is true when the caller has already re-queued any
    /// parked ticks that became tickable, so remaining parked entries add no work this tick.
    /// Returns `true` when skipped.
    pub fn advance_if_idle(&mut self, parked_handled: bool) -> bool {
        if !self.parked.is_empty() && !parked_handled {
            return false;
        }
        let t0 = self.now;
        let t1 = t0.saturating_add(1);
        let mask = (1u64 << (t0 & 63)) | (1u64 << (t1 & 63));
        if self.wheel_mask & mask != 0 {
            return false;
        }
        if self
            .queue
            .peek()
            .is_some_and(|&Reverse((due, _, _))| due <= t1)
        {
            return false;
        }
        self.now = t1;
        self.ran = t1;
        true
    }
    /// Processes due work in due-time then insertion order; later work remains queued.
    pub fn run_until(&mut self, world: &mut impl FluidWorld, tick: u64) {
        assert!(tick >= self.now, "cannot rewind fluid ticks");
        // Drain timing wheel slots & overflow heap in exact due-tick then insertion order.
        let mut cursor = self.ran.min(self.now);
        while cursor <= tick {
            // Fast-skip empty ticks when wheel is empty and heap head is further ahead.
            if self.wheel_mask == 0 {
                if let Some(&Reverse((next_due, _, _))) = self.queue.peek() {
                    if next_due > tick {
                        break;
                    }
                    cursor = cursor.max(next_due);
                } else {
                    break;
                }
            }
            // `LevelTicks.collectTicks` takes everything that is due off the schedule before the
            // first of it runs, so a cell still to come this tick can be scheduled again.
            let mut due_now = std::mem::take(&mut self.scratch);
            due_now.clear();
            let slot = (cursor & 63) as usize;
            if self.wheel_mask & (1u64 << slot) != 0 {
                self.wheel[slot].retain(|&entry| {
                    if entry.0 <= cursor {
                        due_now.push(entry);
                    }
                    entry.0 > cursor
                });
                if self.wheel[slot].is_empty() {
                    self.wheel_mask &= !(1u64 << slot);
                }
            }
            while let Some(&Reverse(entry)) = self.queue.peek().filter(|entry| entry.0.0 <= cursor)
            {
                self.queue.pop();
                due_now.push(entry);
            }
            due_now.sort_unstable_by_key(|&(due, seq, _)| (due, seq));
            due_now.retain(|&(due, seq, cell)| {
                let current = self.pending.get(&cell) == Some(&(due, seq));
                if current {
                    self.pending.remove(&cell);
                }
                current
            });
            for &(due, _, cell) in &due_now {
                self.now = due;
                self.tick(world, cell);
            }
            self.scratch = due_now;
            cursor = match cursor.checked_add(1) {
                Some(next) => next,
                None => break,
            };
        }
        self.now = tick;
        self.ran = tick;
    }
    /// Notify the scheduler after a block placement, removal or neighbor change.
    pub fn on_block_change(&mut self, world: &mut impl FluidWorld, pos: Position) {
        let kind = fluid_state(block(world, pos)).kind;
        self.changed(world, pos, kind);
    }
    /// `LiquidBlock.neighborChanged`: a fluid beside a change ticks after its delay, and lava that
    /// touches water hardens at once.
    pub fn wake(&mut self, world: &mut impl FluidWorld, pos: Position) {
        let fluid = fluid_state(block(world, pos));
        if fluid.kind == FluidKind::Empty || !world.owns(pos.0, pos.2) {
            return;
        }
        if fluid.kind == FluidKind::Lava && self.lava_reaction(world, pos, fluid) {
            return;
        }
        let delay = u64::from(tick_delay(fluid.kind, world.ultrawarm()));
        self.ask((pos, Asked::of(fluid)), delay);
    }
    fn changed(&mut self, world: &mut impl FluidWorld, pos: Position, kind: FluidKind) {
        // Waterlogged blocks also schedule fluid ticks (SimpleWaterloggedBlock.placeLiquid).
        // Their source water spreads while the containing block remains intact.
        let mut has_lava = kind == FluidKind::Lava;
        let ultrawarm = world.ultrawarm();
        let delay = u64::from(tick_delay(kind, ultrawarm));
        if delay > 0 && world.owns(pos.0, pos.2) {
            let here = fluid_state(block(world, pos));
            self.ask((pos, Asked::of(here)), delay);
        }
        let mut lava_neighbors = [(0, 0, 0); 6];
        let mut lava_count = 0usize;
        for d in NEIGHBORS {
            if let Some(n) = offset(pos, d) {
                let f = fluid_state(block(world, n));
                if f.kind != FluidKind::Empty {
                    if world.owns(n.0, n.2) {
                        let delay = u64::from(tick_delay(f.kind, ultrawarm));
                        self.ask((n, Asked::of(f)), delay);
                    }
                    if f.kind == FluidKind::Lava {
                        has_lava = true;
                        lava_neighbors[lava_count] = n;
                        lava_count += 1;
                    }
                }
            }
        }
        if has_lava {
            if kind == FluidKind::Lava {
                let f = fluid_state(block(world, pos));
                if f.kind == FluidKind::Lava {
                    self.lava_reaction(world, pos, f);
                }
            }
            for &n in &lava_neighbors[..lava_count] {
                let f = fluid_state(block(world, n));
                if f.kind == FluidKind::Lava {
                    self.lava_reaction(world, n, f);
                }
            }
        }
    }
    /// Whether `LavaFluid.getSpreadDelay` stretches the delay: both states hold lava, neither is
    /// falling, the new level is higher, and the one-in-four roll misses.
    fn lava_grew(
        &mut self,
        world: &impl FluidWorld,
        pos: Position,
        old: FluidState,
        new: FluidState,
    ) -> bool {
        let both_lava = old.kind == FluidKind::Lava && new.kind == FluidKind::Lava;
        if !both_lava || old.falling || new.falling {
            return false;
        }
        // `FluidState.getHeight`: a full block when the same fluid is above, else amount / 9.
        let above = offset(pos, (0, 1, 0)).map(|up| fluid_state(block(world, up)).kind);
        let height = |state: FluidState| {
            if above == Some(state.kind) {
                1.0
            } else {
                f32::from(state.amount) / 9.0
            }
        };
        height(new) > height(old) && self.roll_four() != 0
    }
    fn put(&mut self, world: &mut impl FluidWorld, pos: Position, state: FluidState) {
        let old = block(world, pos);
        // `SimpleWaterloggedBlock.placeLiquid` accepts source water only.
        let new = if state.kind == FluidKind::Water && fluid_state(old).kind == FluidKind::Empty {
            if let Some(wet) = crate::waterlogged_variant(old, true) {
                if !state.source {
                    return;
                }
                wet
            } else {
                block_for(state)
            }
        } else {
            block_for(state)
        };
        if old != new {
            world.set_block(pos.0, pos.1, pos.2, new);
            for cell in world.missed() {
                self.wake(world, cell);
            }
            self.changed(world, pos, state.kind);
        }
    }
    fn tick(&mut self, world: &mut impl FluidWorld, cell: Cell) {
        let (pos, asked) = cell;
        // Entries transferred by a region split are selected by section; an entry left behind
        // for a chunk this region no longer owns must not simulate it.
        if !world.owns(pos.0, pos.2) {
            return;
        }
        // Vanilla only ticks fluids in block-ticking chunks: the tick waits for a player.
        if !world.ticking(pos.0, pos.2) {
            let seq = self.seq;
            self.seq += 1;
            self.pending.insert(cell, (self.now, seq));
            self.parked
                .entry((pos.0.div_euclid(16), pos.2.div_euclid(16)))
                .or_default()
                .push(cell);
            return;
        }
        let state = block(world, pos);
        let mut current = fluid_state(state);
        if current.kind == FluidKind::Empty || (asked != Asked::Any && asked != Asked::of(current))
        {
            return;
        }
        // `LiquidBlock.java#shouldSpreadLiquid` reacts on the lava block.
        if current.kind == FluidKind::Lava && self.lava_reaction(world, pos, current) {
            return;
        }
        // An interior source surrounded by standalone source water cannot flow: water does
        // not move upward and every horizontal neighbour is already full. This is the common
        // state of a loaded ocean, where running the full neighbour/slope search per tick is
        // pure overhead.
        if current.source
            && current.kind == FluidKind::Water
            && world.is_stable_source_water(pos.0, pos.1, pos.2)
        {
            return;
        }
        if !current.source {
            let next = get_new_liquid_with_rules(
                world,
                pos.0,
                pos.1,
                pos.2,
                current.kind,
                world.water_conversion(),
                world.lava_conversion(),
            );
            if next != current {
                let grew = self.lava_grew(world, pos, current, next);
                self.put(world, pos, next);
                if grew {
                    // `LavaFluid.getSpreadDelay`: a rising lava level reacts four times slower
                    // three times out of four.
                    self.pending.remove(&(pos, Asked::of(next)));
                    let slow = u64::from(tick_delay(FluidKind::Lava, world.ultrawarm())) * 4;
                    self.ask((pos, Asked::of(next)), slow);
                }
                current = next;
            }
        }
        if current.kind == FluidKind::Empty {
            return;
        }
        let Some(down) = offset(pos, (0, -1, 0)) else {
            return;
        };
        // `LavaFluid.java#spreadTo` creates stone when flowing downward into
        // a standalone water block (waterlogged containers are not replaced).
        if current.kind == FluidKind::Lava
            && fluid_state(block(world, down)).kind == FluidKind::Water
            && can_pass_at(world, pos, down, Direction::Down)
        {
            let target = block(world, down);
            let standalone = u16::try_from(target)
                .ok()
                .and_then(ferrite_data::blocks::state)
                .is_some_and(|(name, _)| name == "minecraft:water" || name == "water");
            if standalone {
                static STONE: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
                let stone = *STONE.get_or_init(|| {
                    u32::from(ferrite_data::blocks::default_state("stone").unwrap())
                });
                if let Some(stone) = world.forms(down, stone) {
                    world.set_block(down.0, down.1, down.2, stone);
                    self.changed(world, down, FluidKind::Empty);
                }
            }
            return;
        }
        let mut spread_down = false;
        // `FlowingFluid.spread`: the liquid the cell below would become decides whether the
        // block there can take it (a waterlogged block only takes the source type).
        let below_next = get_new_liquid_with_rules(
            world,
            down.0,
            down.1,
            down.2,
            current.kind,
            world.water_conversion(),
            world.lava_conversion(),
        );
        if below_next.kind != FluidKind::Empty
            && self.can_enter(world, pos, down, current.kind, below_next.source)
        {
            if !world.flows(pos, down) {
                return;
            }
            self.put(world, down, below_next);
            spread_down = true;
        }
        if spread_down {
            let sources = SIDES
                .iter()
                .filter_map(|&d| offset(pos, d))
                .filter(|&n| {
                    let f = fluid_state(block(world, n));
                    f.kind == current.kind && f.source
                })
                .count();
            if sources < 3 {
                return;
            }
        } else if !current.source && hole(world, pos, current.kind) {
            return;
        }
        let drop = if current.kind == FluidKind::Lava && !world.ultrawarm() {
            2
        } else {
            1
        };
        if !current.falling && current.amount <= drop {
            return;
        }
        let limit = if current.kind == FluidKind::Water || world.ultrawarm() {
            4
        } else {
            2
        };
        let mut choices = [(0i32, 0i32, 0i32); 4];
        let mut spreads = [FluidState {
            kind: FluidKind::Empty,
            amount: 0,
            falling: false,
            source: false,
        }; 4];
        let mut choice_len = 0usize;
        let mut best = u32::MAX;
        let mut slopes = Slopes::new(pos, current.kind);
        for d in SIDES {
            let Some(n) = offset(pos, d) else { continue };
            let next = get_new_liquid_with_rules(
                world,
                n.0,
                n.1,
                n.2,
                current.kind,
                world.water_conversion(),
                world.lava_conversion(),
            );
            // `FlowingFluid.getSpread`: a neighbor that cannot take the liquid it would
            // become is not a candidate at all, so it cannot set the best slope either.
            if !self.can_explore(world, pos, n, current.kind, next.source) {
                continue;
            }
            let score = if slopes.hole(world, d) {
                0
            } else if best == 0 {
                // A depth-0 hole already won; any slope search returns >= 1 and cannot tie or beat 0.
                continue;
            } else {
                // Any slope distance > `best` cannot tie or beat `best`, so cap DFS at `limit.min(best)`.
                slopes.distance(world, d, limit.min(best))
            };
            if score < best {
                choice_len = 0;
                best = score;
            }
            if score == best
                && next.kind != FluidKind::Empty
                && self.can_enter(world, pos, n, current.kind, next.source)
            {
                choices[choice_len] = n;
                spreads[choice_len] = next;
                choice_len += 1;
            }
        }
        for i in 0..choice_len {
            if world.flows(pos, choices[i]) {
                self.put(world, choices[i], spreads[i]);
            }
        }
    }
    fn lava_reaction(
        &mut self,
        w: &mut impl FluidWorld,
        pos: Position,
        current: FluidState,
    ) -> bool {
        static LAVA_BLOCKS: std::sync::OnceLock<(u32, u32, u32, u32, u32)> =
            std::sync::OnceLock::new();
        let &(soul_soil, blue_ice, obsidian, cobblestone, basalt) = LAVA_BLOCKS.get_or_init(|| {
            (
                u32::from(ferrite_data::blocks::default_state("soul_soil").unwrap()),
                u32::from(ferrite_data::blocks::default_state("blue_ice").unwrap()),
                u32::from(ferrite_data::blocks::default_state("obsidian").unwrap()),
                u32::from(ferrite_data::blocks::default_state("cobblestone").unwrap()),
                u32::from(ferrite_data::blocks::default_state("basalt").unwrap()),
            )
        });
        let soul = offset(pos, (0, -1, 0)).is_some_and(|p| block(w, p) == soul_soil);
        for d in [(0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)] {
            let Some(n) = offset(pos, d) else { continue };
            let neighbor = block(w, n);
            let result = if fluid_state(neighbor).kind == FluidKind::Water {
                Some(if current.source {
                    obsidian
                } else {
                    cobblestone
                })
            } else if soul && neighbor == blue_ice {
                Some(basalt)
            } else {
                None
            };
            if let Some(result) = result {
                if let Some(result) = w.forms(pos, result) {
                    w.set_block(pos.0, pos.1, pos.2, result);
                    self.changed(w, pos, FluidKind::Empty);
                }
                return true;
            }
        }
        false
    }
    /// Whether the cell `to` takes the liquid `from` pushes into it; `source` is whether that
    /// liquid is the source type.
    fn can_enter(
        &self,
        w: &impl FluidWorld,
        from: Position,
        to: Position,
        kind: FluidKind,
        source: bool,
    ) -> bool {
        let target = block(w, to);
        fluid_state(target).kind == FluidKind::Empty
            && can_hold_fluid_as(target, kind, source)
            && can_pass_at(w, from, to, direction(from, to))
    }
    /// `FlowingFluid.canMaybePassThrough` plus `canHoldSpecificFluid`.
    fn can_explore(
        &self,
        w: &impl FluidWorld,
        from: Position,
        to: Position,
        kind: FluidKind,
        source: bool,
    ) -> bool {
        let target = block(w, to);
        let fluid = fluid_state(target);
        (fluid.kind == FluidKind::Empty || (fluid.kind == kind && !fluid.source))
            && can_hold_fluid_as(target, kind, source)
            && can_pass_at(w, from, to, direction(from, to))
    }
}

/// `FlowingFluid.isWaterHole`: whether a liquid at `pos` would run down.
fn hole(w: &impl FluidWorld, pos: Position, kind: FluidKind) -> bool {
    let Some(below) = offset(pos, (0, -1, 0)) else {
        return false;
    };
    let target = block(w, below);
    can_pass_at(w, pos, below, Direction::Down)
        && (fluid_state(target).kind == kind || can_hold_fluid_as(target, kind, false))
}

/// The farthest column a slope search looks at, counted from the cell that spreads.
const REACH: i32 = 5;
const WIDTH: i32 = 2 * REACH + 1;
const COLUMNS: usize = (WIDTH * WIDTH) as usize;

/// What a slope search found out about a column, kept as bits.
const ASKED_ENTER: u8 = 1 << 0;
const ENTER: u8 = 1 << 1;
const ASKED_HOLE: u8 = 1 << 2;
const HOLE: u8 = 1 << 3;
const ASKED_OPEN: u8 = 1 << 4;
const OPEN: u8 = 1 << 5;

/// `FlowingFluid.getSlopeDistance` from one cell, for all of its sides.
///
/// Vanilla walks every path of up to four steps and keeps what it read in a `SpreadContext`. Only
/// the length of the shortest path counts, so this looks at the cells step by step instead: each
/// is looked at once, however many paths lead there.
struct Slopes {
    from: Position,
    kind: FluidKind,
    known: [u8; COLUMNS],
}

impl Slopes {
    fn new(from: Position, kind: FluidKind) -> Self {
        Self {
            from,
            kind,
            known: [0; COLUMNS],
        }
    }

    fn index((x, _, z): Position) -> usize {
        ((z + REACH) * WIDTH + x + REACH) as usize
    }

    /// Whether the cell `at` steps away is a hole.
    fn hole(&mut self, w: &impl FluidWorld, at: Position) -> bool {
        let index = Self::index(at);
        if self.known[index] & ASKED_HOLE == 0 {
            let found = offset(self.from, at).is_some_and(|pos| hole(w, pos, self.kind));
            self.known[index] |= ASKED_HOLE | if found { HOLE } else { 0 };
        }
        self.known[index] & HOLE != 0
    }

    /// Whether nothing in the cell `at` steps away can keep a liquid from crossing its sides.
    fn open(&mut self, w: &impl FluidWorld, at: Position) -> bool {
        let index = Self::index(at);
        if self.known[index] & ASKED_OPEN == 0 {
            let found = offset(self.from, at)
                .and_then(|pos| w.static_collision_shape(pos.0, pos.1, pos.2))
                .is_some_and(<[_]>::is_empty);
            self.known[index] |= ASKED_OPEN | if found { OPEN } else { 0 };
        }
        self.known[index] & OPEN != 0
    }

    /// `canPassThrough` with the flowing type, from one cell into the next.
    fn enters(&mut self, w: &impl FluidWorld, from: Position, to: Position) -> bool {
        let index = Self::index(to);
        let Some(target) = offset(self.from, to) else {
            return false;
        };
        if self.known[index] & ASKED_ENTER == 0 {
            let state = block(w, target);
            let fluid = fluid_state(state);
            let takes = (fluid.kind == FluidKind::Empty
                || (fluid.kind == self.kind && !fluid.source))
                && can_hold_fluid_as(state, self.kind, false);
            self.known[index] |= ASKED_ENTER | if takes { ENTER } else { 0 };
        }
        self.known[index] & ENTER != 0
            && ((self.open(w, from) && self.open(w, to))
                || offset(self.from, from).is_some_and(|source| {
                    can_pass_at(w, source, target, direction(source, target))
                }))
    }

    /// The number of steps from the cell beside [`Self::from`] to the nearest hole, `u32::MAX`
    /// when there is none within `limit` steps.
    fn distance(&mut self, w: &impl FluidWorld, start: Position, limit: u32) -> u32 {
        let mut seen = [false; COLUMNS];
        let mut queue = [(0i32, 0i32, 0i32); COLUMNS];
        queue[0] = start;
        seen[Self::index(start)] = true;
        let (mut next, mut end) = (0, 1);
        for depth in 1..=limit {
            let ring = end;
            while next < ring {
                let cell = queue[next];
                next += 1;
                for side in SIDES {
                    let to = (cell.0 + side.0, 0, cell.2 + side.2);
                    // A path does not turn straight back, so the first step is not to `from`.
                    if (depth == 1 && to == (0, 0, 0))
                        || seen[Self::index(to)]
                        || !self.enters(w, cell, to)
                    {
                        continue;
                    }
                    if self.hole(w, to) {
                        return depth;
                    }
                    seen[Self::index(to)] = true;
                    queue[end] = to;
                    end += 1;
                }
            }
        }
        u32::MAX
    }
}

#[cfg(test)]
mod lava_delay_tests {
    use super::*;

    #[test]
    fn the_one_in_four_roll_covers_all_four_outcomes() {
        let mut ticks = FluidTicks::default();
        let mut seen = [0u32; 4];
        for _ in 0..4000 {
            seen[ticks.roll_four() as usize] += 1;
        }
        assert!(seen.iter().all(|&n| n > 800), "{seen:?}");
    }
}

#[cfg(test)]
mod slope_tests {
    use super::*;
    use ferrite_data::blocks;

    struct World {
        cells: [u32; 3 * 13 * 13],
        known_shapes: bool,
    }

    impl FluidWorld for World {
        fn block(&self, x: i32, y: i32, z: i32) -> u32 {
            self.cells[((y + 1) * 169 + (z + 6) * 13 + x + 6) as usize]
        }
        fn set_block(&mut self, _: i32, _: i32, _: i32, _: u32) {}
        fn ultrawarm(&self) -> bool {
            false
        }
        fn static_collision_shape(&self, x: i32, y: i32, z: i32) -> Option<&'static [[f64; 6]]> {
            let state = self.block(x, y, z) as u16;
            (self.known_shapes).then(|| ferrite_data::block_props::collision_shape(state))
        }
    }

    /// `FlowingFluid.getSlopeDistance` as it is written: every path, one after the other.
    fn every_path(
        w: &World,
        pos: Position,
        prev: Position,
        kind: FluidKind,
        depth: u32,
        limit: u32,
    ) -> u32 {
        let mut best = u32::MAX;
        for d in SIDES {
            let n = offset(pos, d).unwrap();
            if n == prev || !FluidTicks::default().can_explore(w, pos, n, kind, false) {
                continue;
            }
            if hole(w, n, kind) {
                return depth;
            }
            if depth < limit {
                best = best.min(every_path(w, n, pos, kind, depth + 1, limit));
            }
        }
        best
    }

    #[test]
    fn the_shortest_path_is_the_one_that_walking_every_path_finds() {
        let slab = |kind| blocks::state_id("oak_slab", &[("type", kind), ("waterlogged", "false")]);
        let states = [
            blocks::default_state("air"),
            blocks::default_state("stone"),
            blocks::default_state("water"),
            blocks::state_id("water", &[("level", "3")]),
            blocks::state_id("lava", &[("level", "2")]),
            blocks::default_state("oak_stairs"),
            slab("top"),
            slab("bottom"),
        ]
        .map(|state| u32::from(state.unwrap()));
        let mut random = 1u64;
        let mut roll = |bound: u64| {
            random = random.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(1);
            (random >> 33) % bound
        };
        let mut found = [0u32; 6];
        for round in 0..400 {
            let (holes, walls) = (roll(12), roll(60));
            let mut pick = |chance: u64, usual: u32| {
                if roll(100) < chance {
                    states[roll(states.len() as u64) as usize]
                } else {
                    usual
                }
            };
            let world = World {
                cells: std::array::from_fn(|index| match index / 169 {
                    0 => pick(holes, states[1]),
                    _ => pick(walls, states[0]),
                }),
                known_shapes: round % 2 == 0,
            };
            for kind in [FluidKind::Water, FluidKind::Lava] {
                let mut slopes = Slopes::new((0, 0, 0), kind);
                for side in SIDES {
                    if slopes.hole(&world, side) {
                        continue;
                    }
                    for limit in [4, 2, 1] {
                        let expected = every_path(&world, side, (0, 0, 0), kind, 1, limit);
                        assert_eq!(slopes.distance(&world, side, limit), expected);
                        found[expected.min(5) as usize] += 1;
                    }
                }
            }
        }
        assert!(found[1..].iter().all(|&count| count > 20), "{found:?}");
    }
}
