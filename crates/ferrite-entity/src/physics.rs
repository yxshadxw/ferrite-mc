//! Entity movement against block collision shapes (vanilla `Entity.move` for simple entities).

use crate::game_event;
use crate::store::{EntityStore, Flags};
use crate::{EntityKey, rng::Rng};
use ferrite_data::block_props::{self, FluidKind};
use ferrite_math::{AABB, EPSILON, Vec3, collide_with_step};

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
}

fn state_props(state: Option<u16>) -> Option<&'static block_props::BlockProps> {
    state
        .filter(|s| usize::from(*s) < ferrite_data::blocks::STATE_COUNT)
        .map(block_props::get)
}

const FULL: [[f64; 6]; 1] = [[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]];

pub(crate) fn shape(state: Option<u16>) -> &'static [[f64; 6]] {
    match state.filter(|s| usize::from(*s) < ferrite_data::blocks::STATE_COUNT) {
        Some(state) => block_props::collision_shape(state),
        None => &FULL,
    }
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
    let lo = |v: f64| (v - EPSILON).floor() as i32;
    let hi = |v: f64| (v + EPSILON).floor() as i32;
    for x in lo(area.min.x)..=hi(area.max.x) {
        for z in lo(area.min.z)..=hi(area.max.z) {
            for y in lo(area.min.y) - 1..=hi(area.max.y) {
                let state = blocks.block_state(x, y, z);
                if state == Some(0) {
                    continue;
                }
                let boxes = shape(state);
                if boxes.is_empty() {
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
}

/// Whether `area` overlaps no block collision box (vanilla `noCollision`), without heap
/// allocation — exits on the first intersecting collision box.
pub fn no_collision(blocks: &impl BlockGetter, area: AABB) -> bool {
    let lo = |v: f64| (v - EPSILON).floor() as i32;
    let hi = |v: f64| (v + EPSILON).floor() as i32;
    for x in lo(area.min.x)..=hi(area.max.x) {
        for z in lo(area.min.z)..=hi(area.max.z) {
            for y in lo(area.min.y) - 1..=hi(area.max.y) {
                let state = blocks.block_state(x, y, z);
                if state == Some(0) {
                    continue;
                }
                let boxes = shape(state);
                if boxes.is_empty() {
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
    true
}

/// Vanilla `Mth.equal`.
fn mth_equal(a: f64, b: f64) -> bool {
    (b - a).abs() < f64::from(1.0E-5_f32)
}

fn block_pos(v: Vec3) -> (i32, i32, i32) {
    (v.x.floor() as i32, v.y.floor() as i32, v.z.floor() as i32)
}

/// Vanilla `getOnPos(offset)` without a supporting-block search: the block `offset` below the
/// feet.
pub fn on_pos(pos: Vec3, offset: f64) -> (i32, i32, i32) {
    block_pos(Vec3::new(pos.x, pos.y - offset, pos.z))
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
pub fn fluid_heights(blocks: &impl BlockGetter, area: AABB) -> (f64, f64) {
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
    let (x0, y0, z0) = block_pos(area.min);
    let (x1, y1, z1) = block_pos(area.max);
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
                let top = f64::from(y) + if full { 1.0 } else { f64::from(amount) / 9.0 };
                if top >= area.min.y {
                    water_height = water_height.max(top - area.min.y);
                }
            }
            if let Some((y, amount, full)) = lava_top {
                let top = f64::from(y) + if full { 1.0 } else { f64::from(amount) / 9.0 };
                if top >= area.min.y {
                    lava_height = lava_height.max(top - area.min.y);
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

/// Horizontal flow direction pushed onto an entity intersecting flowing water (or lava),
/// matching vanilla `FlowingFluid.getFlow` averaged across overlapping fluid cells.
pub fn fluid_push(blocks: &impl BlockGetter, area: AABB, lava: bool) -> Vec3 {
    let fluid_level = |x: i32, y: i32, z: i32| -> Option<f64> {
        let state = blocks.block_state(x, y, z)?;
        if state == 0 {
            return None;
        }
        let (kind, amount, _) = state_props(Some(state))?.fluid?;
        let matches = match kind {
            FluidKind::Water | FluidKind::FlowingWater => !lava,
            FluidKind::Lava | FluidKind::FlowingLava => lava,
            FluidKind::Other(_) => false,
        };
        if !matches {
            return None;
        }
        let above_same = blocks
            .block_state(x, y + 1, z)
            .and_then(|s| state_props(Some(s)))
            .and_then(|p| p.fluid)
            .is_some_and(|(k, _, _)| match k {
                FluidKind::Water | FluidKind::FlowingWater => !lava,
                FluidKind::Lava | FluidKind::FlowingLava => lava,
                FluidKind::Other(_) => false,
            });
        Some(if above_same {
            1.0
        } else {
            f64::from(amount) / 9.0
        })
    };
    let mut sum_x = 0.0;
    let mut sum_z = 0.0;
    let (x0, y0, z0) = block_pos(area.min);
    let (x1, y1, z1) = block_pos(area.max);
    for x in x0..=x1 {
        for z in z0..=z1 {
            for y in y0..=y1 {
                let Some(my_h) = fluid_level(x, y, z) else {
                    continue;
                };
                for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let (nx, nz) = (x + dx, z + dz);
                    if let Some(nb_h) = fluid_level(nx, y, nz) {
                        let diff = my_h - nb_h;
                        if diff != 0.0 {
                            sum_x += f64::from(dx) * diff;
                            sum_z += f64::from(dz) * diff;
                        }
                    } else if blocks
                        .block_state(nx, y, nz)
                        .is_none_or(|s| !ferrite_data::block_props::get(s).blocks_motion)
                        && let Some(below_h) = fluid_level(nx, y - 1, nz)
                    {
                        let diff = my_h - (below_h - 1.0);
                        sum_x += f64::from(dx) * diff;
                        sum_z += f64::from(dz) * diff;
                    }
                }
            }
        }
    }
    let len = sum_x.hypot(sum_z);
    if len > 1e-6 {
        Vec3::new(sum_x / len, 0.0, sum_z / len)
    } else {
        Vec3::ZERO
    }
}

/// How much of its fall speed an entity keeps when it lands at `pos`
/// (`Block.updateEntityMovementAfterFallOn` of the block 0.2 below the feet): a slime block
/// rebounds it (`SlimeBlock.bounceUp`, 1.0 for a living entity and 0.8 otherwise), a bed at
/// 0.66 of that (`BedBlock.bounceUp`), anything else absorbs it.
pub fn landing_restitution(blocks: &impl BlockGetter, pos: Vec3, living: bool) -> f64 {
    let (x, y, z) = on_pos(pos, 0.2);
    let Some(state) = blocks.block_state(x, y, z) else {
        return 0.0;
    };
    if state == 0 {
        return 0.0;
    }
    // O(1) lookup table (0 = normal, 1 = slime_block, 2 = *_bed) avoids string lookups on every
    // grounded mob on every tick.
    static BOUNCE_TABLE: std::sync::OnceLock<Box<[u8]>> = std::sync::OnceLock::new();
    let table = BOUNCE_TABLE.get_or_init(|| {
        let mut t = vec![0u8; ferrite_data::blocks::STATE_COUNT];
        for (id, slot) in t.iter_mut().enumerate() {
            if let Some((name, _)) = ferrite_data::blocks::state(id as u16) {
                if name == "minecraft:slime_block" {
                    *slot = 1;
                } else if name.ends_with("_bed") {
                    *slot = 2;
                }
            }
        }
        t.into_boxed_slice()
    });
    match table.get(usize::from(state)).copied().unwrap_or(0) {
        1 => {
            if living {
                1.0
            } else {
                0.8
            }
        }
        2 => {
            if living {
                0.66
            } else {
                0.66 * 0.8
            }
        }
        _ => 0.0,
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
            // `Block.updateEntityMovementAfterFallOn`: stop, except on a bouncy block.
            let living = store.data_slice()[dense].mob.is_some();
            let restitution = if delta.y < 0.0 {
                landing_restitution(blocks, pos, living)
            } else {
                0.0
            };
            vel.y = if restitution > 0.0 {
                -delta.y * restitution
            } else {
                0.0
            };
        }
    }
    if vel.x != 0.0 || vel.z != 0.0 {
        let here = speed_factor(blocks, block_pos(pos));
        let factor = if here == 1.0 {
            speed_factor(blocks, on_pos(pos, 0.999_999))
        } else {
            here
        };
        vel.x *= factor;
        vel.z *= factor;
    }
    store.set_vel_at(dense, vel);
    store.set_flags_at(dense, flags);
}

/// Moves an entity by `delta` with zero step-up.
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
        assert!((lava_depth - 8.0 / 9.0).abs() < 1e-12, "{lava_depth}");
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
        let at = |x: f64| Vec3::new(x, 64.0, 0.5);
        assert_eq!(landing_restitution(&world, at(0.5), true), 1.0);
        assert_eq!(landing_restitution(&world, at(0.5), false), 0.8);
        assert!((landing_restitution(&world, at(5.5), true) - 0.66).abs() < 1e-9);
        assert_eq!(landing_restitution(&world, at(9.5), true), 0.0);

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
        assert!((drop(0.5) - 0.9).abs() < 1e-9);
        assert!((drop(5.5) - 0.594).abs() < 1e-9);
        assert_eq!(drop(9.5), 0.0);
    }
}
