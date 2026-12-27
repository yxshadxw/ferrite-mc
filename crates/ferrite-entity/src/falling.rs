//! Falling blocks (vanilla `FallingBlockEntity`): a gravity block state falls as an entity and
//! is placed back where it lands.
//!
//! Physics follow `FallingBlockEntity.tick`: gravity `0.04` per tick, air drag `0.98`, and the
//! block is placed in the entity's block position once it rests on a block, provided that
//! position can be replaced (`BlockState.canBeReplaced`). A block entity, when the state has
//! one, is not preserved yet.

use crate::physics::{self, BlockGetter};
use crate::store::{EntityData, EntityRecord, EntityStore, Flags};
use crate::{EntityKey, allocate_id, random_uuid};
use ferrite_math::Vec3;
use std::sync::OnceLock;

const GRAVITY: f64 = 0.04;
const AIR_DRAG: f64 = 0.98;
/// Vanilla `FallingBlockEntity` dimensions.
pub const WIDTH: f64 = 0.98;
pub const HEIGHT: f64 = 0.98;

/// Entity type id of `minecraft:falling_block`.
pub fn falling_type() -> u16 {
    static KIND: OnceLock<u16> = OnceLock::new();
    *KIND.get_or_init(|| {
        ferrite_data::entity_props::by_name("falling_block")
            .expect("vanilla has a falling_block entity type")
            .id
    })
}

/// A falling block entity (vanilla `FallingBlockEntity.fall`).
pub fn new_falling(pos: Vec3, state: u16) -> EntityRecord {
    use ferrite_protocol::packets::play::MetaValue;
    let mut data = EntityData::new(allocate_id(), random_uuid(), falling_type(), WIDTH, HEIGHT);
    data.block_state = Some(state);
    // Vanilla `FallingBlockEntity.getAddEntityPacket` sends `Block.getId(blockState)` as the
    // spawn data; without it the client renders the block as state 0 (air) and the falling
    // sand is invisible.
    data.spawn_data = i32::from(state);
    let start_pos = ferrite_protocol::types::BlockPos::new(
        pos.x.floor() as i32,
        pos.y.floor() as i32,
        pos.z.floor() as i32,
    )
    .pack();
    data.metadata.define(
        crate::metadata::falling_block::START_POS,
        MetaValue::BlockPos(0),
    );
    data.metadata.set(
        crate::metadata::falling_block::START_POS,
        MetaValue::BlockPos(start_pos),
    );
    data.metadata.clear_dirty();
    EntityRecord {
        pos,
        vel: Vec3::default(),
        flags: Flags::default(),
        data,
    }
}

/// A falling block that landed on a replaceable cell this tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FallingLanded {
    pub pos: Vec3,
    pub state: u16,
    pub fall_distance: f32,
}

/// Blocks a falling block lands on and edits.
pub trait FallingWorld: BlockGetter {
    fn set_block(&mut self, x: i32, y: i32, z: i32, state: u16);
}

/// Ticks every falling block in the store (vanilla `FallingBlockEntity.tick`).
pub fn tick_falling_blocks(
    store: &mut EntityStore,
    world: &mut impl FallingWorld,
    min_y: i32,
    max_y: i32,
) {
    let mut landed = Vec::new();
    tick_falling_blocks_into(store, world, min_y, max_y, &mut landed);
}

/// Ticks every falling block in the store and appends any landings to `landed`.
pub fn tick_falling_blocks_into(
    store: &mut EntityStore,
    world: &mut impl FallingWorld,
    min_y: i32,
    max_y: i32,
    landed: &mut Vec<FallingLanded>,
) {
    landed.clear();
    if !store.has_falling() {
        return;
    }
    let kind = falling_type();
    // Visit only the entities carrying a falling block state. The old dense scan paid for
    // every mob, item and projectile in the region on every tick even with one falling block.
    // `tick_falling` only sets flags and updates positions, so the list stays valid for the
    // whole pass (nothing is removed until the later sweep).
    let count = store.falling_keys().len();
    for index in 0..count {
        let key = store.falling_keys()[index];
        let Some(dense) = store.dense(key) else {
            continue;
        };
        let data = store.data_at(dense);
        if data.kind != kind || store.flags_at(dense).has(Flags::REMOVED) {
            continue;
        }
        if let Some(hit) = tick_falling(store, key, world, min_y, max_y) {
            landed.push(hit);
        }
    }
}

fn is_powder(state: u16) -> bool {
    ferrite_data::blocks::state(state).is_some_and(|(name, _)| name.ends_with("_concrete_powder"))
}

fn holds_water(state: u16) -> bool {
    ferrite_fluid::fluid_state(u32::from(state)).kind == ferrite_fluid::FluidKind::Water
}

fn replaceable(state: u16) -> bool {
    usize::from(state) < ferrite_data::blocks::STATE_COUNT
        && ferrite_data::block_props::get(state).replaceable
}

fn tick_falling(
    store: &mut EntityStore,
    key: EntityKey,
    world: &mut impl FallingWorld,
    min_y: i32,
    max_y: i32,
) -> Option<FallingLanded> {
    let (state, tick_count) = {
        let data = store.data_mut(key).unwrap();
        data.tick_count += 1;
        (data.block_state.unwrap(), data.tick_count)
    };
    let before = store.pos(key).unwrap_or_default();
    let mut vel = store.vel(key).unwrap_or_default();
    // A resting falling block whose own cell is a full collision shape is wedged inside a
    // block: gravity cannot move it and the block cannot be replaced for landing. Reproduce
    // `move_entity`'s result directly instead of running the collision search every tick.
    let flags_before = store.flags(key).unwrap_or_default();
    if flags_before.has(Flags::ON_GROUND) && vel.x == 0.0 && vel.y == 0.0 && vel.z == 0.0 {
        let bx = before.x.floor() as i32;
        let by = before.y.floor() as i32;
        let bz = before.z.floor() as i32;
        if world.block_state(bx, by, bz).is_some_and(|state| {
            usize::from(state) < ferrite_data::blocks::STATE_COUNT
                && ferrite_data::block_props::get(state).full_collision
        }) {
            if let Some(flags) = store.flags_mut(key) {
                flags.set(Flags::ON_GROUND, true);
                flags.set(Flags::VERTICAL_COLLISION, true);
                flags.set(Flags::HORIZONTAL_COLLISION, false);
            }
            if tick_count > 600 {
                store.flags_mut(key).unwrap().set(Flags::REMOVED, true);
            }
            return None;
        }
        // Resting exactly on the top face of a full block, in a cell that is neither solid nor
        // replaceable (rail, carpet, dripleaf): the downward move is clipped to nothing and the
        // landing check cannot pass, so the block just sits there until the 600-tick cleanup.
        if before.y == f64::from(by)
            && world.block_state(bx, by, bz).is_some_and(|state| {
                usize::from(state) < ferrite_data::blocks::STATE_COUNT
                    && !ferrite_data::block_props::get(state).replaceable
            })
            && world.block_state(bx, by - 1, bz).is_some_and(|state| {
                usize::from(state) < ferrite_data::blocks::STATE_COUNT
                    && ferrite_data::block_props::get(state).full_collision
            })
        {
            if let Some(flags) = store.flags_mut(key) {
                flags.set(Flags::ON_GROUND, true);
                flags.set(Flags::VERTICAL_COLLISION, true);
                flags.set(Flags::HORIZONTAL_COLLISION, false);
            }
            if by < min_y || by > max_y || tick_count > 600 {
                store.flags_mut(key).unwrap().set(Flags::REMOVED, true);
            }
            return None;
        }
    }
    // `applyGravity` then `move(MoverType.SELF, delta)`.
    vel.y -= store.gravity(key, GRAVITY);
    store.set_vel(key, vel);
    physics::move_entity(store, key, vel, world);
    let mut vel = store.vel(key).unwrap_or_default();
    // Concrete powder that reaches water counts as landed: its own cell holds water, or, when
    // it moves faster than one block a tick, the first water on the way
    // (`ClipContext.Fluid.SOURCE_ONLY`) is where it stops.
    let mut in_water = false;
    if is_powder(state) {
        let fluid_at = |p: Vec3| {
            world
                .block_state(p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32)
                .is_some_and(holds_water)
        };
        let now = store.pos(key).unwrap_or_default();
        in_water = fluid_at(now);
        if !in_water && vel.x * vel.x + vel.y * vel.y + vel.z * vel.z > 1.0 {
            for step in 1..=16 {
                let t = f64::from(step) / 16.0;
                let at = Vec3::new(
                    before.x + (now.x - before.x) * t,
                    before.y + (now.y - before.y) * t,
                    before.z + (now.z - before.z) * t,
                );
                if fluid_at(at) {
                    store.set_pos(key, at);
                    in_water = true;
                    break;
                }
            }
        }
    }
    vel = Vec3::new(vel.x * AIR_DRAG, vel.y * AIR_DRAG, vel.z * AIR_DRAG);
    store.set_vel(key, vel);
    let pos = store.pos(key).unwrap_or_default();
    let (x, y, z) = (
        pos.x.floor() as i32,
        pos.y.floor() as i32,
        pos.z.floor() as i32,
    );
    let flags = store.flags(key).unwrap_or_default();
    let landed = flags.has(Flags::ON_GROUND) || flags.has(Flags::HORIZONTAL_COLLISION) || in_water;
    if landed && tick_count > 1 && world.block_state(x, y, z).is_some_and(replaceable) {
        // Vanilla: `level.setBlock(blockPosition(), blockState, 3)` then `discard()`.
        world.set_block(x, y, z, state);
        let start_y = store
            .data(key)
            .and_then(|d| d.metadata.get(crate::metadata::falling_block::START_POS))
            .and_then(|v| match v {
                ferrite_protocol::packets::play::MetaValue::BlockPos(p) => {
                    Some(f64::from(ferrite_protocol::types::BlockPos::unpack(*p).y))
                }
                _ => None,
            })
            .unwrap_or(pos.y);
        let fall_distance = (start_y - pos.y).max(0.0) as f32;
        store.flags_mut(key).unwrap().set(Flags::REMOVED, true);
        return Some(FallingLanded {
            pos,
            state,
            fall_distance,
        });
    }
    if y < min_y || y > max_y || tick_count > 600 {
        store.flags_mut(key).unwrap().set(Flags::REMOVED, true);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct Grid {
        floor: i32,
        placed: HashMap<(i32, i32, i32), u16>,
    }

    impl BlockGetter for Grid {
        fn block_state(&self, x: i32, y: i32, z: i32) -> Option<u16> {
            if let Some(state) = self.placed.get(&(x, y, z)) {
                return Some(*state);
            }
            let name = if y < self.floor { "stone" } else { "air" };
            ferrite_data::blocks::default_state(name)
        }
    }

    impl FallingWorld for Grid {
        fn set_block(&mut self, x: i32, y: i32, z: i32, state: u16) {
            self.placed.insert((x, y, z), state);
        }
    }

    fn sand() -> u16 {
        ferrite_data::blocks::default_state("sand").unwrap()
    }

    #[test]
    fn spawn_data_carries_the_block_state_so_the_client_renders_it() {
        let record = new_falling(Vec3::new(0.5, 70.0, 0.5), sand());
        assert_eq!(record.data.spawn_data, i32::from(sand()));
    }

    #[test]
    fn falls_under_gravity_and_places_its_block_on_the_floor() {
        let mut store = EntityStore::default();
        let record = new_falling(Vec3::new(0.5, 70.0, 0.5), sand());
        let key = store.insert(record);
        assert_eq!(store.data(key).unwrap().block_state, Some(sand()));
        let mut world = Grid {
            floor: 64,
            placed: HashMap::new(),
        };
        for _ in 0..200 {
            tick_falling_blocks(&mut store, &mut world, -64, 320);
        }
        assert_eq!(world.placed.get(&(0, 64, 0)), Some(&sand()));
        assert!(store.flags(key).unwrap().has(Flags::REMOVED));
        assert!(store.pos(key).is_some());
    }

    #[test]
    fn concrete_powder_lands_in_water_before_reaching_the_floor() {
        let powder = ferrite_data::blocks::default_state("white_concrete_powder").unwrap();
        let water = ferrite_data::blocks::default_state("water").unwrap();
        let mut store = EntityStore::default();
        let key = store.insert(new_falling(Vec3::new(0.5, 80.0, 0.5), powder));
        // Ten blocks of water over a floor at 40: vanilla places the powder at the water's
        // surface rather than letting it sink to the bottom.
        let mut world = Grid {
            floor: 40,
            placed: (60..70).map(|y| ((0, y, 0), water)).collect(),
        };
        for _ in 0..200 {
            tick_falling_blocks(&mut store, &mut world, -64, 320);
        }
        assert!(store.flags(key).unwrap().has(Flags::REMOVED));
        let at = world
            .placed
            .iter()
            .find(|(_, state)| **state == powder)
            .map(|(pos, _)| *pos)
            .expect("the powder was placed");
        assert!(at.1 >= 60, "placed at the surface, not the floor: {at:?}");
    }

    #[test]
    fn a_block_resting_in_a_rail_cell_stays_put_until_the_cleanup_tick() {
        let rail = ferrite_data::blocks::default_state("rail").unwrap();
        let mut store = EntityStore::default();
        let key = store.insert(new_falling(Vec3::new(0.5, 64.0, 0.5), sand()));
        let mut world = Grid {
            floor: 64,
            placed: HashMap::from([((0, 64, 0), rail)]),
        };
        for _ in 0..50 {
            tick_falling_blocks(&mut store, &mut world, -64, 320);
        }
        let flags = store.flags(key).unwrap();
        assert!(flags.has(Flags::ON_GROUND) && flags.has(Flags::VERTICAL_COLLISION));
        assert!(!flags.has(Flags::REMOVED));
        assert_eq!(store.pos(key).unwrap().y, 64.0);
        assert_eq!(world.placed.get(&(0, 64, 0)), Some(&rail));
        for _ in 0..560 {
            tick_falling_blocks(&mut store, &mut world, -64, 320);
        }
        assert!(store.flags(key).unwrap().has(Flags::REMOVED));
        assert_eq!(world.placed.get(&(0, 64, 0)), Some(&rail));
    }

    #[test]
    fn an_entity_in_the_way_keeps_the_block_from_landing() {
        let mut store = EntityStore::default();
        store.insert(new_falling(Vec3::new(0.5, 70.0, 0.5), sand()));
        let mut world = Grid {
            floor: 64,
            placed: HashMap::from([(
                (0, 64, 0),
                ferrite_data::blocks::default_state("stone").unwrap(),
            )]),
        };
        for _ in 0..200 {
            tick_falling_blocks(&mut store, &mut world, -64, 320);
        }
        // The block at 64 is solid, so the sand lands on 65 instead of replacing it.
        assert_eq!(world.placed.get(&(0, 65, 0)), Some(&sand()));
    }
}
