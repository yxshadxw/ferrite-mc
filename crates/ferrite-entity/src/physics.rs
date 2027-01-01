//! Entity movement against block collision shapes (vanilla `Entity.move` for simple entities).

use crate::game_event;
use crate::store::{EntityStore, Flags};
use crate::{EntityKey, rng::Rng};
use ferrite_data::block_props::{self, FluidKind};
use ferrite_math::{AABB, EPSILON, FloorInt, Vec3, collide_with_step};

/// Read access to block states. `None` means the chunk is not loaded; it collides like a full
/// block, so entities never fall into unloaded terrain.
pub trait BlockGetter {
    fn block_state(&self, x: i32, y: i32, z: i32) -> Option<u16>;

    /// The light level at a block (vanilla `getMaxLocalRawBrightness`, 0..=15), when the world
    /// has light data. `None` means unknown, which light-dependent goals treat as dark.
    fn brightness(&self, _x: i32, _y: i32, _z: i32) -> Option<u8> {
        None
    }

    /// The sky light at a block (`LightLayer.SKY`, 0..=15), when the world has light data.
    fn sky_light_level(&self, _x: i32, _y: i32, _z: i32) -> Option<u8> {
        None
    }

    /// `Level.isRainingAt` without the global weather: the sky is open (full sky light), no
    /// motion-blocking block is at or above `y`, and the biome's precipitation there is rain.
    /// `None` when the world cannot tell.
    fn rain_at(&self, _x: i32, _y: i32, _z: i32) -> Option<bool> {
        None
    }

    /// Adds the world-space boxes of the block a piston is moving through a cell.
    fn moving_boxes(&self, _x: i32, _y: i32, _z: i32, _out: &mut Vec<AABB>) {}

    /// Adds the boxes of entities that stand in the way within `area`.
    fn entity_boxes(&self, _area: AABB, _out: &mut Vec<AABB>) {}

    /// Whether lava flows as fast as in the Nether (`EnvironmentAttributes.FAST_LAVA`).
    fn fast_lava(&self) -> bool {
        false
    }
}

fn state_props(state: Option<u16>) -> Option<&'static block_props::BlockProps> {
    state
        .filter(|s| usize::from(*s) < ferrite_data::blocks::STATE_COUNT)
        .map(block_props::get)
}

const FULL: [[f64; 6]; 1] = [[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]];

/// Whether nothing but air is around `bounds` and nothing below reaches up into it. Then no fluid
/// holds what is there, no block hurts or slows it and it is not inside one, which saves asking
/// for each. `false` says nothing: the box may still touch no block.
pub(crate) fn in_the_open(blocks: &impl BlockGetter, bounds: AABB) -> bool {
    const ROOM: f64 = 1.0E-5;
    let lo = |v: f64| (v - ROOM).floor_i32();
    let hi = |v: f64| (v + ROOM).floor_i32();
    // What lies on a block is a hair above it, or exactly on it.
    let floor = (bounds.min.y + ROOM).floor_i32();
    if bounds.min.y < f64::from(floor) {
        return false;
    }
    for x in lo(bounds.min.x)..=hi(bounds.max.x) {
        for z in lo(bounds.min.z)..=hi(bounds.max.z) {
            if (floor..=hi(bounds.max.y)).any(|y| blocks.block_state(x, y, z) != Some(0)) {
                return false;
            }
            let below = blocks.block_state(x, floor - 1, z);
            if below != Some(0)
                && (is_moving(below) || shape(below).iter().any(|cuboid| cuboid[4] > 1.0))
            {
                return false;
            }
        }
    }
    true
}

pub(crate) fn shape(state: Option<u16>) -> &'static [[f64; 6]] {
    match state.filter(|s| usize::from(*s) < ferrite_data::blocks::STATE_COUNT) {
        Some(state) => block_props::collision_shape(state),
        None => &FULL,
    }
}

/// Whether a block is on its way with a piston (`minecraft:moving_piston`); what is in the way
/// then comes from [`BlockGetter::moving_boxes`].
pub fn is_moving(state: Option<u16>) -> bool {
    static STATES: std::sync::LazyLock<std::ops::RangeInclusive<u16>> =
        std::sync::LazyLock::new(|| {
            let of = |id: u16| {
                ferrite_data::blocks::state(id)
                    .is_some_and(|(name, _)| name == "minecraft:moving_piston")
            };
            let mut ids = (0..ferrite_data::blocks::STATE_COUNT as u16).filter(|&id| of(id));
            let first = ids.next().expect("vanilla has a moving piston");
            first..=ids.next_back().unwrap_or(first)
        });
    state.is_some_and(|state| STATES.contains(&state))
}

/// How far a box gets towards `delta` (`Entity.collide` without a step up).
pub fn collide(blocks: &impl BlockGetter, bounds: AABB, delta: Vec3) -> Vec3 {
    let shapes = collision_boxes(blocks, bounds.expand_towards(delta));
    collide_with_step(bounds, delta, &shapes, 0.0)
}

/// The top of a block's collision shape, `None` for a block without one.
pub fn shape_top(state: Option<u16>) -> Option<f64> {
    shape(state).iter().map(|b| b[4]).reduce(f64::max)
}

/// World-space collision boxes of the blocks `area` can touch. Like vanilla's
/// `BlockCollisions`, one extra block is scanned below for shapes taller than a block.
pub fn collision_boxes(blocks: &impl BlockGetter, area: AABB) -> Vec<AABB> {
    let mut out = Vec::new();
    collision_boxes_into(blocks, area, &mut out);
    out
}

fn collision_boxes_into(blocks: &impl BlockGetter, area: AABB, out: &mut Vec<AABB>) {
    out.clear();
    let lo = |v: f64| (v - EPSILON).floor_i32();
    let hi = |v: f64| (v + EPSILON).floor_i32();
    for x in lo(area.min.x)..=hi(area.max.x) {
        for z in lo(area.min.z)..=hi(area.max.z) {
            for y in lo(area.min.y) - 1..=hi(area.max.y) {
                let state = blocks.block_state(x, y, z);
                if state == Some(0) {
                    continue;
                }
                let boxes = shape(state);
                if boxes.is_empty() {
                    if is_moving(state) {
                        let before = out.len();
                        blocks.moving_boxes(x, y, z, out);
                        let mut index = before;
                        while index < out.len() {
                            if out[index].intersects(area) {
                                index += 1;
                            } else {
                                out.remove(index);
                            }
                        }
                    }
                    continue;
                }
                let offset = Vec3::new(f64::from(x), f64::from(y), f64::from(z));
                for b in boxes {
                    let world = AABB::new(b[0], b[1], b[2], b[3], b[4], b[5]).move_by(offset);
                    if world.intersects(area) {
                        out.push(world);
                    }
                }
            }
        }
    }
    blocks.entity_boxes(area, out);
}

/// Whether `area` overlaps no block collision box (vanilla `noCollision`), without heap
/// allocation — exits on the first intersecting collision box.
pub fn no_collision(blocks: &impl BlockGetter, area: AABB) -> bool {
    let lo = |v: f64| (v - EPSILON).floor_i32();
    let hi = |v: f64| (v + EPSILON).floor_i32();
    for x in lo(area.min.x)..=hi(area.max.x) {
        for z in lo(area.min.z)..=hi(area.max.z) {
            for y in lo(area.min.y) - 1..=hi(area.max.y) {
                let state = blocks.block_state(x, y, z);
                if state == Some(0) {
                    continue;
                }
                let boxes = shape(state);
                if boxes.is_empty() {
                    if is_moving(state) {
                        let mut moving = Vec::new();
                        blocks.moving_boxes(x, y, z, &mut moving);
                        if moving.iter().any(|b| b.intersects(area)) {
                            return false;
                        }
                    }
                    continue;
                }
                let offset = Vec3::new(f64::from(x), f64::from(y), f64::from(z));
                for b in boxes {
                    let world = AABB::new(b[0], b[1], b[2], b[3], b[4], b[5]).move_by(offset);
                    if world.intersects(area) {
                        return false;
                    }
                }
            }
        }
    }
    let mut entities = Vec::new();
    blocks.entity_boxes(area, &mut entities);
    entities.is_empty()
}

/// Vanilla `Mth.equal`.
fn mth_equal(a: f64, b: f64) -> bool {
    (b - a).abs() < f64::from(1.0E-5_f32)
}

fn block_pos(v: Vec3) -> (i32, i32, i32) {
    (v.x.floor_i32(), v.y.floor_i32(), v.z.floor_i32())
}

/// How far below its feet the block lies that affects how an entity moves.
pub const BELOW: f64 = 0.500_001_f32 as f64;

/// Vanilla `getOnPos(offset)` without a supporting-block search: the block `offset` below the
/// feet.
pub fn on_pos(pos: Vec3, offset: f64) -> (i32, i32, i32) {
    block_pos(Vec3::new(pos.x, pos.y - offset, pos.z))
}

/// `Entity.getOnPos` with the block that carries the entity (`mainSupportingBlockPos`): of all
/// blocks under its box the one whose centre is nearest.
pub fn carrying_pos(
    blocks: &impl BlockGetter,
    bounds: AABB,
    pos: Vec3,
    moved: Vec3,
    offset: f64,
) -> (i32, i32, i32) {
    let straight = on_pos(pos, offset);
    let carrying = carrying_block(blocks, bounds, pos).or_else(|| {
        // It went over the edge just now: what it stood on still counts for this tick.
        let back = Vec3::new(-moved.x, 0.0, -moved.z);
        (back != Vec3::ZERO)
            .then(|| carrying_block(blocks, bounds.move_by(back), pos))
            .flatten()
    });
    match carrying {
        // A fence or a wall counts itself, though it is higher than a block.
        Some(at) if offset <= 0.5 && at.1 < straight.1 && high(blocks, at) => at,
        Some((x, _, z)) => (x, straight.1, z),
        None => straight,
    }
}

/// Whether a block has a shape higher than itself.
fn high(blocks: &impl BlockGetter, (x, y, z): (i32, i32, i32)) -> bool {
    (shape(blocks.block_state(x, y, z)).iter()).any(|b| b[4] > 1.0)
}

/// `CollisionGetter.findSupportingBlock`: of the blocks under a box the one nearest to `pos`.
fn carrying_block(blocks: &impl BlockGetter, bounds: AABB, pos: Vec3) -> Option<(i32, i32, i32)> {
    let sole = AABB::new(
        bounds.min.x,
        bounds.min.y - 1.0E-6,
        bounds.min.z,
        bounds.max.x,
        bounds.min.y,
        bounds.max.z,
    );
    let carries = |(x, y, z): (i32, i32, i32)| {
        let offset = Vec3::new(f64::from(x), f64::from(y), f64::from(z));
        (shape(blocks.block_state(x, y, z)).iter()).any(|b| {
            AABB::new(b[0], b[1], b[2], b[3], b[4], b[5])
                .move_by(offset)
                .intersects(sole)
        })
    };
    // Mostly the block right under the middle is there, and then none is nearer.
    let middle = block_pos(Vec3::new(pos.x, sole.min.y, pos.z));
    if carries(middle) {
        return Some(middle);
    }
    let mut best: Option<(f64, (i32, i32, i32))> = None;
    let (lo, hi) = (block_pos(sole.min), block_pos(sole.max));
    for y in lo.1 - 1..=hi.1 {
        for z in lo.2..=hi.2 {
            for x in lo.0..=hi.0 {
                let (dx, dy, dz) = (
                    f64::from(x) + 0.5 - pos.x,
                    f64::from(y) + 0.5 - pos.y,
                    f64::from(z) + 0.5 - pos.z,
                );
                let distance = dx * dx + dy * dy + dz * dz;
                // Of two that are as near the later one counts.
                if best.is_none_or(|(least, _)| distance <= least) && carries((x, y, z)) {
                    best = Some((distance, (x, y, z)));
                }
            }
        }
    }
    best.map(|(_, at)| at)
}

/// Friction of the block at `at`; unloaded blocks count as ordinary blocks.
pub fn friction(blocks: &impl BlockGetter, at: (i32, i32, i32)) -> f64 {
    let state = blocks.block_state(at.0, at.1, at.2);
    if state == Some(0) {
        return 0.6;
    }
    state_props(state).map_or(0.6, |p| f64::from(p.friction))
}

fn speed_factor(blocks: &impl BlockGetter, at: (i32, i32, i32)) -> f64 {
    let state = blocks.block_state(at.0, at.1, at.2);
    if state == Some(0) {
        return 1.0;
    }
    state_props(state).map_or(1.0, |p| f64::from(p.speed_factor))
}

/// How deep `area` reaches into water and lava, vanilla's `getFluidHeight` without flow.
///
/// Both heights come from one pass over the area: each block state is read and classified once
/// instead of repeating the scan for water and lava separately.
pub fn fluid_heights(blocks: &impl BlockGetter, bounds: AABB) -> (f64, f64) {
    enum Fluid {
        Water(u8),
        Lava(u8),
    }
    let classify = |state: Option<u16>| -> Option<Fluid> {
        if state == Some(0) {
            return None;
        }
        state_props(state)
            .and_then(|p| p.fluid)
            .and_then(|(kind, amount, _)| match kind {
                FluidKind::Water | FluidKind::FlowingWater => Some(Fluid::Water(amount)),
                FluidKind::Lava | FluidKind::FlowingLava => Some(Fluid::Lava(amount)),
                FluidKind::Other(_) => None,
            })
    };
    let mut water_height: f64 = 0.0;
    let mut lava_height: f64 = 0.0;
    // `Entity.getFluidInteractionBox`: touching a side is not being inside.
    let area = bounds.deflate_all(0.001);
    let (x0, y0, z0) = block_pos(area.min);
    let hi = |v: f64| v.ceil_i32() - 1;
    let (x1, y1, z1) = (hi(area.max.x), hi(area.max.y), hi(area.max.z));
    for x in x0..=x1 {
        for z in z0..=z1 {
            let mut water_top: Option<(i32, u8, bool)> = None;
            let mut lava_top: Option<(i32, u8, bool)> = None;
            // The highest cell of each fluid decides its column height. Only a fluid in the
            // top scanned cell can be "full": any lower fluid has a non-matching cell above it.
            for y in (y0..=y1).rev() {
                let Some(fluid) = classify(blocks.block_state(x, y, z)) else {
                    continue;
                };
                match fluid {
                    Fluid::Water(amount) => {
                        if water_top.is_none() {
                            let full = y == y1
                                && matches!(
                                    classify(blocks.block_state(x, y1 + 1, z)),
                                    Some(Fluid::Water(_))
                                );
                            water_top = Some((y, amount, full));
                        }
                    }
                    Fluid::Lava(amount) => {
                        if lava_top.is_none() {
                            let full = y == y1
                                && matches!(
                                    classify(blocks.block_state(x, y1 + 1, z)),
                                    Some(Fluid::Lava(_))
                                );
                            lava_top = Some((y, amount, full));
                        }
                    }
                }
                if water_top.is_some() && lava_top.is_some() {
                    break;
                }
            }
            if let Some((y, amount, full)) = water_top {
                let top = f64::from(y)
                    + if full {
                        1.0
                    } else {
                        f64::from(f32::from(amount) / 9.0)
                    };
                if top >= area.min.y {
                    water_height = water_height.max(top - bounds.min.y);
                }
            }
            if let Some((y, amount, full)) = lava_top {
                let top = f64::from(y)
                    + if full {
                        1.0
                    } else {
                        f64::from(f32::from(amount) / 9.0)
                    };
                if top >= area.min.y {
                    lava_height = lava_height.max(top - bounds.min.y);
                }
            }
        }
    }
    (water_height, lava_height)
}

/// How deep `area` reaches into water (or lava), vanilla's `getFluidHeight` without flow.
pub fn fluid_height(blocks: &impl BlockGetter, area: AABB, lava: bool) -> f64 {
    let (water, lava_height) = fluid_heights(blocks, area);
    if lava { lava_height } else { water }
}

/// `Fluid.getOwnHeight` of the matching fluid at a block, 0 without any and `None` for the other
/// fluid, with whether it is falling.
fn own_height(state: Option<u16>, lava: bool) -> Option<(f32, bool)> {
    if state == Some(0) {
        return Some((0.0, false));
    }
    let Some((kind, amount, falling)) = state_props(state).and_then(|p| p.fluid) else {
        return Some((0.0, false));
    };
    let matches = match kind {
        FluidKind::Water | FluidKind::FlowingWater => !lava,
        FluidKind::Lava | FluidKind::FlowingLava => lava,
        FluidKind::Other(_) => false,
    };
    matches.then(|| (f32::from(amount) / 9.0, falling))
}

/// The height of the water in a cell (`FluidState.getHeight`) and whether it is a source.
pub(crate) fn water_in(blocks: &impl BlockGetter, x: i32, y: i32, z: i32) -> Option<(f32, bool)> {
    let state = blocks.block_state(x, y, z);
    let (own, _) = own_height(state, false).filter(|(height, _)| *height > 0.0)?;
    let above = own_height(blocks.block_state(x, y + 1, z), false);
    let height = if above.is_some_and(|(height, _)| height > 0.0) {
        1.0
    } else {
        own
    };
    let source = state_props(state)
        .and_then(|props| props.fluid)
        .is_some_and(|(kind, ..)| kind == FluidKind::Water);
    Some((height, source))
}

/// Whether the horizontal face of a block towards (`dx`, `dz`) is closed, so water falling along
/// it pulls down (`FlowingFluid.isSolidFace`).
fn closed_face(state: Option<u16>, dx: i32, dz: i32) -> bool {
    let Some(props) = state_props(state) else {
        return false;
    };
    let name = state
        .and_then(ferrite_data::blocks::state)
        .map_or("", |(name, _)| name);
    if matches!(name, "minecraft:ice" | "minecraft:frosted_ice") {
        return false;
    }
    if props.full_collision {
        return true;
    }
    let boxes = shape(state);
    let touches = |b: &[f64; 6]| match (dx, dz) {
        (1, _) => b[3] >= 1.0,
        (-1, _) => b[0] <= 0.0,
        (_, 1) => b[5] >= 1.0,
        _ => b[2] <= 0.0,
    };
    let (low, high) = if dx == 0 { (0, 3) } else { (2, 5) };
    boxes.iter().any(touches)
        && (0..256).all(|cell| {
            let u = (f64::from(cell % 16) + 0.5) / 16.0;
            let v = (f64::from(cell / 16) + 0.5) / 16.0;
            boxes
                .iter()
                .any(|b| touches(b) && b[low] <= u && u <= b[high] && b[1] <= v && v <= b[4])
        })
}

/// `FlowingFluid.getFlow` of the fluid with height `own` at a block.
fn flow(blocks: &impl BlockGetter, at: (i32, i32, i32), own: (f32, bool), lava: bool) -> Vec3 {
    const SIDES: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];
    let (x, y, z) = at;
    let (own, falling) = own;
    let (mut flow_x, mut flow_z) = (0.0_f64, 0.0_f64);
    for (dx, dz) in SIDES {
        let state = blocks.block_state(x + dx, y, z + dz);
        let Some((height, _)) = own_height(state, lava) else {
            continue;
        };
        let mut drop = 0.0_f32;
        if height == 0.0 {
            let closed = state != Some(0)
                && (state_props(state).is_none_or(|p| p.blocks_motion)
                    || state
                        .and_then(ferrite_data::blocks::state)
                        .is_some_and(|(name, _)| name.ends_with("_sign")));
            if !closed
                && let Some((below, _)) =
                    own_height(blocks.block_state(x + dx, y - 1, z + dz), lava)
                && below > 0.0
            {
                drop = own - (below - 0.888_888_9_f32);
            }
        } else {
            drop = own - height;
        }
        if drop != 0.0 {
            flow_x += f64::from(dx as f32 * drop);
            flow_z += f64::from(dz as f32 * drop);
        }
    }
    let mut flow = Vec3::new(flow_x, 0.0, flow_z);
    if falling {
        let same = |state| own_height(state, lava).is_some_and(|(height, _)| height > 0.0);
        let closed = |y: i32, dx: i32, dz: i32| {
            let state = blocks.block_state(x + dx, y, z + dz);
            !same(state) && closed_face(state, dx, dz)
        };
        if SIDES
            .iter()
            .any(|&(dx, dz)| closed(y, dx, dz) || closed(y + 1, dx, dz))
        {
            flow = flow.normalize();
            flow.y -= 6.0;
        }
    }
    flow.normalize()
}

/// Where the current of the fluid an entity stands in goes (`EntityFluidInteraction`): every
/// cell of the fluid counts, less while the entity is less than 0.4 deep. Only players feel how
/// strong it is, everything else is pushed evenly.
fn mean_current(blocks: &impl BlockGetter, bounds: AABB, lava: bool) -> Vec3 {
    let area = bounds.deflate_all(0.001);
    let mut depth = 0.0_f64;
    let mut sum = Vec3::ZERO;
    let (x0, y0, z0) = block_pos(area.min);
    let hi = |v: f64| v.ceil_i32() - 1;
    let (x1, y1, z1) = (hi(area.max.x), hi(area.max.y), hi(area.max.z));
    for x in x0..=x1 {
        for y in y0..=y1 {
            for z in z0..=z1 {
                let Some(own) = own_height(blocks.block_state(x, y, z), lava) else {
                    continue;
                };
                if own.0 == 0.0 {
                    continue;
                }
                let above = own_height(blocks.block_state(x, y + 1, z), lava);
                let height = if above.is_some_and(|(height, _)| height > 0.0) {
                    1.0
                } else {
                    f64::from(own.0)
                };
                let top = f64::from(y) + height;
                if top < area.min.y {
                    continue;
                }
                depth = depth.max(top - bounds.min.y);
                let mut current = flow(blocks, (x, y, z), own, lava);
                if depth < 0.4 {
                    current = current * depth;
                }
                sum += current;
            }
        }
    }
    if sum.length_sqr() < f64::from(1.0E-5_f32) {
        return Vec3::ZERO;
    }
    sum.normalize()
}

/// The speed of an entity after the current of the water, or without any the lava, it stands in
/// (`Entity.updateFluidInteraction`).
pub fn drift(blocks: &impl BlockGetter, bounds: AABB, vel: Vec3) -> Vec3 {
    let (water, lava) = fluid_heights(blocks, bounds);
    drift_at(blocks, bounds, vel, water, lava)
}

/// [`drift`] with the depths already known.
pub fn drift_at(blocks: &impl BlockGetter, bounds: AABB, vel: Vec3, water: f64, lava: f64) -> Vec3 {
    const LEAST: f64 = 0.004_500_000_000_000_000_5;
    let strength = if water > 0.0 {
        0.014
    } else if lava <= 0.0 {
        return vel;
    } else if blocks.fast_lava() {
        0.007
    } else {
        0.002_333_333_333_333_333_5
    };
    let current = mean_current(blocks, bounds, water <= 0.0);
    if current == Vec3::ZERO {
        return vel;
    }
    let mut push = current * strength;
    if vel.x.abs() < 0.003 && vel.z.abs() < 0.003 && push.length() < LEAST {
        push = push.normalize() * LEAST;
    }
    vel + push
}

/// How much of its fall speed an entity gets back when it lands on the block at `at`
/// (`Entity.getBlockBounciness`): all of it on slime, three quarters on a bed or a shelf
/// mushroom, and what is not alive a fifth less.
pub fn landing_restitution(
    blocks: &impl BlockGetter,
    (x, y, z): (i32, i32, i32),
    living: bool,
) -> f64 {
    let Some(state) = blocks.block_state(x, y, z) else {
        return 0.0;
    };
    // A table avoids string lookups on every grounded mob on every tick.
    static BOUNCE: std::sync::OnceLock<Box<[f32]>> = std::sync::OnceLock::new();
    let table = BOUNCE.get_or_init(|| {
        (0..ferrite_data::blocks::STATE_COUNT)
            .map(|id| match ferrite_data::blocks::state(id as u16) {
                Some(("minecraft:slime_block", _)) => 1.0,
                Some(("minecraft:shelf_mushroom", _)) => 0.75,
                Some((name, _)) if name.ends_with("_bed") => 0.75,
                _ => 0.0,
            })
            .collect()
    });
    let bounce = table.get(usize::from(state)).copied().unwrap_or(0.0);
    f64::from(if living { bounce } else { bounce * 0.8 })
}

/// `Entity.getGravity` of what a kind of entity falls with.
fn own_gravity(data: &crate::store::EntityData) -> f64 {
    if data.mob.is_some() {
        0.08
    } else if data.orb.is_some() {
        0.03
    } else {
        0.04
    }
}

/// Moves an entity by `delta` with optional vertical `step_height` (e.g. `0.6` for living mobs,
/// `0.0` for projectiles/items), updating position, collision and on-ground flags, zeroing velocity
/// on blocked axes and applying the block speed factor.
pub fn move_entity_with_step(
    store: &mut EntityStore,
    key: EntityKey,
    delta: Vec3,
    blocks: &impl BlockGetter,
    step_height: f64,
) {
    // Resolve the dense index once; every column read and write below reuses it.
    let Some(dense) = store.dense(key) else {
        return;
    };
    let (pos, bbox, mut flags) = (
        store.positions()[dense],
        store.boxes()[dense],
        store.all_flags()[dense],
    );
    if flags.has(Flags::NO_PHYSICS) {
        store.set_pos_at(key, dense, pos + delta);
        flags.set(Flags::HORIZONTAL_COLLISION, false);
        flags.set(Flags::VERTICAL_COLLISION, false);
        store.set_flags_at(dense, flags);
        return;
    }
    let mut delta = delta;
    let stuck = store.data_slice()[dense].stuck;
    if stuck.length_sqr() > 1.0E-7 {
        // `Entity.stuckSpeedMultiplier`: a web lets it creep on and takes all its speed.
        delta = Vec3::new(delta.x * stuck.x, delta.y * stuck.y, delta.z * stuck.z);
        store.data_at_mut(dense).stuck = Vec3::ZERO;
        store.set_vel_at(dense, Vec3::ZERO);
    }
    thread_local! {
        static COLLISION_SCRATCH: std::cell::RefCell<Vec<AABB>> =
            const { std::cell::RefCell::new(Vec::new()) };
    }
    // Vanilla `Entity.collide`: step-up only applies while grounded (`onGround`) AND moving
    // horizontally; a purely vertical tick (gravity on a stationary grounded mob) never steps up,
    // so skip expanding the collision search box upward by `step_height`.
    let effective_step =
        if step_height > 0.0 && flags.has(Flags::ON_GROUND) && (delta.x != 0.0 || delta.z != 0.0) {
            step_height
        } else {
            0.0
        };
    let movement = if delta.x == 0.0 && delta.y == 0.0 && delta.z == 0.0 {
        Vec3::ZERO
    } else {
        COLLISION_SCRATCH.with(|cell| {
            let mut shapes = cell.borrow_mut();
            let search_area =
                bbox.expand_towards(delta)
                    .expand_towards(Vec3::new(0.0, effective_step, 0.0));
            collision_boxes_into(blocks, search_area, &mut shapes);
            collide_with_step(bbox, delta, &shapes, effective_step)
        })
    };
    let length = movement.length_sqr();
    let mut pos = pos;
    if length > 1.0E-7 || delta.length_sqr() - length < 1.0E-7 {
        pos += movement;
        store.set_pos_at(key, dense, pos);
    }
    let x_collision = !mth_equal(delta.x, movement.x);
    let z_collision = !mth_equal(delta.z, movement.z);
    let horizontal = x_collision || z_collision;
    flags.set(Flags::HORIZONTAL_COLLISION, horizontal);
    let moved_vertically = delta.y.abs() > 0.0;
    let mut vertical = flags.has(Flags::VERTICAL_COLLISION);
    if moved_vertically {
        vertical = delta.y != movement.y;
        flags.set(Flags::VERTICAL_COLLISION, vertical);
        flags.set(Flags::ON_GROUND, vertical && delta.y < 0.0);
    }
    // `Entity.checkFallDamage`; mobs count how far they fell themselves.
    flags.set(
        Flags::FALLING,
        flags.has(Flags::FALLING) || movement.y < 0.0,
    );
    if flags.has(Flags::ON_GROUND) && flags.has(Flags::FALLING) {
        flags.set(Flags::FALLING, false);
        post_landing(store, key, dense, blocks);
    }
    let mut vel = store.velocities()[dense];
    if moved_vertically && vertical || horizontal {
        if x_collision {
            vel.x = 0.0;
        }
        if z_collision {
            vel.z = 0.0;
        }
        if vertical {
            // `Entity.restituteMovementAfterCollisions`: stop, except on a bouncy block, which
            // throws it back with what is left of the tick.
            let data = &store.data_slice()[dense];
            let gravity = if flags.has(Flags::NO_GRAVITY) {
                0.0
            } else {
                own_gravity(data)
            };
            let restitution = if -vel.y > gravity && delta.y < 0.0 {
                let ground = carrying_pos(blocks, store.boxes()[dense], pos, movement, 0.2);
                landing_restitution(blocks, ground, data.mob.is_some())
            } else {
                0.0
            };
            vel.y = if restitution > 0.0 {
                let part = movement.y / delta.y;
                let drag = 1.0 + part * (f64::from(0.98_f32) - 1.0);
                (part * gravity - vel.y) * drag * restitution
            } else {
                0.0
            };
        }
    }
    // `AbstractMinecart.getBlockSpeedFactor`: what lies under a rail does not slow a cart.
    let on_rail = || {
        let (x, y, z) = block_pos(pos);
        store.data_slice()[dense].minecart.is_some()
            && blocks
                .block_state(x, y, z)
                .and_then(ferrite_data::blocks::state)
                .is_some_and(|(name, _)| name.ends_with("rail"))
    };
    if (vel.x != 0.0 || vel.z != 0.0) && !on_rail() {
        let here = speed_factor(blocks, block_pos(pos));
        let factor = if here == 1.0 {
            speed_factor(
                blocks,
                carrying_pos(blocks, store.boxes()[dense], pos, movement, BELOW),
            )
        } else {
            here
        };
        vel.x *= factor;
        vel.z *= factor;
    }
    store.set_vel_at(dense, vel);
    store.set_flags_at(dense, flags);
}

/// What the blocks an entity went through did to it, besides its motion.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Touched {
    pub lava: bool,
    pub water: bool,
    /// The damage of the fire.
    pub fire: f32,
    pub cactus: bool,
}

/// Whether a box that goes `way` is in `cell` at one of 31 points between its start and its end.
///
/// Out of line: inlined, the compiler works out every step for each entity on each tick before it
/// knows whether any block on the way matters.
#[cold]
#[inline(never)]
fn passes_through(before: AABB, way: Vec3, cell: AABB) -> bool {
    (1..32).any(|step| {
        let part = f64::from(step) / 32.0;
        before.move_by(way * part).intersects(cell)
    })
}

/// `Entity.applyEffectsFromBlocks` of what is not alive and came from `from`: webs and powder
/// snow hold it, honey slows its slide, bubbles lift or pull it.
pub fn touch_blocks(
    store: &mut EntityStore,
    key: EntityKey,
    from: Vec3,
    blocks: &impl BlockGetter,
) -> Touched {
    #[derive(Clone, Copy, PartialEq)]
    enum Kind {
        None,
        Web,
        Snow,
        Honey,
        BubblesUp,
        BubblesDown,
        Fire,
        SoulFire,
        Cactus,
        Fluid,
    }
    static KINDS: std::sync::OnceLock<Box<[Kind]>> = std::sync::OnceLock::new();
    let kinds = KINDS.get_or_init(|| {
        (0..ferrite_data::blocks::STATE_COUNT)
            .map(|id| match ferrite_data::blocks::state(id as u16) {
                Some(("minecraft:cobweb", _)) => Kind::Web,
                Some(("minecraft:powder_snow", _)) => Kind::Snow,
                Some(("minecraft:honey_block", _)) => Kind::Honey,
                Some(("minecraft:bubble_column", props)) => {
                    if props.contains(&("drag", "true")) {
                        Kind::BubblesDown
                    } else {
                        Kind::BubblesUp
                    }
                }
                Some(("minecraft:fire", _)) => Kind::Fire,
                Some(("minecraft:soul_fire", _)) => Kind::SoulFire,
                Some(("minecraft:cactus", _)) => Kind::Cactus,
                _ if block_props::get(id as u16).fluid.is_some() => Kind::Fluid,
                _ => Kind::None,
            })
            .collect()
    });
    let mut touched = Touched::default();
    let Some(dense) = store.dense(key) else {
        return touched;
    };
    let pos = store.positions()[dense];
    let now = store.boxes()[dense].deflate_all(f64::from(1.0E-5_f32));
    let before = now.move_by(from - pos);
    let on_ground = store.all_flags()[dense].has(Flags::ON_GROUND);
    let half = store.data_slice()[dense].width / 2.0;
    let mut vel = store.velocities()[dense];
    let mut stuck = store.data_slice()[dense].stuck;
    let way = now.union(before);
    let far = (pos - from).length_sqr() > 1.0;
    let (lo, hi) = (block_pos(way.min), block_pos(way.max));
    for y in lo.1..=hi.1 {
        for x in lo.0..=hi.0 {
            for z in lo.2..=hi.2 {
                let Some(state) = blocks.block_state(x, y, z).filter(|&state| state != 0) else {
                    continue;
                };
                let kind = kinds.get(usize::from(state)).copied().unwrap_or(Kind::None);
                if kind == Kind::None {
                    continue;
                }
                let cell = AABB::new(0.0, 0.0, 0.0, 1.0, 1.0, 1.0).move_by(Vec3::new(
                    f64::from(x),
                    f64::from(y),
                    f64::from(z),
                ));
                let stays = now.intersects(cell);
                // A long way is walked in steps that miss no block.
                let passed =
                    || before.intersects(cell) || far && passes_through(before, pos - from, cell);
                if !stays && !passed() {
                    continue;
                }
                match kind {
                    Kind::Web => stuck = Vec3::new(0.25, f64::from(0.05_f32), 0.25),
                    Kind::Snow => {
                        stuck = Vec3::new(f64::from(0.9_f32), 1.5, f64::from(0.9_f32));
                    }
                    Kind::Honey => {
                        // `HoneyBlock.isSlidingDown` and `doSlideMovement`.
                        const DRAG: f64 = 0.98_f32 as f64;
                        let old = vel.y / DRAG + 0.08;
                        let reach = 0.4375 + half;
                        let beside =
                            |at: i32, own: f64| (f64::from(at) + 0.5 - own).abs() + 1.0E-7 > reach;
                        if !on_ground
                            && pos.y <= f64::from(y) + 0.9375 - 1.0E-7
                            && old < -0.08
                            && (beside(x, pos.x) || beside(z, pos.z))
                        {
                            if old < -0.13 {
                                vel.x *= -0.05 / old;
                                vel.z *= -0.05 / old;
                            }
                            vel.y = (-0.05 - 0.08) * DRAG;
                        }
                    }
                    Kind::BubblesUp | Kind::BubblesDown if stays => {
                        let above = blocks.block_state(x, y + 1, z);
                        let open = shape(above).is_empty()
                            && state_props(above).is_none_or(|props| props.fluid.is_none());
                        vel.y = match (kind == Kind::BubblesDown, open) {
                            (true, true) => (vel.y - 0.03).max(-0.9),
                            (true, false) => (vel.y - 0.03).max(-0.3),
                            (false, true) => (vel.y + 0.1).min(1.8),
                            (false, false) => (vel.y + 0.06).min(0.7),
                        };
                        touched.water = true;
                    }
                    Kind::BubblesUp | Kind::BubblesDown => touched.water = true,
                    Kind::Fire => touched.fire = touched.fire.max(1.0),
                    Kind::SoulFire => touched.fire = touched.fire.max(2.0),
                    Kind::Cactus => touched.cactus = true,
                    Kind::Fluid => {
                        let lava = own_height(Some(state), true).is_some_and(|(h, _)| h > 0.0);
                        let own = own_height(Some(state), lava).map_or(0.0, |(h, _)| h);
                        let above = own_height(blocks.block_state(x, y + 1, z), lava);
                        let height = if above.is_some_and(|(h, _)| h > 0.0) {
                            1.0
                        } else {
                            f64::from(own)
                        };
                        if way.min.y < f64::from(y) + height {
                            touched.lava |= lava;
                            touched.water |= !lava;
                        }
                    }
                    Kind::None => {}
                }
            }
        }
    }
    store.set_vel_at(dense, vel);
    if stuck != Vec3::ZERO {
        store.data_at_mut(dense).stuck = stuck;
    }
    touched
}

/// `Entity.checkFallDamage` of what is no mob: things that drop are heard when they land.
fn post_landing(store: &EntityStore, key: EntityKey, dense: usize, blocks: &impl BlockGetter) {
    let data = &store.data_slice()[dense];
    let silent = data.mob.is_some() || data.arrow.is_some() || data.boat.is_some();
    if !game_event::heard() || silent || fluid_height(blocks, store.boxes()[dense], false) > 0.0 {
        return;
    }
    let (x, y, z) = on_pos(store.positions()[dense], 0.2);
    let ground = blocks.block_state(x, y, z);
    game_event::post_from(game_event::Event::HitGround, store, key, ground);
}

/// Moves an entity by `delta` with zero step-up.
pub fn move_entity(
    store: &mut EntityStore,
    key: EntityKey,
    delta: Vec3,
    blocks: &impl BlockGetter,
) {
    move_entity_with_step(store, key, delta, blocks, 0.0);
}

/// Vanilla `moveTowardsClosestSpace`: pushes an entity stuck in a block toward the nearest
/// open face.
pub fn move_towards_closest_space(
    store: &mut EntityStore,
    key: EntityKey,
    at: Vec3,
    blocks: &impl BlockGetter,
    rng: &mut Rng,
) {
    let (x, y, z) = block_pos(at);
    let local = at - Vec3::new(f64::from(x), f64::from(y), f64::from(z));
    // North, south, west, east, up: (axis, step, offset).
    let directions = [
        (2, -1, (0, 0, -1)),
        (2, 1, (0, 0, 1)),
        (0, -1, (-1, 0, 0)),
        (0, 1, (1, 0, 0)),
        (1, 1, (0, 1, 0)),
    ];
    let mut best = (1, 1);
    let mut closest = f64::MAX;
    for (axis, step, (dx, dy, dz)) in directions {
        let full = state_props(blocks.block_state(x + dx, y + dy, z + dz))
            .is_none_or(|p| p.full_collision);
        if !full {
            let d = [local.x, local.y, local.z][axis];
            let oriented = if step > 0 { 1.0 - d } else { d };
            if oriented < closest {
                closest = oriented;
                best = (axis, step);
            }
        }
    }
    let speed = f64::from(rng.next_f32() * 0.2 + 0.1) * f64::from(best.1);
    let scaled = store.vel(key).unwrap_or_default() * 0.75;
    let vel = match best.0 {
        0 => Vec3::new(speed, scaled.y, scaled.z),
        1 => Vec3::new(scaled.x, speed, scaled.z),
        _ => Vec3::new(scaled.x, scaled.y, speed),
    };
    store.set_vel(key, vel);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::HashMap;

    /// Stone below `floor`, air above, plus explicit overrides.
    pub struct TestWorld {
        pub floor: i32,
        pub blocks: HashMap<(i32, i32, i32), u16>,
    }

    impl TestWorld {
        pub fn flat(floor: i32) -> Self {
            Self {
                floor,
                blocks: HashMap::new(),
            }
        }
    }

    impl BlockGetter for TestWorld {
        fn block_state(&self, x: i32, y: i32, z: i32) -> Option<u16> {
            if let Some(state) = self.blocks.get(&(x, y, z)) {
                return Some(*state);
            }
            let name = if y < self.floor { "stone" } else { "air" };
            ferrite_data::blocks::default_state(name)
        }
    }

    #[test]
    fn boxes_and_fluids() {
        let world = TestWorld::flat(64);
        let above = AABB::new(0.2, 64.0, 0.2, 0.4, 64.2, 0.4);
        assert!(no_collision(&world, above));
        assert!(!no_collision(
            &world,
            above.move_by(Vec3::new(0.0, -0.5, 0.0))
        ));
        let mut wet = TestWorld::flat(64);
        let water = ferrite_data::blocks::default_state("water").unwrap();
        wet.blocks.insert((0, 64, 0), water);
        let depth = fluid_height(&wet, above, false);
        assert!(depth > 0.1, "{depth}");
        assert_eq!(fluid_height(&wet, above, true), 0.0);
        assert_eq!(fluid_heights(&wet, above), (depth, 0.0));

        // One pass reports water and lava heights from one area.
        let mut both = TestWorld::flat(64);
        let lava = ferrite_data::blocks::default_state("lava").unwrap();
        both.blocks.insert((0, 64, 0), water);
        both.blocks.insert((0, 63, 0), lava);
        let mixed = AABB::new(0.2, 63.0, 0.2, 0.4, 64.2, 0.4);
        let (water_depth, lava_depth) = fluid_heights(&both, mixed);
        assert!(
            water_depth > lava_depth && lava_depth > 0.5,
            "{water_depth} {lava_depth}"
        );
        both.blocks.insert((0, 65, 0), water);
        let (water_depth, lava_depth) = fluid_heights(&both, mixed);
        assert!((water_depth - 2.0).abs() < 1e-12, "{water_depth}");
        assert!((lava_depth - 8.0 / 9.0).abs() < 1e-7, "{lava_depth}");
        assert!((friction(&world, (0, 63, 0)) - 0.6).abs() < 1e-6);
    }

    #[test]
    fn landing_on_a_slime_block_or_bed_rebounds_the_fall_speed() {
        let mut world = TestWorld::flat(64);
        world.blocks.insert(
            (0, 63, 0),
            ferrite_data::blocks::default_state("slime_block").unwrap(),
        );
        world.blocks.insert(
            (5, 63, 0),
            ferrite_data::blocks::default_state("red_bed").unwrap(),
        );
        let at = |x: i32| (x, 63, 0);
        assert_eq!(landing_restitution(&world, at(0), true), 1.0);
        assert_eq!(
            landing_restitution(&world, at(0), false),
            f64::from(0.8_f32)
        );
        assert_eq!(landing_restitution(&world, at(5), true), 0.75);
        assert_eq!(landing_restitution(&world, at(9), true), 0.0);

        // A zombie falling at 0.9 b/t onto slime leaves with +0.9, onto stone with 0.
        let drop = |x: f64| {
            let mut store = EntityStore::default();
            let key = store.insert(crate::mob::new_mob(
                crate::mob::MobKind::Zombie,
                Vec3::new(x, 64.3, 0.5),
                &mut crate::Rng::new(1),
            ));
            let fall = Vec3::new(0.0, -0.9, 0.0);
            store.set_vel(key, fall);
            move_entity_with_step(&mut store, key, fall, &world, 0.6);
            store.vel(key).unwrap().y
        };
        // A third of the tick's way was left, so a third of the gravity and drag counts.
        let back = (0.9 + 0.08 / 3.0) * (1.0 - 0.02 / 3.0);
        assert!((drop(0.5) - back).abs() < 1e-7, "{}", drop(0.5));
        // The bed is lower: 0.7375 of the 0.9 were fallen.
        let part = 0.7375 / 0.9;
        let back = (0.9 + 0.08 * part) * (1.0 - 0.02 * part) * 0.75;
        assert!((drop(5.5) - back).abs() < 1e-7, "{}", drop(5.5));
        assert_eq!(drop(9.5), 0.0);
    }

    #[test]
    fn what_went_over_an_edge_still_counts_as_standing_on_it() {
        let mut world = TestWorld::flat(0);
        let ice = ferrite_data::blocks::default_state("ice").unwrap();
        world.blocks.insert((0, 63, 0), ice);
        let feet = Vec3::new(1.2, 64.0, 0.5);
        let bounds = AABB::new(1.075, 64.0, 0.375, 1.325, 64.25, 0.625);
        let on = |moved| carrying_pos(&world, bounds, feet, moved, BELOW);
        assert_eq!(on(Vec3::new(0.3, 0.0, 0.0)), (0, 63, 0));
        assert_eq!(on(Vec3::ZERO), (1, 63, 0));
    }
}
