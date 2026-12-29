//! How sculk spreads (vanilla 26.3 `SculkSpreader`, `SculkBlock`, `SculkVeinBlock`): the patches
//! of world generation and the charges a catalyst lets loose follow the same rules with other
//! numbers.

use super::{
    MF_DIRECTIONS, UP, WorldgenRandom, cached_state, flag_bit, is_full_water, is_sculk,
    is_sculk_vein, is_water_source, relative, set_property, state_flags, state_is_air,
    tag_state_bitmap,
};
use ferrite_data::block_props::FluidKind;

/// The numbers of a spreader.
#[derive(Debug, Clone, Copy)]
pub(in crate::game) struct Rules {
    world_generation: bool,
    /// The tag of the blocks that turn into sculk.
    replaceable: &'static str,
    growth_cost: i32,
    no_growth_radius: i32,
    /// One draw in this many costs a charge.
    charge_decay: i32,
    additional_decay: i32,
}

/// `SculkSpreader.createWorldGenSpreader`.
pub(in crate::game) const WORLD_GENERATION: Rules = Rules {
    world_generation: true,
    replaceable: "minecraft:sculk_replaceable_world_gen",
    growth_cost: 50,
    no_growth_radius: 1,
    charge_decay: 5,
    additional_decay: 10,
};

/// `SculkSpreader.createLevelSpreader`.
pub(in crate::game) const LEVEL: Rules = Rules {
    world_generation: false,
    replaceable: "minecraft:sculk_replaceable",
    growth_cost: 10,
    no_growth_radius: 4,
    charge_decay: 10,
    additional_decay: 5,
};

/// The blocks sculk spreads over.
pub(in crate::game) trait SculkWorld {
    const RULES: Rules;
    /// The block at `pos`, air where there is none.
    fn at(&self, pos: [i32; 3]) -> u16;
    fn put(&mut self, pos: [i32; 3], state: u16);
    /// `level.playSound` at a block.
    fn sound(&mut self, _pos: [i32; 3], _name: &str) {}
    /// A block whose neighbours world generation looks at again.
    fn mark(&self, _pos: [i32; 3]) {}
}

/// `RandomSource.nextInt(bound)`.
pub(in crate::game) trait Dice {
    fn below(&mut self, bound: i32) -> i32;
}

impl Dice for WorldgenRandom {
    fn below(&mut self, bound: i32) -> i32 {
        self.next_i32_bound(bound)
    }
}

impl Dice for ferrite_entity::Rng {
    fn below(&mut self, bound: i32) -> i32 {
        self.next_int(bound)
    }
}

/// `Util.shuffle`.
fn shuffle<T>(list: &mut [T], random: &mut impl Dice) {
    for i in (2..=list.len()).rev() {
        let swap_to = random.below(i as i32) as usize;
        list.swap(i - 1, swap_to);
    }
}

/// `SculkSpreader.ChargeCursor`.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::game) struct SculkCursor {
    pub pos: [i32; 3],
    pub charge: i32,
    pub update_delay: i32,
    pub decay_delay: i32,
    /// The faces of the vein the cursor last stood on, as indices into [`MF_DIRECTIONS`].
    pub facings: Option<Vec<usize>>,
}

impl SculkCursor {
    pub fn new(pos: [i32; 3], charge: i32) -> Self {
        Self {
            pos,
            charge,
            update_delay: 0,
            decay_delay: 1,
            facings: None,
        }
    }
}

const SPREAD_SOUND: &str = "minecraft:block.sculk.spread";

fn tag_has(tag: &'static str, state: u16) -> bool {
    (tag_state_bitmap(tag).get(usize::from(state))).is_some_and(|tagged| *tagged)
}

/// `MultifaceBlock.hasFace`.
pub(super) fn has_face(state: u16, direction: usize) -> bool {
    ferrite_data::blocks::state(state).is_some_and(|(_, props)| {
        (props.iter()).any(|(k, v)| *k == MF_DIRECTIONS[direction].0 && *v == "true")
    })
}

/// `BlockState.isFaceSturdy`.
fn sturdy_at(world: &impl SculkWorld, pos: [i32; 3], face: usize) -> bool {
    flag_bit(&state_flags().sturdy[face], world.at(pos))
}

/// `MultifaceBlock.canAttachTo`: the neighbour's face towards the block is full.
fn can_attach(world: &impl SculkWorld, pos: [i32; 3], direction: usize) -> bool {
    let beside = world.at(relative(pos, direction));
    flag_bit(&state_flags().sturdy[direction ^ 1], beside)
        || flag_bit(&state_flags().full_collision, beside)
}

/// `MultifaceBlock.getStateForPlacement(oldState, level, pos, direction)` of a sculk vein.
fn vein_for_placement(
    world: &impl SculkWorld,
    vein: u16,
    old: u16,
    pos: [i32; 3],
    direction: usize,
) -> Option<u16> {
    let grows = is_sculk_vein(old);
    if grows && has_face(old, direction) || !can_attach(world, pos, direction) {
        return None;
    }
    let base = if grows {
        old
    } else if is_water_source(old) {
        set_property(vein, "waterlogged", "true")
    } else {
        vein
    };
    Some(set_property(base, MF_DIRECTIONS[direction].0, "true"))
}

/// `ChargeCursor.update`.
pub(in crate::game) fn update_cursor<W: SculkWorld>(
    world: &mut W,
    cursor: &mut SculkCursor,
    origin: [i32; 3],
    random: &mut impl Dice,
    spread_veins: bool,
) {
    if cursor.update_delay > 0 {
        cursor.update_delay -= 1;
        return;
    }
    let pos = cursor.pos;
    let mut state = world.at(pos);
    if spread_veins {
        let spread = if is_sculk(state) || is_sculk_vein(state) {
            spread_vein(world, state, pos, 3)
        } else {
            match &cursor.facings {
                None => spread_vein(world, state, pos, 1),
                Some(faces) if faces.is_empty() => spread_vein(world, state, pos, 3),
                Some(faces) => regrow_vein(world, state, pos, faces),
            }
        };
        if spread {
            if !is_sculk(state) {
                state = world.at(pos);
            }
            world.sound(pos, SPREAD_SOUND);
        }
    }
    cursor.charge = if is_sculk(state) {
        use_charge(world, cursor, origin, random)
    } else if is_sculk_vein(state) {
        if spread_veins && grow_behind(world, pos, random) {
            cursor.charge - 1
        } else if random.below(W::RULES.charge_decay) == 0 {
            cursor.charge / 2
        } else {
            cursor.charge
        }
    } else if cursor.decay_delay > 0 {
        cursor.charge
    } else {
        0
    };
    if cursor.charge <= 0 {
        discharge_vein(world, state, pos);
        return;
    }
    let next = next_position(world, pos, origin, random);
    if next.is_some() || W::RULES.world_generation {
        discharge_vein(world, state, pos);
    }
    if next.is_none() && W::RULES.world_generation {
        cursor.charge = 0;
        return;
    }
    cursor.pos = next.unwrap_or(pos);
    let moved_to = if next.is_some() {
        world.at(cursor.pos)
    } else {
        state
    };
    if is_sculk(moved_to) || is_sculk_vein(moved_to) {
        let faces = (0..6).filter(|&f| has_face(moved_to, f));
        cursor.facings = Some(faces.collect());
    }
    cursor.decay_delay = if is_sculk(state) || is_sculk_vein(state) {
        1
    } else {
        (cursor.decay_delay - 1).max(0)
    };
    cursor.update_delay = 1;
}

/// `SculkBlock.attemptUseCharge`: the charge left after decaying or growing a sensor or a
/// shrieker on top.
fn use_charge<W: SculkWorld>(
    world: &mut W,
    cursor: &SculkCursor,
    origin: [i32; 3],
    random: &mut impl Dice,
) -> i32 {
    let growth_cost = W::RULES.growth_cost;
    let no_growth_radius = W::RULES.no_growth_radius;
    let (pos, charge) = (cursor.pos, cursor.charge);
    if charge == 0 || random.below(W::RULES.charge_decay) != 0 {
        return charge;
    }
    let distance_sq: i32 = (0..3).map(|i| (pos[i] - origin[i]).pow(2)).sum();
    let near = distance_sq < no_growth_radius * no_growth_radius;
    if !near && can_place_growth(world, pos) {
        if random.below(growth_cost) < charge {
            let above = relative(pos, UP);
            let mut growth = if random.below(11) == 0 {
                let shrieker = cached_state("minecraft:sculk_shrieker");
                if W::RULES.world_generation {
                    set_property(shrieker, "can_summon", "true")
                } else {
                    shrieker
                }
            } else {
                cached_state("minecraft:sculk_sensor")
            };
            let fluid = ferrite_data::block_props::get(world.at(above)).fluid;
            if fluid.is_some() {
                growth = set_property(growth, "waterlogged", "true");
            }
            world.put(above, growth);
            let sensor =
                ferrite_data::blocks::same_block(growth, cached_state("minecraft:sculk_sensor"));
            world.sound(
                pos,
                if sensor {
                    "minecraft:block.sculk_sensor.place"
                } else {
                    "minecraft:block.sculk_shrieker.place"
                },
            );
        }
        return (charge - growth_cost).max(0);
    }
    if random.below(W::RULES.additional_decay) != 0 {
        return charge;
    }
    if near {
        return charge - 1;
    }
    let beyond = f64::from(distance_sq).sqrt() as f32 - no_growth_radius as f32;
    let reach = (24 - no_growth_radius).pow(2) as f32;
    let share = (beyond * beyond / reach).min(1.0);
    charge - ((charge as f32 * share * 0.5) as i32).max(1)
}

/// `SculkBlock.canPlaceGrowth`.
fn can_place_growth(world: &impl SculkWorld, pos: [i32; 3]) -> bool {
    let above = world.at(relative(pos, UP));
    if !state_is_air(above) && !is_full_water(above) {
        return false;
    }
    let mut inhibitors = 0;
    for y in 0..=2 {
        for z in -4..=4 {
            for x in -4..=4 {
                let state = world.at([pos[0] + x, pos[1] + y, pos[2] + z]);
                if tag_has("minecraft:sculk_growth_inhibitors", state) {
                    inhibitors += 1;
                }
            }
        }
    }
    inhibitors <= 2
}

/// `ChargeCursor.getValidMovementPos`: the last sculk neighbour tried, or the first vein with
/// something left to convert.
fn next_position<W: SculkWorld>(
    world: &W,
    pos: [i32; 3],
    origin: [i32; 3],
    random: &mut impl Dice,
) -> Option<[i32; 3]> {
    // `NON_CORNER_NEIGHBOURS`, in `BlockPos.betweenClosed` order.
    let mut offsets = Vec::with_capacity(18);
    for z in -1..=1 {
        for y in -1..=1 {
            for x in -1..=1 {
                if (x == 0 || y == 0 || z == 0) && [x, y, z] != [0, 0, 0] {
                    offsets.push([x, y, z]);
                }
            }
        }
    }
    shuffle(&mut offsets, random);
    let mut found = None;
    for by in offsets {
        let next = [pos[0] + by[0], pos[1] + by[1], pos[2] + by[2]];
        if W::RULES.world_generation
            && (next[0] - origin[0]).pow(2) + (next[2] - origin[2]).pow(2) > 144
        {
            continue;
        }
        let state = world.at(next);
        if !(is_sculk(state) || is_sculk_vein(state)) || !can_move(world, pos, by) {
            continue;
        }
        found = Some(next);
        let has_substrate = is_sculk_vein(state)
            && (0..6).any(|face| {
                has_face(state, face)
                    && tag_has(
                        "minecraft:sculk_replaceable",
                        world.at(relative(next, face)),
                    )
            });
        if has_substrate {
            break;
        }
    }
    found
}

/// `ChargeCursor.isMovementUnobstructed`: a diagonal step needs one of its two corners open.
fn can_move(world: &impl SculkWorld, pos: [i32; 3], by: [i32; 3]) -> bool {
    let open = |axis: usize| {
        by[axis] != 0 && {
            let face = [[4, 5], [0, 1], [2, 3]][axis][usize::from(by[axis] > 0)];
            !sturdy_at(world, relative(pos, face), face ^ 1)
        }
    };
    by.iter().map(|d| d.abs()).sum::<i32>() == 1 || (0..3).any(open)
}

/// `MultifaceSpreader.spreadAll` of the sculk vein with its first `types` spread types.
fn spread_vein(world: &mut impl SculkWorld, state: u16, pos: [i32; 3], types: usize) -> bool {
    let vein = cached_state("minecraft:sculk_vein");
    let from_vein = is_sculk_vein(state);
    let mut spread = false;
    for from in 0..6 {
        if from_vein && !has_face(state, from) {
            continue;
        }
        for toward in 0..6 {
            if toward / 2 == from / 2 || from_vein && has_face(state, toward) {
                continue;
            }
            let beside = relative(pos, toward);
            let candidates = [
                (pos, toward),
                (beside, from),
                (relative(beside, from), toward ^ 1),
            ];
            for (target, face) in candidates.into_iter().take(types) {
                let old = world.at(target);
                if vein_replaces(world, pos, target, face, old)
                    && let Some(new) = vein_for_placement(world, vein, old, target, face)
                {
                    world.mark(target);
                    world.put(target, new);
                    spread = true;
                    break;
                }
            }
        }
    }
    spread
}

/// `SculkVeinSpreaderConfig.stateCanBeReplaced`.
pub(super) fn vein_replaces(
    world: &impl SculkWorld,
    from: [i32; 3],
    target: [i32; 3],
    face: usize,
    old: u16,
) -> bool {
    let support = world.at(relative(target, face));
    if is_sculk(support)
        || ferrite_data::blocks::state(support).is_some_and(|(name, _)| {
            matches!(name, "minecraft:sculk_catalyst" | "minecraft:moving_piston")
        })
    {
        return false;
    }
    let distance: i32 = (0..3).map(|i| (from[i] - target[i]).abs()).sum();
    if distance == 2 && sturdy_at(world, relative(from, face ^ 1), face) {
        return false;
    }
    let props = ferrite_data::block_props::get(old);
    if props.fluid.is_some_and(|fluid| fluid.0 != FluidKind::Water)
        || tag_has("minecraft:fire", old)
    {
        return false;
    }
    props.replaceable || props.is_air || is_sculk_vein(old) || is_full_water(old)
}

/// `SculkVeinBlock.regrow`.
fn regrow_vein(world: &mut impl SculkWorld, state: u16, pos: [i32; 3], faces: &[usize]) -> bool {
    let props = ferrite_data::block_props::get(state);
    if !props.is_air && !props.fluid.is_some_and(|fluid| fluid.0 == FluidKind::Water) {
        return false;
    }
    let mut vein = cached_state("minecraft:sculk_vein");
    let mut attached = false;
    for &face in faces {
        if can_attach(world, pos, face) {
            vein = set_property(vein, MF_DIRECTIONS[face].0, "true");
            attached = true;
        }
    }
    if attached {
        if props.fluid.is_some() {
            vein = set_property(vein, "waterlogged", "true");
        }
        world.put(pos, vein);
    }
    attached
}

/// `SculkVeinBlock.attemptPlaceSculk`: turns one block behind the vein into sculk.
fn grow_behind<W: SculkWorld>(world: &mut W, pos: [i32; 3], random: &mut impl Dice) -> bool {
    let state = world.at(pos);
    let mut order = [0, 1, 2, 3, 4, 5];
    shuffle(&mut order, random);
    for face in order {
        if !has_face(state, face) {
            continue;
        }
        let behind = relative(pos, face);
        let replaced = world.at(behind);
        if !tag_has(W::RULES.replaceable, replaced) {
            continue;
        }
        let sculk = cached_state("minecraft:sculk");
        world.put(behind, sculk);
        world.sound(behind, SPREAD_SOUND);
        spread_vein(world, sculk, behind, 3);
        for around in (0..6).filter(|&f| f != face ^ 1) {
            let next = relative(behind, around);
            discharge_vein(world, world.at(next), next);
        }
        return true;
    }
    false
}

/// `SculkVeinBlock.onDischarged`: the vein lets go of the blocks that became sculk.
fn discharge_vein(world: &mut impl SculkWorld, state: u16, pos: [i32; 3]) {
    if !is_sculk_vein(state) {
        return;
    }
    let mut left = state;
    for (face, direction) in MF_DIRECTIONS.iter().enumerate() {
        if has_face(state, face) && is_sculk(world.at(relative(pos, face))) {
            left = set_property(left, direction.0, "false");
        }
    }
    if !(0..6).any(|face| has_face(left, face)) {
        let fluid = ferrite_data::block_props::get(world.at(pos)).fluid;
        left = if fluid.is_some() {
            cached_state("minecraft:water")
        } else {
            cached_state("minecraft:air")
        };
    }
    world.put(pos, left);
}
