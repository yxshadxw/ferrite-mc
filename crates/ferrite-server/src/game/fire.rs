//! Vanilla fire simulation, region-local: `FireBlock`, `BaseFireBlock` and `SoulFireBlock`.
//!
//! Fire is driven by scheduled block ticks (vanilla `FireBlock.onPlace`/`tick` schedule
//! `getFireTickDelay` = 30 + `random.nextInt(10)`), not by random ticks. A tick ages the fire,
//! lets rain put it out, burns the blocks beside it away, spreads to the air around anything that
//! burns (the odds come from vanilla's own tables) and removes fire without support.
//!
//! Only blocks in chunks this region holds are read or written; a fire next to a region border
//! never ignites the neighbour's blocks.

use super::{
    Dimension,
    anvil::AnvilChunkSource,
    fluid::RegionFluidWorld,
    neighbors::{sturdy, tagged},
};
use ferrite_data::{block_props, blocks, tags};
use ferrite_entity::Rng;
use ferrite_fluid::FluidWorld;
use ferrite_math::{Direction, Vec3};
use std::collections::HashSet;

/// Vanilla `FireBlock.MAX_AGE`.
pub const MAX_AGE: u8 = 15;

/// The RNG operations `FireBlock` uses, implemented by both the server's entity RNG and the
/// random-tick `RandomSource`.
pub trait FireRng {
    fn next_int(&mut self, bound: i32) -> i32;
    fn next_f32(&mut self) -> f32;
}

impl FireRng for Rng {
    fn next_int(&mut self, bound: i32) -> i32 {
        Rng::next_int(self, bound)
    }
    fn next_f32(&mut self) -> f32 {
        Rng::next_f32(self)
    }
}

/// The biomes whose `gameplay/increased_fire_burnout` is set.
const DAMP_BIOMES: [&str; 8] = [
    "bamboo_jungle",
    "frozen_peaks",
    "jagged_peaks",
    "jungle",
    "mangrove_swamp",
    "mushroom_fields",
    "snowy_slopes",
    "swamp",
];

/// Vanilla `FireBlock.getFireTickDelay`.
pub fn tick_delay(rng: &mut impl FireRng) -> u32 {
    30 + rng.next_int(10) as u32
}

/// Block access for fire. Unloaded chunks are `None`, never loaded by a fire tick.
pub trait FireWorld {
    fn block(&self, x: i32, y: i32, z: i32) -> Option<u16>;
    fn set_block(&mut self, x: i32, y: i32, z: i32, state: u16);
    /// Whether this region owns the chunk containing `(x, z)`.
    fn owns(&self, x: i32, z: i32) -> bool;
    /// Whether the chunk containing `(x, z)` is block ticking; a fire tick due in a frozen chunk
    /// stays queued until it is.
    fn ticking(&self, _x: i32, _z: i32) -> bool {
        true
    }
    /// Whether rain falls at the block when it rains (`Level.isRainingAt`).
    fn open_to_rain(&self, _at: [i32; 3]) -> bool {
        true
    }
    /// The `gameplay/increased_fire_burnout` attribute of the biome.
    fn increased_burnout(&self, _at: [i32; 3]) -> bool {
        false
    }
    /// Whether the block at `from` may light a fire at `at`: the state the fire gets.
    fn kindles(&mut self, _at: [i32; 3], _from: [i32; 3], state: u16) -> Option<u16> {
        Some(state)
    }
    /// Whether the fire at `from` may burn the block at `at` away.
    fn burns(&mut self, _at: [i32; 3], _from: [i32; 3]) -> bool {
        true
    }
    /// Whether the fire at `at` may go out.
    fn dies(&mut self, _at: [i32; 3]) -> bool {
        true
    }
}

impl<H: std::hash::BuildHasher> FireWorld for RegionFluidWorld<'_, H> {
    fn ticking(&self, x: i32, z: i32) -> bool {
        RegionFluidWorld::ticking(self, x, z)
    }
    fn block(&self, x: i32, y: i32, z: i32) -> Option<u16> {
        if !self.owns(x, z) {
            return None;
        }
        u16::try_from(FluidWorld::block(self, x, y, z)).ok()
    }
    fn set_block(&mut self, x: i32, y: i32, z: i32, state: u16) {
        if self.owns(x, z) {
            FluidWorld::set_block(self, x, y, z, u32::from(state));
        }
    }
    fn owns(&self, x: i32, z: i32) -> bool {
        RegionFluidWorld::owns(self, x, z)
    }
    fn open_to_rain(&self, [x, y, z]: [i32; 3]) -> bool {
        let source = self.source;
        source
            .sky_and_block(x, y, z)
            .is_some_and(|(sky, _)| sky == 15)
            && source
                .heightmap_y(x, z, ferrite_world::HeightmapKind::MotionBlocking)
                .is_some_and(|top| top < y)
            && source
                .biome_name(x, y, z)
                .is_some_and(|biome| super::random_tick::biome_rains_at(&biome, y))
    }
    fn increased_burnout(&self, [x, y, z]: [i32; 3]) -> bool {
        self.source.biome_name(x, y, z).is_some_and(|biome| {
            let biome = biome.strip_prefix("minecraft:").unwrap_or(&biome);
            DAMP_BIOMES.contains(&biome)
        })
    }
    fn kindles(&mut self, at: [i32; 3], from: [i32; 3], state: u16) -> Option<u16> {
        let lava = FluidWorld::block(self, from[0], from[1], from[2]);
        let lava = ferrite_fluid::fluid_state(lava).kind == ferrite_fluid::FluidKind::Lava;
        self.decide(Some(state), |plugins| {
            let cause = if lava { "LAVA" } else { "SPREAD" };
            if !plugins.lights(at, cause, Some(from), serde_json::Value::Null) {
                return None;
            }
            if lava {
                return Some(state);
            }
            let state = plugins.turns("block_spread", at, from, u32::from(state))?;
            u16::try_from(state).ok()
        })
    }
    fn burns(&mut self, at: [i32; 3], from: [i32; 3]) -> bool {
        self.decide(true, |plugins| plugins.burns(at, from))
    }
    fn dies(&mut self, at: [i32; 3]) -> bool {
        self.decide(true, |plugins| {
            plugins
                .turns("block_fade", at, at, u32::from(air()))
                .is_some()
        })
    }
}

impl FireWorld for AnvilChunkSource {
    fn block(&self, x: i32, y: i32, z: i32) -> Option<u16> {
        AnvilChunkSource::block(self, x, y, z).and_then(|state| u16::try_from(state).ok())
    }
    fn set_block(&mut self, x: i32, y: i32, z: i32, state: u16) {
        let _ = AnvilChunkSource::set_block(self, x, y, z, u32::from(state));
    }
    fn owns(&self, _: i32, _: i32) -> bool {
        true
    }
}

fn name(state: u16) -> Option<&'static str> {
    ferrite_data::blocks::state(state).map(|(name, _)| name)
}

fn short(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

fn property(state: u16, key: &str) -> Option<&'static str> {
    ferrite_data::blocks::state(state)?
        .1
        .iter()
        .find(|(name, _)| *name == key)
        .map(|(_, value)| *value)
}

fn air() -> u16 {
    blocks::default_state("air").expect("vanilla air")
}

/// Per-state memo of a pure block-state query: random ticks and fire spread ask the same few
/// states over and over, and each uncached answer is several string-keyed tag lookups. `0` means
/// not computed yet, so every stored value is non-zero; two threads that race compute the same
/// value, which makes relaxed ordering enough.
struct StateMemo(std::sync::OnceLock<Box<[std::sync::atomic::AtomicU32]>>);

impl StateMemo {
    const fn new() -> Self {
        Self(std::sync::OnceLock::new())
    }

    fn get(&self, state: u16, compute: impl FnOnce(u16) -> u32) -> u32 {
        use std::sync::atomic::{AtomicU32, Ordering};
        let table = self.0.get_or_init(|| {
            (0..block_props::STATE_COUNT)
                .map(|_| AtomicU32::new(0))
                .collect()
        });
        let Some(slot) = table.get(usize::from(state)) else {
            return compute(state);
        };
        let cached = slot.load(Ordering::Relaxed);
        if cached != 0 {
            return cached;
        }
        let value = compute(state);
        slot.store(value, Ordering::Relaxed);
        value
    }
}

pub fn is_fire(state: u16) -> bool {
    static MEMO: StateMemo = StateMemo::new();
    MEMO.get(state, |state| 1 + u32::from(is_fire_uncached(state))) == 2
}

fn is_fire_uncached(state: u16) -> bool {
    name(state).is_some_and(|name| tags::contains("block", "fire", name))
}

pub fn is_soul_fire(state: u16) -> bool {
    name(state) == Some("minecraft:soul_fire")
}

/// How readily fire spreads beside the state and how readily it burns away, for what burns
/// (`FireBlock.getIgniteOdds`, `getBurnOdds`); wet blocks do not.
pub fn flammable(state: u16) -> Option<(i32, i32)> {
    let props = block_props::get(state);
    (props.ignite_odds > 0).then_some((props.ignite_odds.into(), props.burn_odds.into()))
}

fn solid_below(world: &impl FireWorld, pos: [i32; 3]) -> bool {
    world
        .block(pos[0], pos[1] - 1, pos[2])
        .is_some_and(|below| sturdy(below, Direction::Up))
}

fn soul_base(world: &impl FireWorld, pos: [i32; 3]) -> bool {
    world
        .block(pos[0], pos[1] - 1, pos[2])
        .and_then(name)
        .is_some_and(|name| matches!(short(name), "soul_sand" | "soul_soil"))
}

const NEIGHBOURS: [[i32; 3]; 6] = [
    [1, 0, 0],
    [-1, 0, 0],
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
];

fn beside(pos: [i32; 3], by: [i32; 3]) -> [i32; 3] {
    [pos[0] + by[0], pos[1] + by[1], pos[2] + by[2]]
}

/// `FireBlock.isValidFireLocation`: something beside `pos` burns.
fn fuel_beside(world: &impl FireWorld, pos: [i32; 3]) -> bool {
    NEIGHBOURS.iter().any(|&by| {
        let [x, y, z] = beside(pos, by);
        world
            .block(x, y, z)
            .is_some_and(|state| flammable(state).is_some())
    })
}

/// Vanilla `FireBlock.canSurvive`: fire needs a sturdy floor or something that burns beside it.
/// Soul fire only survives on soul soil or soul sand (`SoulFireBlock.canSurvive`).
pub fn can_survive(world: &impl FireWorld, pos: [i32; 3], state: u16) -> bool {
    if is_soul_fire(state) {
        return soul_base(world, pos);
    }
    // A region border counts as support: never break another region's fire.
    world.block(pos[0], pos[1] - 1, pos[2]).is_none()
        || solid_below(world, pos)
        || fuel_beside(world, pos)
}

/// Vanilla `BaseFireBlock.canBePlacedAt`: an empty block where the fire would survive: over a
/// sturdy or soul block, or beside something that burns.
pub fn can_be_placed_at(world: &impl FireWorld, pos: [i32; 3]) -> bool {
    let Some(state) = world.block(pos[0], pos[1], pos[2]) else {
        return false;
    };
    block_props::get(state).is_air
        && (soul_base(world, pos) || solid_below(world, pos) || fuel_beside(world, pos))
}

/// Vanilla `BaseFireBlock.getState` / `SoulFireBlock`: soul fire on soul sand or soul soil.
pub fn placement_state(world: &impl FireWorld, pos: [i32; 3]) -> Option<u16> {
    if !can_be_placed_at(world, pos) {
        return None;
    }
    fire_state(world, pos, 0)
}

/// `FireBlock.getStateForPlacement` with `age`: fire that neither stands on a sturdy block nor on
/// one that burns clings to what burns beside it. `block` reads the block at an offset.
pub fn shaped(age: u8, block: impl Fn([i32; 3]) -> Option<u16>) -> Option<u16> {
    let burns = |by| block(by).is_some_and(|state| flammable(state).is_some());
    let floor = block([0, -1, 0]).is_none_or(|below| sturdy(below, Direction::Up));
    let clings = !floor && !burns([0, -1, 0]);
    let side = |by| if clings && burns(by) { "true" } else { "false" };
    super::blocks::with_props(
        blocks::default_state("fire")?,
        &[
            ("age", &age.min(MAX_AGE).to_string()),
            ("north", side([0, 0, -1])),
            ("east", side([1, 0, 0])),
            ("south", side([0, 0, 1])),
            ("west", side([-1, 0, 0])),
            ("up", side([0, 1, 0])),
        ],
    )
}

/// The age of a fire state.
pub fn age(state: u16) -> u8 {
    property(state, "age")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0)
}

/// The state fire has at `pos` (`BaseFireBlock.getState`): soul fire over soul sand and soil.
fn fire_state(world: &impl FireWorld, pos: [i32; 3], age: u8) -> Option<u16> {
    if soul_base(world, pos) {
        return blocks::default_state("soul_fire");
    }
    shaped(age, |by| {
        let [x, y, z] = beside(pos, by);
        world.block(x, y, z)
    })
}

/// What a fire tick depends on besides the blocks.
#[derive(Clone, Copy)]
pub struct FireEnv {
    pub dimension: Dimension,
    pub raining: bool,
    /// The id of the difficulty.
    pub difficulty: i32,
}

/// `ServerLevel.canSpreadFireAround`: fire and lava only do something near a player.
#[derive(Debug)]
pub struct Reach {
    /// The `fire_spread_radius_around_player` rule; -1 is everywhere.
    pub radius: i32,
    /// Where the players are who are not spectators.
    pub players: Vec<Vec3>,
}

impl Default for Reach {
    fn default() -> Self {
        Self {
            radius: -1,
            players: Vec::new(),
        }
    }
}

impl Reach {
    pub fn covers(&self, pos: [i32; 3]) -> bool {
        let at = Vec3::new(pos[0].into(), pos[1].into(), pos[2].into());
        let near = |&player: &Vec3| (player - at).length() < f64::from(self.radius);
        self.radius == -1 || self.players.iter().any(near)
    }
}

/// What a fire tick did for the region to follow up.
#[derive(Debug, Default)]
pub struct FireOutcome {
    /// Blocks whose neighbours must hear of the change.
    pub changed: Vec<[i32; 3]>,
    /// Where TNT burned.
    pub primed: Vec<[i32; 3]>,
}

fn put(world: &mut impl FireWorld, out: &mut FireOutcome, pos: [i32; 3], state: u16) {
    world.set_block(pos[0], pos[1], pos[2], state);
    out.changed.push(pos);
}

/// Whether rain reaches the fire or a block beside it (`FireBlock.isNearRain`).
fn near_rain(world: &impl FireWorld, env: &FireEnv, pos: [i32; 3]) -> bool {
    const AROUND: [[i32; 3]; 5] = [[0; 3], [-1, 0, 0], [1, 0, 0], [0, 0, -1], [0, 0, 1]];
    env.raining && AROUND.iter().any(|&by| world.open_to_rain(beside(pos, by)))
}

/// `FireBlock.checkBurnOut`: the fire at `from` may burn the block at `at` away.
fn burn_out(
    world: &mut impl FireWorld,
    env: &FireEnv,
    (at, from): ([i32; 3], [i32; 3]),
    (chance, age): (i32, u8),
    rng: &mut impl FireRng,
    out: &mut FireOutcome,
) {
    let Some(old) = world.block(at[0], at[1], at[2]) else {
        return;
    };
    let odds = i32::from(block_props::get(old).burn_odds);
    if rng.next_int(chance) >= odds || !world.burns(at, from) {
        return;
    }
    let mut left = air();
    if rng.next_int(i32::from(age) + 10) < 5 && !(env.raining && world.open_to_rain(at)) {
        let age = age + (rng.next_int(5) / 4) as u8;
        // `BaseFireBlock.onPlace`: fire that has nothing to stand on is gone at once.
        if let Some(fire) = fire_state(world, at, age).filter(|&fire| can_survive(world, at, fire))
        {
            left = fire;
        }
    }
    put(world, out, at, left);
    if name(old) == Some("minecraft:tnt") {
        out.primed.push(at);
    }
}

/// One `FireBlock.tick` without the reschedule. Soul fire has none.
fn tick_one(
    world: &mut impl FireWorld,
    env: &FireEnv,
    pos: [i32; 3],
    state: u16,
    rng: &mut impl FireRng,
    out: &mut FireOutcome,
) {
    if is_soul_fire(state) {
        return;
    }
    if !can_survive(world, pos, state) {
        if world.dies(pos) {
            put(world, out, pos, air());
        }
        return;
    }
    let below = world.block(pos[0], pos[1] - 1, pos[2]);
    let infiniburn = below
        .and_then(name)
        .is_some_and(|below| tags::contains("block", env.dimension.infiniburn_tag(), below));
    let age = age(state);
    if !infiniburn
        && near_rain(world, env, pos)
        && rng.next_f32() < 0.2 + f32::from(age) * 0.03
        && world.dies(pos)
    {
        return put(world, out, pos, air());
    }
    let next_age = (age + (rng.next_int(3) / 2) as u8).min(MAX_AGE);
    if next_age != age
        && let Some(state) = super::blocks::with_props(state, &[("age", &next_age.to_string())])
    {
        // Without an update of the neighbours.
        world.set_block(pos[0], pos[1], pos[2], state);
    }
    if !infiniburn {
        if !fuel_beside(world, pos) {
            if (age > 3 || (below.is_some() && !solid_below(world, pos))) && world.dies(pos) {
                put(world, out, pos, air());
            }
            return;
        }
        if age == MAX_AGE
            && rng.next_int(4) == 0
            && below.is_some_and(|below| flammable(below).is_none())
            && world.dies(pos)
        {
            return put(world, out, pos, air());
        }
    }
    let damp = world.increased_burnout(pos);
    for (by, chance) in [
        ([1, 0, 0], 300),
        ([-1, 0, 0], 300),
        ([0, -1, 0], 250),
        ([0, 1, 0], 250),
        ([0, 0, -1], 300),
        ([0, 0, 1], 300),
    ] {
        let chance = if damp { chance - 50 } else { chance };
        burn_out(world, env, (beside(pos, by), pos), (chance, age), rng, out);
    }
    for x in -1..=1 {
        for z in -1..=1 {
            for y in -1..=4 {
                if [x, y, z] == [0; 3] {
                    continue;
                }
                let at = beside(pos, [x, y, z]);
                let ignite = ignite_odds(world, at);
                if ignite == 0 {
                    continue;
                }
                let mut odds = (ignite + 40 + env.difficulty * 7) / (i32::from(age) + 30);
                if damp {
                    odds /= 2;
                }
                let rate = if y > 1 { y * 100 } else { 100 };
                if odds <= 0 || rng.next_int(rate) > odds || near_rain(world, env, at) {
                    continue;
                }
                let age = age + (rng.next_int(5) / 4) as u8;
                if let Some(state) =
                    fire_state(world, at, age).and_then(|state| world.kindles(at, pos, state))
                {
                    put(world, out, at, state);
                }
            }
        }
    }
}

/// `FireBlock.getIgniteOdds` of a place: how readily the most flammable block beside it catches.
fn ignite_odds(world: &impl FireWorld, at: [i32; 3]) -> i32 {
    if !(world.block(at[0], at[1], at[2])).is_some_and(|state| block_props::get(state).is_air) {
        return 0;
    }
    let odds = NEIGHBOURS.iter().filter_map(|&by| {
        let [x, y, z] = beside(at, by);
        flammable(world.block(x, y, z)?)
    });
    odds.map(|(ignite, _)| ignite).max().unwrap_or(0)
}

/// Scheduled fire ticks for one region (vanilla `Level.scheduleTick` for `FireBlock`).
#[derive(Debug, Default)]
pub struct FireTicks {
    clock: u32,
    due: Vec<([i32; 3], u32)>,
    scheduled: HashSet<[i32; 3]>,
    pub reach: Reach,
}

impl FireTicks {
    /// Every pending position with the ticks it has left.
    pub fn delays(&self) -> impl Iterator<Item = ([i32; 3], u32)> + '_ {
        (self.due.iter()).map(|&(pos, due)| (pos, due.saturating_sub(self.clock)))
    }

    pub fn schedule(&mut self, pos: [i32; 3], delay: u32) {
        if self.scheduled.insert(pos) {
            self.due.push((pos, self.clock.wrapping_add(delay.max(1))));
        }
    }

    pub fn split(&mut self, keep: impl Fn(i32, i32) -> bool) -> Self {
        let mut out = Self {
            clock: self.clock,
            due: Vec::new(),
            scheduled: HashSet::new(),
            reach: Reach::default(),
        };
        let mut moved = Vec::new();
        self.due.retain(|&(pos, due)| {
            if keep(pos[0], pos[2]) {
                moved.push((pos, due));
                false
            } else {
                true
            }
        });
        for (pos, due) in moved {
            self.scheduled.remove(&pos);
            out.scheduled.insert(pos);
            out.due.push((pos, due));
        }
        out
    }

    /// Merges another region's fire ticks. Due times are absolute in the source region's
    /// clock, so each one is re-based on this region's clock by its remaining delay.
    pub fn merge(&mut self, other: Self) {
        let base = self.clock;
        for (pos, due) in other.due {
            let remaining = due.saturating_sub(other.clock);
            if self.scheduled.insert(pos) {
                self.due.push((pos, base.saturating_add(remaining)));
            }
        }
    }

    /// Whether no fire ticks are currently scheduled.
    pub fn is_empty(&self) -> bool {
        self.due.is_empty()
    }

    /// Advances the internal fire clock by one tick when no fire ticks are scheduled.
    pub fn advance_clock(&mut self) {
        self.clock = self.clock.wrapping_add(1);
    }

    /// Runs every due fire tick.
    pub fn tick(
        &mut self,
        world: &mut impl FireWorld,
        env: &FireEnv,
        rng: &mut impl FireRng,
        out: &mut FireOutcome,
    ) {
        self.clock = self.clock.wrapping_add(1);
        let mut index = 0;
        while index < self.due.len() {
            if self.due[index].1 > self.clock {
                index += 1;
                continue;
            }
            // Vanilla only runs scheduled ticks in block-ticking chunks; the tick stays due.
            if !world.ticking(self.due[index].0[0], self.due[index].0[2]) {
                index += 1;
                continue;
            }
            let (pos, _) = self.due.swap_remove(index);
            self.scheduled.remove(&pos);
            if !world.owns(pos[0], pos[2]) {
                continue;
            }
            let Some(state) = world.block(pos[0], pos[1], pos[2]) else {
                continue;
            };
            if !is_fire(state) {
                continue;
            }
            let from = out.changed.len();
            if self.reach.covers(pos) {
                tick_one(world, env, pos, state, rng, out);
            }
            for &at in &out.changed[from..] {
                if at != pos && world.block(at[0], at[1], at[2]).is_some_and(is_fire) {
                    self.schedule(at, tick_delay(rng));
                }
            }
            if world.block(pos[0], pos[1], pos[2]).is_some_and(is_fire) {
                self.schedule(pos, tick_delay(rng));
            }
        }
    }
}

fn lava_burns(world: &impl FireWorld, [x, y, z]: [i32; 3]) -> bool {
    (world.block(x, y, z)).is_some_and(|state| block_props::get(state).ignited_by_lava)
}

/// Lava at `lava` lights the air at `at`; vanilla looks for the kind of fire at `ground`.
fn lava_lights(
    world: &mut impl FireWorld,
    lava: [i32; 3],
    at: [i32; 3],
    ground: [i32; 3],
) -> Option<[i32; 3]> {
    let state = fire_state(world, ground, 0).filter(|&state| can_survive(world, at, state))?;
    let state = world.kindles(at, lava, state)?;
    world.set_block(at[0], at[1], at[2], state);
    Some(at)
}

/// Vanilla `LavaFluid.randomTick`: lava sets the air above and around it on fire where something
/// beside that burns. Returns where fires started.
pub fn lava_ignites(
    world: &mut impl FireWorld,
    pos: [i32; 3],
    rng: &mut impl FireRng,
) -> Vec<[i32; 3]> {
    let mut lit = Vec::new();
    let passes = rng.next_int(3);
    let mut at = pos;
    for _ in 0..passes {
        at = beside(at, [rng.next_int(3) - 1, 1, rng.next_int(3) - 1]);
        let Some(state) = world.block(at[0], at[1], at[2]) else {
            break;
        };
        if block_props::get(state).is_air {
            if (NEIGHBOURS.iter()).any(|&by| lava_burns(world, beside(at, by))) {
                lit.extend(lava_lights(world, pos, at, at));
                break;
            }
        } else if name(state).is_some_and(|name| tagged("blocks_lava_fire_spread", short(name))) {
            break;
        }
    }
    if passes == 0 {
        for _ in 0..3 {
            let at = beside(pos, [rng.next_int(3) - 1, 0, rng.next_int(3) - 1]);
            if world.block(at[0], at[1], at[2]).is_none() {
                break;
            }
            let above = beside(at, [0, 1, 0]);
            if (world.block(above[0], above[1], above[2]))
                .is_some_and(|state| block_props::get(state).is_air)
                && lava_burns(world, at)
            {
                lit.extend(lava_lights(world, pos, above, at));
            }
        }
    }
    lit
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct Grid {
        blocks: HashMap<[i32; 3], u16>,
        frozen: bool,
    }

    impl Grid {
        fn new() -> Self {
            Self {
                blocks: HashMap::new(),
                frozen: false,
            }
        }
        fn set(&mut self, pos: [i32; 3], state: u16) {
            self.blocks.insert(pos, state);
        }
        fn get(&self, pos: [i32; 3]) -> u16 {
            *self.blocks.get(&pos).unwrap_or(&0)
        }
    }

    impl FireWorld for Grid {
        fn block(&self, x: i32, y: i32, z: i32) -> Option<u16> {
            Some(self.get([x, y, z]))
        }
        fn set_block(&mut self, x: i32, y: i32, z: i32, state: u16) {
            self.blocks.insert([x, y, z], state);
        }
        fn owns(&self, _: i32, _: i32) -> bool {
            true
        }
        fn ticking(&self, _: i32, _: i32) -> bool {
            !self.frozen
        }
    }

    fn env(raining: bool) -> FireEnv {
        FireEnv {
            dimension: Dimension::Overworld,
            raining,
            difficulty: 2,
        }
    }

    fn state(name: &str) -> u16 {
        blocks::default_state(name).unwrap()
    }

    #[test]
    fn the_memo_answers_like_the_tag_lookup_for_every_state() {
        for id in 0..block_props::STATE_COUNT as u16 {
            for _ in 0..2 {
                assert_eq!(is_fire(id), is_fire_uncached(id), "is_fire({id})");
            }
        }
        // A state id past the table is answered without the memo and without panicking.
        assert_eq!(is_fire(u16::MAX), is_fire_uncached(u16::MAX));
    }

    #[test]
    fn flammability_is_vanillas() {
        assert_eq!(flammable(state("oak_planks")), Some((5, 20)));
        assert_eq!(flammable(state("spruce_stairs")), Some((5, 20)));
        assert_eq!(flammable(state("oak_log")), Some((5, 5)));
        assert_eq!(flammable(state("oak_leaves")), Some((30, 60)));
        assert_eq!(flammable(state("white_wool")), Some((30, 60)));
        assert_eq!(flammable(state("hay_block")), Some((60, 20)));
        for name in ["stone", "water", "oak_door", "crafting_table"] {
            assert_eq!(flammable(state(name)), None, "{name}");
        }
        let wet =
            crate::game::blocks::with_props(state("oak_slab"), &[("waterlogged", "true")]).unwrap();
        assert_eq!(flammable(wet), None);
    }

    /// Vanilla `FireBlock.bootStrap`: the nether woods never burn, plants and TNT do.
    #[test]
    fn nether_wood_is_fireproof_and_plants_and_tnt_burn() {
        for name in [
            "crimson_planks",
            "warped_stairs",
            "crimson_slab",
            "warped_fence",
            "crimson_fence_gate",
            "crimson_stem",
            "warped_hyphae",
        ] {
            assert_eq!(flammable(state(name)), None, "{name}");
        }
        assert_eq!(flammable(state("short_grass")), Some((60, 100)));
        assert_eq!(flammable(state("dandelion")), Some((60, 100)));
        assert_eq!(flammable(state("rose_bush")), Some((60, 100)));
        assert_eq!(flammable(state("white_carpet")), Some((60, 20)));
        assert_eq!(flammable(state("tnt")), Some((15, 100)));
        assert_eq!(flammable(state("bamboo_block")), Some((5, 5)));
        assert_eq!(flammable(state("dried_kelp_block")), Some((30, 60)));
        assert_eq!(flammable(state("beehive")), Some((5, 20)));
        assert_eq!(flammable(state("bee_nest")), Some((30, 20)));
    }

    /// A scheduled fire tick in a chunk outside the simulation distance stays queued untouched
    /// and runs once the chunk ticks again.
    #[test]
    fn a_fire_tick_in_a_frozen_chunk_waits_and_resumes() {
        let mut grid = Grid::new();
        grid.set([0, 63, 0], state("stone"));
        grid.set([0, 64, 0], state("fire"));
        let mut fire = FireTicks::default();
        fire.schedule([0, 64, 0], 1);
        let queued = fire.due.clone();
        let mut rng = Rng::new(5);
        let mut out = FireOutcome::default();
        grid.frozen = true;
        for _ in 0..40 {
            fire.tick(&mut grid, &env(false), &mut rng, &mut out);
        }
        assert_eq!(fire.due, queued, "the due tick is kept, not run or dropped");
        assert_eq!(grid.get([0, 64, 0]), state("fire"), "nothing aged");
        grid.frozen = false;
        fire.tick(&mut grid, &env(false), &mut rng, &mut out);
        assert_ne!(fire.due, queued, "the tick ran once a player came close");
    }

    #[test]
    fn soul_fire_needs_soul_soil_and_fire_needs_support() {
        let mut grid = Grid::new();
        grid.set([0, 63, 0], state("soul_soil"));
        assert_eq!(placement_state(&grid, [0, 64, 0]), Some(state("soul_fire")));
        grid.set([0, 64, 0], state("soul_fire"));
        assert_eq!(placement_state(&grid, [0, 64, 0]), None, "not empty");
        assert!(can_survive(&grid, [0, 64, 0], state("soul_fire")));
        grid.set([0, 63, 0], state("stone"));
        assert!(!can_survive(&grid, [0, 64, 0], state("soul_fire")));
        grid.set([0, 64, 0], state("fire"));
        assert!(can_survive(&grid, [0, 64, 0], state("fire")));
        grid.set([0, 63, 0], state("air"));
        assert!(!can_survive(&grid, [0, 64, 0], state("fire")));
        // Fire beside planks survives even without a floor.
        grid.set([1, 64, 0], state("oak_planks"));
        assert!(can_survive(&grid, [0, 64, 0], state("fire")));
        grid.set([0, 64, 0], state("air"));
        assert!(placement_state(&grid, [0, 64, 0]).is_some_and(is_fire));
        grid.set([1, 64, 0], state("stone"));
        assert_eq!(placement_state(&grid, [0, 64, 0]), None, "nothing burns");
    }

    /// How often the first tick of a fire on stone did what `happened` says, out of 20,000.
    fn count(
        blocks: &[([i32; 3], u16)],
        (age, raining): (u8, bool),
        happened: impl Fn(&Grid, &FireOutcome) -> bool,
    ) -> usize {
        let mut rng = Rng::new(7);
        let fire =
            crate::game::blocks::with_props(state("fire"), &[("age", &age.to_string())]).unwrap();
        let mut times = 0;
        for _ in 0..20_000 {
            let mut grid = Grid::new();
            grid.set([0, 63, 0], state("stone"));
            grid.set([0, 64, 0], fire);
            for &(pos, state) in blocks {
                grid.set(pos, state);
            }
            let mut out = FireOutcome::default();
            tick_one(
                &mut grid,
                &env(raining),
                [0, 64, 0],
                fire,
                &mut rng,
                &mut out,
            );
            times += usize::from(happened(&grid, &out));
        }
        times
    }

    /// `FireBlock.checkBurnOut`: planks beside a fire burn away 20 times in 300, half of them
    /// into fire; logs 5 times in 300.
    #[test]
    fn blocks_burn_away_as_often_as_in_vanilla() {
        let beside = [1, 64, 0];
        let gone = |name: &'static str| {
            count(&[(beside, state(name))], (0, false), move |grid, _| {
                grid.get(beside) != state(name)
            })
        };
        let planks = gone("oak_planks");
        assert!((1200..1470).contains(&planks), "{planks}");
        let logs = gone("oak_log");
        assert!((260..410).contains(&logs), "{logs}");
        let primed = count(&[(beside, state("tnt"))], (0, false), |_, out| {
            out.primed == [beside]
        });
        assert!((6300..7050).contains(&primed), "{primed}");
    }

    /// Beside a log that keeps the fire going, the air around what burns catches fire, up to four blocks higher but more rarely there.
    #[test]
    fn fire_spreads_to_the_air_around_fuel() {
        let caught = |at: [i32; 3], fuel, raining| {
            count(
                &[(fuel, state("white_wool")), ([-1, 64, 0], state("oak_log"))],
                (0, raining),
                move |grid, _| is_fire(grid.get(at)),
            )
        };
        // (30 + 40 + 2 * 7) / 30 is 2, so 3 in 100, and 3 in 400 four blocks up.
        let near = caught([1, 65, 0], [2, 65, 0], false);
        assert!((500..700).contains(&near), "{near}");
        let high = caught([1, 68, 0], [2, 68, 0], false);
        assert!((100..205).contains(&high), "{high}");
        assert_eq!(caught([1, 65, 0], [2, 65, 0], true), 0, "in the rain");
    }

    #[test]
    fn rain_and_age_put_fire_out() {
        let out = |grid: &Grid, _: &FireOutcome| grid.get([0, 64, 0]) == 0;
        let rain = count(&[], (0, true), out);
        assert!((3700..4300).contains(&rain), "{rain}");
        assert_eq!(count(&[], (3, false), out), 0);
        assert_eq!(count(&[], (4, false), out), 20_000);
        assert_eq!(
            count(&[([0, 63, 0], state("netherrack"))], (15, true), out),
            0
        );
        let old = count(&[([1, 64, 0], state("oak_log"))], (15, false), out);
        assert!((4700..5300).contains(&old), "{old}");
    }

    /// `FireBlock.getStateForPlacement`: fire without a floor hangs on what burns beside it.
    #[test]
    fn fire_clings_to_what_burns_beside_it() {
        let mut grid = Grid::new();
        grid.set([1, 64, 0], state("oak_planks"));
        let hangs = crate::game::blocks::with_props(state("fire"), &[("east", "true")]);
        assert_eq!(placement_state(&grid, [0, 64, 0]), hangs);
        grid.set([0, 63, 0], state("stone"));
        assert_eq!(placement_state(&grid, [0, 64, 0]), Some(state("fire")));
    }

    #[test]
    fn fire_far_from_players_waits() {
        let mut reach = Reach::default();
        assert!(reach.covers([0, 64, 0]));
        reach.radius = 128;
        assert!(!reach.covers([0, 64, 0]));
        reach.players.push(Vec3::new(100.0, 64.0, 0.0));
        assert!(reach.covers([0, 64, 0]) && !reach.covers([-40, 64, 0]));
    }

    #[test]
    fn lava_lights_the_air_beside_wood() {
        let mut grid = Grid::new();
        for x in -2..=2 {
            for z in -2..=2 {
                grid.set([x, 64, z], state("oak_planks"));
            }
        }
        grid.set([0, 64, 0], state("lava"));
        let mut rng = Rng::new(3);
        let lit = (0..20).find_map(|_| lava_ignites(&mut grid, [0, 64, 0], &mut rng).pop());
        let at = lit.expect("nothing caught fire");
        assert!(at[1] > 64 && is_fire(grid.get(at)));
    }

    /// Regions tick on their own clocks; merging work must keep the remaining delay.
    #[test]
    fn merge_keeps_remaining_delay_across_different_region_clocks() {
        let mut left = FireTicks {
            clock: 100,
            ..FireTicks::default()
        };
        let mut right = FireTicks {
            clock: 10,
            ..FireTicks::default()
        };
        right.schedule([1, 64, 0], 3);
        left.merge(right);
        assert_eq!(left.due, vec![([1, 64, 0], 103)]);
    }

    #[test]
    fn scheduled_fire_reschedules_itself() {
        let mut grid = Grid::new();
        grid.set([0, 63, 0], state("stone"));
        grid.set([0, 64, 0], state("fire"));
        let mut ticks = FireTicks::default();
        ticks.schedule([0, 64, 0], 2);
        let mut rng = Rng::new(5);
        let mut out = FireOutcome::default();
        for _ in 0..10 {
            ticks.tick(&mut grid, &env(false), &mut rng, &mut out);
        }
        assert!(ticks.due.iter().any(|(pos, _)| *pos == [0, 64, 0]));
        assert!(is_fire(grid.get([0, 64, 0])));
    }
}
