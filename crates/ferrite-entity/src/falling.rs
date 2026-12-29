//! Falling blocks (vanilla `FallingBlockEntity`): a gravity block state falls as an entity and
//! is placed back where it lands.
//!
//! Physics follow `FallingBlockEntity.tick`: gravity `0.04` per tick, air drag `0.98`. Once the
//! entity rests on something the block is placed in its cell when that can be replaced and the
//! block survives there; otherwise it breaks and drops itself.

use crate::physics::{self, BlockGetter};
use crate::store::{EntityData, EntityRecord, EntityStore, Flags};
use crate::{EntityKey, Rng, allocate_id, random_uuid};
use ferrite_math::{AABB, Vec3};
use std::sync::OnceLock;

const GRAVITY: f64 = 0.04;
const AIR_DRAG: f64 = 0.98_f32 as f64;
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

/// What a falling block keeps besides its state.
#[derive(Debug, Clone, PartialEq)]
pub struct Falling {
    pub time: i32,
    /// How far it fell so far.
    pub fell: f64,
    /// Whether it turns into an item when it cannot be placed.
    pub drop_item: bool,
    /// Whether it breaks wherever it lands (`disableDrop`).
    pub cancel_drop: bool,
    /// Whether it hurts what it lands on.
    pub hurts: bool,
    /// The damage for each block it fell, and the most it does.
    pub damage: f32,
    pub most: i32,
}

impl Falling {
    pub fn of(state: u16) -> Self {
        let name = ferrite_data::blocks::state(state).map_or("", |(name, _)| name);
        let anvil = is_anvil(state);
        Self {
            time: 0,
            fell: 0.0,
            drop_item: true,
            cancel_drop: matches!(
                name,
                "minecraft:suspicious_sand" | "minecraft:suspicious_gravel"
            ),
            hurts: anvil,
            damage: if anvil { 2.0 } else { 0.0 },
            most: 40,
        }
    }
}

fn is_anvil(state: u16) -> bool {
    ferrite_data::blocks::state(state).is_some_and(|(name, _)| {
        matches!(
            name,
            "minecraft:anvil" | "minecraft:chipped_anvil" | "minecraft:damaged_anvil"
        )
    })
}

/// `AnvilBlock.damage`: the next worse anvil, or `None` when there is none.
fn worn_anvil(state: u16) -> Option<u16> {
    let (name, properties) = ferrite_data::blocks::state(state)?;
    let next = match name {
        "minecraft:anvil" => "chipped_anvil",
        "minecraft:chipped_anvil" => "damaged_anvil",
        _ => return None,
    };
    ferrite_data::blocks::state_id(next, properties)
}

/// A falling block entity (vanilla `FallingBlockEntity.fall`).
pub fn new_falling(pos: Vec3, state: u16) -> EntityRecord {
    use ferrite_protocol::packets::play::MetaValue;
    let mut data = EntityData::new(allocate_id(), random_uuid(), falling_type(), WIDTH, HEIGHT);
    data.block_state = Some(state);
    data.falling = Some(Box::new(Falling::of(state)));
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

/// What a falling block did this tick, for the world around it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FallingEvent {
    /// It came down on what is in `bounds`.
    Hurt {
        state: u16,
        bounds: AABB,
        damage: f32,
    },
    Placed {
        cell: [i32; 3],
        /// What was there.
        before: u16,
        state: u16,
        silent: bool,
    },
    /// It is gone: broken on what it landed on, or lost on the way (`cell` is `None`).
    Broke {
        cell: Option<[i32; 3]>,
        pos: Vec3,
        state: u16,
        item: bool,
        silent: bool,
    },
}

/// Blocks a falling block lands on and edits.
pub trait FallingWorld: BlockGetter {
    fn set_block(&mut self, x: i32, y: i32, z: i32, state: u16);

    /// `BlockState.canSurvive`.
    fn survives(&self, _state: u16, _at: [i32; 3]) -> bool {
        true
    }
}

/// How a level treats falling blocks.
#[derive(Debug, Clone, Copy)]
pub struct FallingRules {
    /// The lowest and the highest cell.
    pub min_y: i32,
    pub max_y: i32,
    /// The `entity_drops` rule.
    pub drops: bool,
}

/// Ticks every falling block in the store (vanilla `FallingBlockEntity.tick`) and tells what
/// they did, in order.
pub fn tick_falling_blocks(
    store: &mut EntityStore,
    world: &mut impl FallingWorld,
    rules: FallingRules,
    rng: &mut Rng,
) -> Vec<FallingEvent> {
    let mut events = Vec::new();
    if !store.has_falling() {
        return events;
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
        tick_falling(store, key, world, rules, rng, &mut events);
    }
    events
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

/// `BlockState.canBeReplaced` by a block that comes from above.
fn gives_way(state: u16) -> bool {
    replaceable(state)
        && ferrite_data::blocks::state(state).is_some_and(|(name, properties)| {
            name != "minecraft:snow" || properties.contains(&("layers", "1"))
        })
}

fn tick_falling(
    store: &mut EntityStore,
    key: EntityKey,
    world: &mut impl FallingWorld,
    rules: FallingRules,
    rng: &mut Rng,
    events: &mut Vec<FallingEvent>,
) {
    let (mut state, mut falling) = {
        let data = store.data_mut(key).unwrap();
        data.tick_count += 1;
        let state = data.block_state.unwrap();
        let falling = (data.falling.take()).unwrap_or_else(|| Box::new(Falling::of(state)));
        (state, falling)
    };
    let silent = (store.flags(key)).is_some_and(|flags| flags.has(Flags::SILENT));
    if ferrite_data::block_props::get(state).is_air {
        store.flags_mut(key).unwrap().set(Flags::REMOVED, true);
        return;
    }
    falling.time += 1;
    let before = store.pos(key).unwrap_or_default();
    let mut vel = store.vel(key).unwrap_or_default();
    // `applyGravity` then `move(MoverType.SELF, delta)`.
    vel.y -= store.gravity(key, GRAVITY);
    store.set_vel(key, vel);
    physics::move_entity(store, key, vel, world);
    physics::touch_blocks(store, key, before, world);
    let vel = store.vel(key).unwrap_or_default();
    let moved = store.pos(key).unwrap_or_default().y - before.y;
    if moved < 0.0 {
        falling.fell -= moved;
    }
    let grounded = (store.flags(key)).is_some_and(|flags| flags.has(Flags::ON_GROUND));
    if grounded {
        if falling.fell > 0.0 && falling.hurts {
            // `causeFallDamage`
            let blocks = (falling.fell - 1.0).ceil();
            if blocks >= 0.0 {
                let damage = (blocks as f32 * falling.damage)
                    .floor()
                    .min(falling.most as f32);
                if damage > 0.0
                    && let Some(bounds) = store.bbox(key)
                {
                    events.push(FallingEvent::Hurt {
                        state,
                        bounds,
                        damage,
                    });
                }
                if is_anvil(state) && damage > 0.0 && rng.next_f32() < 0.05 + blocks as f32 * 0.05 {
                    match worn_anvil(state) {
                        Some(worn) => state = worn,
                        None => falling.cancel_drop = true,
                    }
                }
            }
        }
        falling.fell = 0.0;
    }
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
    let pos = store.pos(key).unwrap_or_default();
    let cell = [
        pos.x.floor() as i32,
        pos.y.floor() as i32,
        pos.z.floor() as i32,
    ];
    let mut vel = vel;
    let mut gone = false;
    let drops = falling.drop_item && rules.drops;
    if !grounded && !in_water {
        let outside = cell[1] <= rules.min_y || cell[1] > rules.max_y;
        if falling.time > 100 && outside || falling.time > 600 {
            gone = true;
            if drops {
                events.push(FallingEvent::Broke {
                    cell: None,
                    pos,
                    state,
                    item: true,
                    silent,
                });
            }
        }
    } else {
        let [x, y, z] = cell;
        let here = world.block_state(x, y, z);
        vel = Vec3::new(vel.x * 0.7, vel.y * -0.5, vel.z * 0.7);
        if let Some(here) = here.filter(|&here| !physics::is_moving(Some(here))) {
            gone = true;
            let hangs = !in_water && world.block_state(x, y - 1, z).is_some_and(replaceable);
            if falling.cancel_drop {
                events.push(FallingEvent::Broke {
                    cell: Some(cell),
                    pos,
                    state,
                    item: false,
                    silent,
                });
            } else if gives_way(here) && !hangs && world.survives(state, cell) {
                if ferrite_fluid::fluid_state(u32::from(here)).source
                    && holds_water(here)
                    && let Some((name, properties)) = ferrite_data::blocks::state(state)
                    && properties.contains(&("waterlogged", "false"))
                {
                    let wet: Vec<_> = (properties.iter())
                        .map(|&(key, value)| match key {
                            "waterlogged" => (key, "true"),
                            _ => (key, value),
                        })
                        .collect();
                    state = ferrite_data::blocks::state_id(name, &wet).unwrap_or(state);
                }
                world.set_block(x, y, z, state);
                events.push(FallingEvent::Placed {
                    cell,
                    before: here,
                    state,
                    silent,
                });
            } else if drops {
                events.push(FallingEvent::Broke {
                    cell: Some(cell),
                    pos,
                    state,
                    item: true,
                    silent,
                });
            }
        }
    }
    store.set_vel(
        key,
        Vec3::new(vel.x * AIR_DRAG, vel.y * AIR_DRAG, vel.z * AIR_DRAG),
    );
    if gone {
        store.flags_mut(key).unwrap().set(Flags::REMOVED, true);
    }
    let data = store.data_mut(key).unwrap();
    data.block_state = Some(state);
    data.falling = Some(falling);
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

    fn tick(store: &mut EntityStore, world: &mut Grid) -> Vec<FallingEvent> {
        let rules = FallingRules {
            min_y: -64,
            max_y: 319,
            drops: true,
        };
        tick_falling_blocks(store, world, rules, &mut Rng::new(1))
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
            tick(&mut store, &mut world);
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
            tick(&mut store, &mut world);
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
    fn a_block_that_cannot_be_placed_breaks_at_once() {
        let id = |name| ferrite_data::blocks::default_state(name).unwrap();
        // On a rail it drops itself; suspicious sand breaks even where it could stay.
        for (cell, state, item) in [
            ("rail", id("sand"), true),
            ("air", id("suspicious_sand"), false),
        ] {
            let mut store = EntityStore::default();
            let key = store.insert(new_falling(Vec3::new(0.5, 64.5, 0.5), state));
            let mut world = Grid {
                floor: 64,
                placed: HashMap::from([((0, 64, 0), id(cell))]),
            };
            let events: Vec<_> = (0..20).flat_map(|_| tick(&mut store, &mut world)).collect();
            assert!(store.flags(key).unwrap().has(Flags::REMOVED));
            assert_eq!(world.placed.get(&(0, 64, 0)), Some(&id(cell)));
            let [
                FallingEvent::Broke {
                    cell, item: drops, ..
                },
            ] = events[..]
            else {
                panic!("{events:?}");
            };
            assert_eq!((cell, drops), (Some([0, 64, 0]), item));
        }
    }

    #[test]
    fn an_anvil_hurts_by_how_far_it_fell_and_wears_out() {
        let id = |name| ferrite_data::blocks::default_state(name).unwrap();
        let mut store = EntityStore::default();
        store.insert(new_falling(Vec3::new(0.5, 94.0, 0.5), id("anvil")));
        let mut world = Grid {
            floor: 64,
            placed: HashMap::new(),
        };
        let events: Vec<_> = (0..200)
            .flat_map(|_| tick(&mut store, &mut world))
            .collect();
        // Thirty blocks: 29 of them count, for two each, but no more than forty in all.
        assert!(matches!(
            events[0],
            FallingEvent::Hurt { damage: 40.0, state, .. } if state == id("anvil")
        ));
        assert!(matches!(
            events[1],
            FallingEvent::Placed { state, .. } if state == id("chipped_anvil")
        ));
        assert_eq!(worn_anvil(id("damaged_anvil")), None);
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
            tick(&mut store, &mut world);
        }
        // The block at 64 is solid, so the sand lands on 65 instead of replacing it.
        assert_eq!(world.placed.get(&(0, 65, 0)), Some(&sand()));
    }
}
