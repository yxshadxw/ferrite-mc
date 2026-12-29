//! Special vanilla 26.3 item & block mechanics:
//! - Bone Meal (`minecraft:bone_meal`) crop/sapling/grass fertilization
//! - Sponge (`minecraft:sponge` / `minecraft:wet_sponge`) 65-block BFS water absorption & Nether drying
//! - Respawn Anchor (`minecraft:respawn_anchor`) glowstone charging, Nether respawn, Overworld explosion
//! - Copper Bulb (`*_copper_bulb`) redstone/interaction toggle

use std::collections::{HashSet, VecDeque};

use super::Dimension;
use super::anvil::AnvilChunkSource;
use super::blocks::{property, with_props};

/// `WetSpongeBlock.onPlace`: a wet sponge dries at once in the Nether. Returns the change.
pub fn dry_sponge(
    source: &AnvilChunkSource,
    pos: [i32; 3],
    dimension: Dimension,
) -> Option<([i32; 3], u16)> {
    let dry = ferrite_data::blocks::default_state("sponge")?;
    (dimension.shape() == Dimension::Nether
        && source
            .set_block(pos[0], pos[1], pos[2], u32::from(dry))
            .is_ok())
    .then_some((pos, dry))
}

/// What a sponge does to the blocks around it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Soaked {
    /// The drained cells, then the sponge, which is wet now. Empty if there was no water.
    pub changes: Vec<([i32; 3], u16)>,
    /// Water plants that come loose.
    pub uprooted: Vec<([i32; 3], u16)>,
}

/// `SpongeBlock.removeWaterBreadthFirstSearch`: the sponge at `pos` drains 64 cells of connected
/// water within six steps. One just `placed` hears of the first cell it drains and starts over
/// before it goes on, so it gets one more.
pub fn soak(block: impl Fn([i32; 3]) -> Option<u16>, pos: [i32; 3], placed: bool) -> Soaked {
    let mut soaked = Soaked::default();
    let (Some(sponge), Some(wet)) = (
        ferrite_data::blocks::default_state("sponge"),
        ferrite_data::blocks::default_state("wet_sponge"),
    ) else {
        return soaked;
    };
    if block(pos) != Some(sponge) {
        return soaked;
    }
    drain(&block, pos, placed, &mut soaked);
    if !soaked.changes.is_empty() {
        soaked.changes.push((pos, wet));
    }
    soaked
}

/// One search from the sponge; `again` starts another one after the first drained cell.
fn drain(
    block: &impl Fn([i32; 3]) -> Option<u16>,
    pos: [i32; 3],
    mut again: bool,
    soaked: &mut Soaked,
) {
    const REACH: u8 = 6;
    const CELLS: usize = 65;
    let mut visited = HashSet::new();
    let mut found = 0;
    let mut queue = VecDeque::from([(pos, 0u8)]);
    while let Some((at, steps)) = queue.pop_front() {
        if !visited.insert(at) {
            continue;
        }
        if at != pos {
            if soaked.changes.iter().any(|(drained, _)| *drained == at) {
                continue;
            }
            let Some((state, left)) = block(at).and_then(|state| Some((state, drained(state)?)))
            else {
                continue;
            };
            if left == 0
                && !matches!(
                    super::neighbors::block_name(state),
                    Some("water" | "bubble_column")
                )
            {
                soaked.uprooted.push((at, state));
            }
            soaked.changes.push((at, left));
            if std::mem::take(&mut again) {
                drain(block, pos, false, soaked);
            }
        }
        found += 1;
        if found >= CELLS {
            break;
        }
        if steps < REACH {
            // `Direction.values()`.
            for (dx, dy, dz) in [
                (0, -1, 0),
                (0, 1, 0),
                (0, 0, -1),
                (0, 0, 1),
                (-1, 0, 0),
                (1, 0, 0),
            ] {
                queue.push_back(([at[0] + dx, at[1] + dy, at[2] + dz], steps + 1));
            }
        }
    }
}

/// What a sponge leaves of a cell with water in it; `None` if it cannot drain it.
fn drained(state: u16) -> Option<u16> {
    if ferrite_fluid::fluid_state(u32::from(state)).kind != ferrite_fluid::FluidKind::Water {
        return None;
    }
    match super::neighbors::block_name(state)? {
        "water" | "bubble_column" | "kelp" | "kelp_plant" | "seagrass" | "tall_seagrass" => Some(0),
        _ if property(state, "waterlogged") == Some("true") => {
            with_props(state, &[("waterlogged", "false")])
        }
        _ => None,
    }
}

/// What bone meal did to a block: the block changes, and a stage-1 sapling whose tree the region
/// has to grow (it needs the worldgen feature host).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct BoneMeal {
    pub changes: Vec<([i32; 3], u16)>,
    pub grow_tree: Option<[i32; 3]>,
    /// An item that pops out of the block.
    pub drop: Option<&'static str>,
}

fn crop_age(state: u16) -> u8 {
    property(state, "age")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

/// `Mth.nextInt(random, 2, 5)`.
fn crop_boost(rng: &mut ferrite_entity::Rng) -> u8 {
    2 + rng.next_int(4) as u8
}

/// Vanilla `BoneMealItem.growCrop`: `isValidBonemealTarget`, then `isBonemealSuccess`, then
/// `performBonemeal`. `Some` means the target was valid, so the item is used up even when the
/// success roll failed (saplings) or the crop did not change (a beetroot's `nextInt(2..5) / 3`).
/// Grass blocks run [`grass_spread`].
pub fn fertilize(
    source: &AnvilChunkSource,
    pos: [i32; 3],
    state: u16,
    rng: &mut ferrite_entity::Rng,
    may: Option<impl FnOnce(&mut Vec<([i32; 3], u16)>) -> bool>,
) -> Option<BoneMeal> {
    let Some(may) = may else {
        return apply_bone_meal(source, pos, state, rng);
    };
    // Plugins hear of the change before it happens, so what grew is taken back for the question.
    // Grass and moss reach eight blocks far; kelp and bamboo only grow in their own column.
    let mut before = std::collections::HashMap::new();
    for dx in -9..=9 {
        for dz in -9..=9 {
            let up = if (dx, dz) == (0, 0) { 40 } else { 9 };
            for dy in -up..=up {
                let at = [pos[0] + dx, pos[1] + dy, pos[2] + dz];
                if let Some(state) = source.block(at[0], at[1], at[2]) {
                    before.insert(at, state);
                }
            }
        }
    }
    let mut grown = apply_bone_meal(source, pos, state, rng)?;
    if grown.changes.is_empty() {
        return Some(grown);
    }
    for (at, _) in &grown.changes {
        if let Some(&state) = before.get(at) {
            let _ = source.set_block(at[0], at[1], at[2], state);
        }
    }
    if !may(&mut grown.changes) {
        return None;
    }
    for (at, state) in &grown.changes {
        let _ = source.set_block(at[0], at[1], at[2], u32::from(*state));
    }
    Some(grown)
}

/// What bone meal does when nobody has a say in it.
pub fn apply_bone_meal(
    source: &AnvilChunkSource,
    pos: [i32; 3],
    state: u16,
    rng: &mut ferrite_entity::Rng,
) -> Option<BoneMeal> {
    let (name, _) = ferrite_data::blocks::state(state)?;
    let set_age = |max: u8, boost: u8| -> Option<BoneMeal> {
        let age = crop_age(state);
        if age >= max {
            return None;
        }
        let next = (age + boost).min(max);
        let mut outcome = BoneMeal::default();
        if next != age {
            let age_str = next.to_string();
            let next_state = with_props(state, &[("age", age_str.as_str())])?;
            let _ = source.set_block(pos[0], pos[1], pos[2], u32::from(next_state));
            outcome.changes.push((pos, next_state));
        }
        Some(outcome)
    };
    match name {
        // `CropBlock.growCrops`: `nextInt(2..5)`; `BeetrootBlock` divides it by three and
        // `TorchflowerCropBlock` adds one.
        "minecraft:wheat" | "minecraft:carrots" | "minecraft:potatoes" => {
            return set_age(7, crop_boost(rng));
        }
        "minecraft:beetroots" => return set_age(3, crop_boost(rng) / 3),
        "minecraft:torchflower_crop" => return set_age(1, 1),
        // `StemBlock.performBonemeal`: reaching age 7 also runs the stem's `randomTick` (queued
        // through `grow_tree`, which the random-tick pass resolves per block).
        "minecraft:melon_stem" | "minecraft:pumpkin_stem" => {
            let boost = crop_boost(rng);
            let mut outcome = set_age(7, boost)?;
            if crop_age(state) + boost >= 7 {
                outcome.grow_tree = Some(pos);
            }
            return Some(outcome);
        }
        "minecraft:sweet_berry_bush" => return set_age(3, 1),
        "minecraft:cocoa" => return set_age(2, 1),
        "minecraft:pitcher_crop" => return grow_pitcher(source, pos, state),
        _ => {}
    }
    let hanging = property(state, "hanging") == Some("true");
    if name == "minecraft:mangrove_propagule" && hanging {
        // `MangrovePropaguleBlock`: a hanging propagule ages by one, no roll.
        return set_age(4, 1);
    }
    if name.ends_with("_sapling") || name == "minecraft:mangrove_propagule" {
        // `SaplingBlock.isBonemealSuccess`: 45%; `performBonemeal` is `advanceTree`.
        let mut outcome = BoneMeal::default();
        if rng.next_f32() < 0.45 {
            if name == "minecraft:bamboo_sapling" {
                return grow_bamboo(source, pos, rng);
            }
            if property(state, "stage").unwrap_or("0") == "0" {
                let next_state = with_props(state, &[("stage", "1")])?;
                let _ = source.set_block(pos[0], pos[1], pos[2], u32::from(next_state));
                outcome.changes.push((pos, next_state));
            } else {
                outcome.grow_tree = Some(pos);
            }
        }
        return Some(outcome);
    }
    match name {
        "minecraft:bamboo" => return grow_bamboo(source, pos, rng),
        "minecraft:kelp" | "minecraft:kelp_plant" => return grow_kelp(source, pos),
        "minecraft:seagrass" => return grow_seagrass(source, pos),
        "minecraft:sea_pickle" => return grow_sea_pickle(source, pos, state),
        "minecraft:cave_vines" | "minecraft:cave_vines_plant" => {
            if property(state, "berries") != Some("true")
                && let Some(next_state) = with_props(state, &[("berries", "true")])
            {
                let _ = source.set_block(pos[0], pos[1], pos[2], u32::from(next_state));
                return Some(BoneMeal {
                    changes: vec![(pos, next_state)],
                    grow_tree: None,
                    drop: None,
                });
            }
            return None;
        }
        "minecraft:short_grass" => return grow_double(source, pos, "tall_grass"),
        "minecraft:fern" => return grow_double(source, pos, "large_fern"),
        "minecraft:sunflower" | "minecraft:lilac" | "minecraft:rose_bush" | "minecraft:peony" => {
            return Some(BoneMeal {
                drop: Some(name),
                ..Default::default()
            });
        }
        "minecraft:pink_petals" | "minecraft:wildflowers" => {
            // `FlowerBedBlock`: one more flower, or one as an item from a full bed.
            let amount = property(state, "flower_amount")?.parse::<u8>().ok()?;
            if amount >= 4 {
                return Some(BoneMeal {
                    drop: Some(name),
                    ..Default::default()
                });
            }
            let next = with_props(
                state,
                &[("flower_amount", (amount + 1).to_string().as_str())],
            )?;
            return Some(placed(source, pos, next));
        }
        "minecraft:bush" | "minecraft:firefly_bush" => {
            return spread_beside(source, pos, name, rng);
        }
        "minecraft:tall_dry_grass" => {
            return spread_beside(source, pos, "minecraft:short_dry_grass", rng);
        }
        "minecraft:short_dry_grass" => {
            return Some(placed(
                source,
                pos,
                ferrite_data::blocks::default_state("tall_dry_grass")?,
            ));
        }
        "minecraft:rooted_dirt" => {
            let below = [pos[0], pos[1] - 1, pos[2]];
            if !is_air(source, below) {
                return None;
            }
            let roots = ferrite_data::blocks::default_state("hanging_roots")?;
            return Some(placed(source, below, roots));
        }
        "minecraft:mangrove_leaves" => {
            let below = [pos[0], pos[1] - 1, pos[2]];
            if !is_air(source, below) {
                return None;
            }
            let hanging = ferrite_data::blocks::default_state("mangrove_propagule")
                .and_then(|state| with_props(state, &[("hanging", "true"), ("age", "0")]))?;
            return Some(placed(source, below, hanging));
        }
        "minecraft:weeping_vines" | "minecraft:weeping_vines_plant" => {
            return grow_vines(source, pos, "weeping_vines", -1, rng);
        }
        "minecraft:twisting_vines" | "minecraft:twisting_vines_plant" => {
            return grow_vines(source, pos, "twisting_vines", 1, rng);
        }
        "minecraft:azalea" | "minecraft:flowering_azalea" => {
            let mut outcome = BoneMeal::default();
            if rng.next_f32() < 0.45 {
                outcome.grow_tree = Some(pos);
            }
            return Some(outcome);
        }
        "minecraft:red_mushroom"
        | "minecraft:brown_mushroom"
        | "minecraft:crimson_fungus"
        | "minecraft:warped_fungus" => {
            let mut outcome = BoneMeal::default();
            if rng.next_f32() < 0.40 {
                outcome.grow_tree = Some(pos);
            }
            return Some(outcome);
        }
        "minecraft:netherrack" => return grow_netherrack_to_nylium(source, pos, rng),
        "minecraft:moss_block" => return spread_moss(source, pos, rng),
        "minecraft:crimson_nylium" | "minecraft:warped_nylium" => {
            return spread_nylium(source, pos, name, rng);
        }
        _ => {}
    }
    if name == "minecraft:grass_block" {
        // `GrassBlock.isValidBonemealTarget`: the cell above the clicked block must be air and
        // inside the build height.
        let above = source
            .block(pos[0], pos[1] + 1, pos[2])
            .and_then(|s| u16::try_from(s).ok());
        if !room_above(source, pos)
            || !above.is_some_and(|s| ferrite_data::block_props::get(s).is_air)
        {
            return None;
        }
        return Some(grass_spread(source, pos, rng));
    }
    None
}

fn read_state(source: &AnvilChunkSource, pos: [i32; 3]) -> Option<u16> {
    source
        .block(pos[0], pos[1], pos[2])
        .and_then(|s| u16::try_from(s).ok())
}

fn is_air(source: &AnvilChunkSource, pos: [i32; 3]) -> bool {
    read_state(source, pos).is_some_and(|state| ferrite_data::block_props::get(state).is_air)
}

/// Writes one block and reports it.
fn placed(source: &AnvilChunkSource, pos: [i32; 3], state: u16) -> BoneMeal {
    let _ = source.set_block(pos[0], pos[1], pos[2], u32::from(state));
    BoneMeal {
        changes: vec![(pos, state)],
        ..Default::default()
    }
}

/// `TallGrassBlock.performBonemeal`: short grass and ferns grow into their two-block form.
fn grow_double(source: &AnvilChunkSource, pos: [i32; 3], tall: &str) -> Option<BoneMeal> {
    let above = [pos[0], pos[1] + 1, pos[2]];
    if !is_air(source, above) || !room_above(source, pos) {
        return None;
    }
    let half = |half| {
        ferrite_data::blocks::default_state(tall)
            .and_then(|state| with_props(state, &[("half", half)]))
    };
    let mut grown = placed(source, pos, half("lower")?);
    grown
        .changes
        .extend(placed(source, above, half("upper")?).changes);
    Some(grown)
}

/// `BonemealableBlock.findSpreadableNeighbourPos`: a copy on a free horizontal neighbour.
fn spread_beside(
    source: &AnvilChunkSource,
    pos: [i32; 3],
    block: &str,
    rng: &mut ferrite_entity::Rng,
) -> Option<BoneMeal> {
    let state = ferrite_data::blocks::default_state(block)?;
    let mut sides = [[1, 0], [-1, 0], [0, 1], [0, -1]];
    for last in (1..sides.len()).rev() {
        sides.swap(last, rng.next_int(last as i32 + 1) as usize);
    }
    sides
        .iter()
        .map(|[x, z]| [pos[0] + x, pos[1], pos[2] + z])
        .find(|&at| is_air(source, at) && super::neighbors::can_survive(state, at, source))
        .map(|at| placed(source, at, state))
}

/// `GrowingPlantHeadBlock.performBonemeal` with `NetherVines.getBlocksToGrowWhenBonemealed`.
fn grow_vines(
    source: &AnvilChunkSource,
    pos: [i32; 3],
    head: &str,
    up: i32,
    rng: &mut ferrite_entity::Rng,
) -> Option<BoneMeal> {
    let head_name = format!("minecraft:{head}");
    let body = ferrite_data::blocks::default_state(&format!("{head}_plant"))?;
    let mut tip = pos;
    let named = |at: [i32; 3]| {
        read_state(source, at)
            .and_then(ferrite_data::blocks::state)
            .map(|(name, _)| name)
    };
    while named(tip).is_some_and(|name| name != head_name && name.ends_with("vines_plant")) {
        tip[1] += up;
    }
    if named(tip) != Some(head_name.as_str()) || !is_air(source, [tip[0], tip[1] + up, tip[2]]) {
        return None;
    }
    let mut age = crop_age(read_state(source, tip)?);
    let mut grown = BoneMeal::default();
    let mut chance = 1.0;
    while rng.next_f64() < chance {
        chance *= 0.826;
        let next = [tip[0], tip[1] + up, tip[2]];
        if !is_air(source, next) {
            break;
        }
        age = (age + 1).min(25);
        let state = ferrite_data::blocks::default_state(head)
            .and_then(|state| with_props(state, &[("age", age.to_string().as_str())]))?;
        grown.changes.extend(placed(source, tip, body).changes);
        grown.changes.extend(placed(source, next, state).changes);
        tip = next;
    }
    Some(grown)
}

fn grow_bamboo(
    source: &AnvilChunkSource,
    pos: [i32; 3],
    rng: &mut ferrite_entity::Rng,
) -> Option<BoneMeal> {
    let mut top_y = pos[1];
    while top_y < pos[1] + 16 {
        let Some(st) = read_state(source, [pos[0], top_y + 1, pos[2]]) else {
            break;
        };
        let Some((bname, _)) = ferrite_data::blocks::state(st) else {
            break;
        };
        if bname == "minecraft:bamboo" {
            top_y += 1;
        } else {
            break;
        }
    }
    let bamboo_state = ferrite_data::blocks::default_state("minecraft:bamboo")?;
    let mut changes = Vec::new();
    let grow_count = 1 + rng.next_int(2);
    for dy in 1..=grow_count {
        let ty = top_y + dy;
        let target = [pos[0], ty, pos[2]];
        if !room_above(source, [pos[0], ty - 1, pos[2]]) {
            break;
        }
        let Some(st) = read_state(source, target) else {
            break;
        };
        if !ferrite_data::block_props::get(st).is_air {
            break;
        }
        let _ = source.set_block(target[0], target[1], target[2], u32::from(bamboo_state));
        changes.push((target, bamboo_state));
    }
    if changes.is_empty() {
        None
    } else {
        Some(BoneMeal {
            changes,
            grow_tree: None,
            drop: None,
        })
    }
}

fn grow_kelp(source: &AnvilChunkSource, pos: [i32; 3]) -> Option<BoneMeal> {
    let mut top_y = pos[1];
    while top_y < pos[1] + 26 {
        let Some(st) = read_state(source, [pos[0], top_y + 1, pos[2]]) else {
            break;
        };
        let Some((bname, _)) = ferrite_data::blocks::state(st) else {
            break;
        };
        if matches!(bname, "minecraft:kelp" | "minecraft:kelp_plant") {
            top_y += 1;
        } else {
            break;
        }
    }
    let next_pos = [pos[0], top_y + 1, pos[2]];
    let above = read_state(source, next_pos)?;
    if ferrite_data::blocks::state(above)?.0 != "minecraft:water" {
        return None;
    }
    let kelp_plant = ferrite_data::blocks::default_state("minecraft:kelp_plant")?;
    let kelp_head = ferrite_data::blocks::default_state("minecraft:kelp")?;
    let mut changes = Vec::new();
    let cur_pos = [pos[0], top_y, pos[2]];
    let _ = source.set_block(cur_pos[0], cur_pos[1], cur_pos[2], u32::from(kelp_plant));
    changes.push((cur_pos, kelp_plant));
    let _ = source.set_block(next_pos[0], next_pos[1], next_pos[2], u32::from(kelp_head));
    changes.push((next_pos, kelp_head));
    Some(BoneMeal {
        changes,
        grow_tree: None,
        drop: None,
    })
}

fn grow_seagrass(source: &AnvilChunkSource, pos: [i32; 3]) -> Option<BoneMeal> {
    let above_pos = [pos[0], pos[1] + 1, pos[2]];
    let above = read_state(source, above_pos)?;
    if ferrite_data::blocks::state(above)?.0 != "minecraft:water" {
        return None;
    }
    let lower = ferrite_data::blocks::state_id("minecraft:tall_seagrass", &[("half", "lower")])?;
    let upper = ferrite_data::blocks::state_id("minecraft:tall_seagrass", &[("half", "upper")])?;
    let _ = source.set_block(pos[0], pos[1], pos[2], u32::from(lower));
    let _ = source.set_block(above_pos[0], above_pos[1], above_pos[2], u32::from(upper));
    Some(BoneMeal {
        changes: vec![(pos, lower), (above_pos, upper)],
        grow_tree: None,
        drop: None,
    })
}

fn grow_sea_pickle(source: &AnvilChunkSource, pos: [i32; 3], state: u16) -> Option<BoneMeal> {
    let count = property(state, "pickles")
        .and_then(|s| s.parse::<u8>().ok())
        .unwrap_or(1);
    if count >= 4 {
        return None;
    }
    let next = (count + 1).min(4).to_string();
    let next_state = with_props(state, &[("pickles", next.as_str())])?;
    let _ = source.set_block(pos[0], pos[1], pos[2], u32::from(next_state));
    Some(BoneMeal {
        changes: vec![(pos, next_state)],
        grow_tree: None,
        drop: None,
    })
}

fn grow_netherrack_to_nylium(
    source: &AnvilChunkSource,
    pos: [i32; 3],
    rng: &mut ferrite_entity::Rng,
) -> Option<BoneMeal> {
    let above = read_state(source, [pos[0], pos[1] + 1, pos[2]])?;
    if !ferrite_data::block_props::get(above).is_air {
        return None;
    }
    let mut has_crimson = false;
    let mut has_warped = false;
    for dx in -1..=1 {
        for dy in -1..=1 {
            for dz in -1..=1 {
                if let Some(st) = read_state(source, [pos[0] + dx, pos[1] + dy, pos[2] + dz])
                    && let Some((bname, _)) = ferrite_data::blocks::state(st)
                {
                    has_crimson |= bname == "minecraft:crimson_nylium";
                    has_warped |= bname == "minecraft:warped_nylium";
                }
            }
        }
    }
    let target_name = match (has_crimson, has_warped) {
        (true, true) => {
            if rng.next_int(2) == 0 {
                "minecraft:crimson_nylium"
            } else {
                "minecraft:warped_nylium"
            }
        }
        (true, false) => "minecraft:crimson_nylium",
        (false, true) => "minecraft:warped_nylium",
        (false, false) => return None,
    };
    let next_state = ferrite_data::blocks::default_state(target_name)?;
    let _ = source.set_block(pos[0], pos[1], pos[2], u32::from(next_state));
    Some(BoneMeal {
        changes: vec![(pos, next_state)],
        grow_tree: None,
        drop: None,
    })
}

fn spread_moss(
    source: &AnvilChunkSource,
    pos: [i32; 3],
    rng: &mut ferrite_entity::Rng,
) -> Option<BoneMeal> {
    let above = read_state(source, [pos[0], pos[1] + 1, pos[2]])?;
    if !ferrite_data::block_props::get(above).is_air {
        return None;
    }
    let moss_block = ferrite_data::blocks::default_state("minecraft:moss_block")?;
    let moss_carpet = ferrite_data::blocks::default_state("minecraft:moss_carpet")?;
    let short_grass = ferrite_data::blocks::default_state("minecraft:short_grass")?;
    let azalea = ferrite_data::blocks::default_state("minecraft:azalea")?;
    let flowering = ferrite_data::blocks::default_state("minecraft:flowering_azalea")?;
    let mut changes = Vec::new();
    for dx in -2..=2 {
        for dz in -2..=2 {
            if rng.next_f32() > 0.65 {
                continue;
            }
            for dy in -1..=1 {
                let bp = [pos[0] + dx, pos[1] + dy, pos[2] + dz];
                let up = [bp[0], bp[1] + 1, bp[2]];
                let (Some(base_st), Some(up_st)) = (read_state(source, bp), read_state(source, up))
                else {
                    continue;
                };
                let Some((bname, _)) = ferrite_data::blocks::state(base_st) else {
                    continue;
                };
                if !ferrite_data::block_props::get(up_st).is_air {
                    continue;
                }
                if matches!(
                    bname,
                    "minecraft:stone"
                        | "minecraft:deepslate"
                        | "minecraft:granite"
                        | "minecraft:diorite"
                        | "minecraft:andesite"
                        | "minecraft:tuff"
                        | "minecraft:dirt"
                        | "minecraft:coarse_dirt"
                        | "minecraft:rooted_dirt"
                        | "minecraft:moss_block"
                ) {
                    if bname != "minecraft:moss_block" {
                        let _ = source.set_block(bp[0], bp[1], bp[2], u32::from(moss_block));
                        changes.push((bp, moss_block));
                    }
                    let roll = rng.next_f32();
                    let deco = if roll < 0.15 {
                        Some(short_grass)
                    } else if roll < 0.25 {
                        Some(moss_carpet)
                    } else if roll < 0.29 {
                        Some(azalea)
                    } else if roll < 0.31 {
                        Some(flowering)
                    } else {
                        None
                    };
                    if let Some(d) = deco {
                        let _ = source.set_block(up[0], up[1], up[2], u32::from(d));
                        changes.push((up, d));
                    }
                    break;
                }
            }
        }
    }
    Some(BoneMeal {
        changes,
        grow_tree: None,
        drop: None,
    })
}

fn spread_nylium(
    source: &AnvilChunkSource,
    pos: [i32; 3],
    nylium: &str,
    rng: &mut ferrite_entity::Rng,
) -> Option<BoneMeal> {
    let above = read_state(source, [pos[0], pos[1] + 1, pos[2]])?;
    if !ferrite_data::block_props::get(above).is_air {
        return None;
    }
    let is_warped = nylium == "minecraft:warped_nylium";
    let roots = ferrite_data::blocks::default_state(if is_warped {
        "minecraft:warped_roots"
    } else {
        "minecraft:crimson_roots"
    })?;
    let fungus = ferrite_data::blocks::default_state(if is_warped {
        "minecraft:warped_fungus"
    } else {
        "minecraft:crimson_fungus"
    })?;
    let mut changes = Vec::new();
    for dx in -2..=2 {
        for dz in -2..=2 {
            if rng.next_f32() > 0.35 {
                continue;
            }
            let up = [pos[0] + dx, pos[1] + 1, pos[2] + dz];
            let below = [pos[0] + dx, pos[1], pos[2] + dz];
            let (Some(up_st), Some(below_st)) = (read_state(source, up), read_state(source, below))
            else {
                continue;
            };
            if !ferrite_data::block_props::get(up_st).is_air {
                continue;
            }
            if ferrite_data::blocks::state(below_st).is_some_and(|(n, _)| {
                matches!(
                    n,
                    "minecraft:crimson_nylium" | "minecraft:warped_nylium" | "minecraft:netherrack"
                )
            }) {
                let plant = if rng.next_f32() < 0.15 { fungus } else { roots };
                let _ = source.set_block(up[0], up[1], up[2], u32::from(plant));
                changes.push((up, plant));
            }
        }
    }
    Some(BoneMeal {
        changes,
        grow_tree: None,
        drop: None,
    })
}

/// `PitcherCropBlock.performBonemeal`: the lower half ages by one (clicking the upper half works
/// too), and from age 3 on the upper half is placed above when that cell is air or a pitcher
/// crop. `canGrow` refuses a dark cell and the top of the build height, where the upper half has
/// no cell.
fn grow_pitcher(source: &AnvilChunkSource, pos: [i32; 3], state: u16) -> Option<BoneMeal> {
    let read = |p: [i32; 3]| {
        source
            .block(p[0], p[1], p[2])
            .and_then(|s| u16::try_from(s).ok())
    };
    let (lower_pos, lower) = if property(state, "half") == Some("upper") {
        let below = [pos[0], pos[1] - 1, pos[2]];
        let below_state = read(below)?;
        if ferrite_data::blocks::state(below_state)?.0 != "minecraft:pitcher_crop"
            || property(below_state, "half") != Some("lower")
        {
            return None;
        }
        (below, below_state)
    } else {
        (pos, state)
    };
    let age = crop_age(lower);
    if age >= 4 {
        return None;
    }
    let next = age + 1;
    // `PitcherCropBlock.canGrow`: a non-max-age lower half with at least nine raw light and a
    // cell for its upper half inside the build height.
    if !sufficient_light(source, lower_pos) || !room_above(source, lower_pos) {
        return None;
    }
    let upper_pos = [lower_pos[0], lower_pos[1] + 1, lower_pos[2]];
    if next >= 3 {
        let above = read(upper_pos)?;
        let free = ferrite_data::block_props::get(above).is_air
            || ferrite_data::blocks::state(above)?.0 == "minecraft:pitcher_crop";
        if !free {
            return None;
        }
    }
    let age_str = next.to_string();
    let new_lower = with_props(lower, &[("age", age_str.as_str())])?;
    let _ = source.set_block(
        lower_pos[0],
        lower_pos[1],
        lower_pos[2],
        u32::from(new_lower),
    );
    let mut outcome = BoneMeal::default();
    outcome.changes.push((lower_pos, new_lower));
    if next >= 3 {
        let new_upper = with_props(new_lower, &[("half", "upper")])?;
        let _ = source.set_block(
            upper_pos[0],
            upper_pos[1],
            upper_pos[2],
            u32::from(new_upper),
        );
        outcome.changes.push((upper_pos, new_upper));
    }
    Some(outcome)
}

/// Vanilla `CropBlock.hasSufficientLight` for a pitcher crop: `getRawBrightness(pos, 0) >= 9`,
/// i.e. the raw sky or block light of the plant's own cell (no time-of-day darkening). A chunk
/// without stored light data answers from an open-sky scan, which starts on the plant itself and
/// so always dark, so the cell above is read as well: the air the plant grows into.
fn sufficient_light(source: &AnvilChunkSource, pos: [i32; 3]) -> bool {
    let light = |y: i32| source.light_level(pos[0], y, pos[2]).unwrap_or(0);
    light(pos[1]) >= 9 || light(pos[1] + 1) >= 9
}

/// Vanilla `Level.isInsideBuildHeight` for the cell above `pos`, which `PitcherCropBlock.canGrow`
/// requires before it can put the upper half there.
fn room_above(source: &AnvilChunkSource, pos: [i32; 3]) -> bool {
    let dimension = source.dimension();
    pos[1] + 1 < dimension.min_y() + dimension.height()
}

/// `GrassBlock.placeBonemealEffect` for an air cell. The 12.5% roll places one of the biome's
/// `getBoneMealFeatures` configured features directly, without its placed feature's modifiers;
/// a biome with an empty list places nothing at all (`GrassBlock` returns instead of falling
/// back to the short-grass branch). The other 87.5% runs the `grass_bonemeal` placed feature,
/// whose air predicate and lone `simple_block` amount to setting `short` in the air cell.
fn place_on_air(
    source: &AnvilChunkSource,
    p: [i32; 3],
    rng: &mut ferrite_entity::Rng,
    short: u16,
) -> Vec<([i32; 3], u16)> {
    if rng.next_f32() >= 0.125 {
        return vec![(p, short)];
    }
    let flowers = source
        .biome_name(p[0], p[1], p[2])
        .map_or_else(Vec::new, |biome| source.bone_meal_features(&biome));
    if flowers.is_empty() {
        return Vec::new();
    }
    let pick = &flowers[rng.next_int(flowers.len() as i32) as usize];
    let seed = rng.next_u64();
    source
        .place_bone_meal_flower(pick, p, seed)
        .unwrap_or_default()
}

/// `GrassBlock.performBonemeal`: 128 random walks over the surrounding grass blocks. An air cell
/// takes a bone-meal flower or `GRASS_BONEMEAL`'s short grass, and short grass turns into tall
/// grass one time in ten.
fn grass_spread(
    source: &AnvilChunkSource,
    pos: [i32; 3],
    rng: &mut ferrite_entity::Rng,
) -> BoneMeal {
    let read = |p: [i32; 3]| {
        source
            .block(p[0], p[1], p[2])
            .and_then(|s| u16::try_from(s).ok())
    };
    let name_of = |p: [i32; 3]| read(p).and_then(|s| ferrite_data::blocks::state(s).map(|b| b.0));
    let mut outcome = BoneMeal::default();
    let (Some(short), Some(tall_lower), Some(tall_upper)) = (
        ferrite_data::blocks::default_state("short_grass"),
        ferrite_data::blocks::state_id("tall_grass", &[("half", "lower")]),
        ferrite_data::blocks::state_id("tall_grass", &[("half", "upper")]),
    ) else {
        return outcome;
    };
    let set = |outcome: &mut BoneMeal, p: [i32; 3], state: u16| {
        let _ = source.set_block(p[0], p[1], p[2], u32::from(state));
        outcome.changes.push((p, state));
    };
    'attempt: for i in 0..128 {
        let mut p = [pos[0], pos[1] + 1, pos[2]];
        for _ in 0..i / 16 {
            p[0] += rng.next_int(3) - 1;
            p[1] += (rng.next_int(3) - 1) * rng.next_int(3) / 2;
            p[2] += rng.next_int(3) - 1;
            let below = [p[0], p[1] - 1, p[2]];
            let full = read(p).is_some_and(|s| ferrite_data::block_props::get(s).full_collision);
            if name_of(below) != Some("minecraft:grass_block") || full {
                continue 'attempt;
            }
        }
        let Some(current) = read(p) else { continue };
        if name_of(p) == Some("minecraft:short_grass") && rng.next_int(10) == 0 {
            let up = [p[0], p[1] + 1, p[2]];
            if read(up).is_some_and(|s| ferrite_data::block_props::get(s).is_air) {
                set(&mut outcome, p, tall_lower);
                set(&mut outcome, up, tall_upper);
            }
        }
        if ferrite_data::block_props::get(current).is_air {
            for (at, state) in place_on_air(source, p, rng, short) {
                set(&mut outcome, at, state);
            }
        }
    }
    outcome
}

/// Outcome of right-clicking a `minecraft:respawn_anchor`.
#[derive(Debug, PartialEq, Eq)]
pub enum RespawnAnchorOutcome {
    /// Consumed 1 glowstone to raise `charges` to the new state.
    Charged(u16),
    /// Anchor is in the Nether with charges > 0: player respawn point set.
    SetRespawn,
    /// Anchor used outside the Nether with charges > 0: replaced with air and explodes (power 5.0).
    Explode(u16),
}

/// Vanilla `RespawnAnchorBlock.useItemOn` / `useWithoutItem`.
pub fn interact_respawn_anchor(
    source: &AnvilChunkSource,
    pos: [i32; 3],
    state: u16,
    holding_glowstone: bool,
    dimension: Dimension,
) -> Option<RespawnAnchorOutcome> {
    let (name, _) = ferrite_data::blocks::state(state)?;
    if name != "minecraft:respawn_anchor" {
        return None;
    }
    let charges: u8 = property(state, "charges")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    if holding_glowstone && charges < 4 {
        let next_str = (charges + 1).to_string();
        let next = with_props(state, &[("charges", next_str.as_str())])?;
        let _ = source.set_block(pos[0], pos[1], pos[2], u32::from(next));
        return Some(RespawnAnchorOutcome::Charged(next));
    }
    if charges == 0 {
        return None;
    }
    if dimension.shape() == Dimension::Nether {
        Some(RespawnAnchorOutcome::SetRespawn)
    } else {
        let air = ferrite_data::blocks::default_state("air")?;
        let _ = source.set_block(pos[0], pos[1], pos[2], u32::from(air));
        Some(RespawnAnchorOutcome::Explode(air))
    }
}

/// Toggles the `lit` property on any `*_copper_bulb` block.
pub fn toggle_copper_bulb(state: u16) -> Option<u16> {
    let (name, _) = ferrite_data::blocks::state(state)?;
    if !name.ends_with("copper_bulb") {
        return None;
    }
    let lit = property(state, "lit") == Some("true");
    with_props(state, &[("lit", if lit { "false" } else { "true" })])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn sponge_bone_meal_respawn_anchor_and_copper_bulb_work() {
        let source = AnvilChunkSource::new_memory();
        while source.get(0, 0, 0).is_none() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        // 1. Sponge absorbs adjacent water and turns into wet_sponge; dries in Nether.
        let water = ferrite_data::blocks::default_state("water").unwrap();
        let sponge = ferrite_data::blocks::default_state("sponge").unwrap();
        source.set_block(5, 64, 5, u32::from(sponge)).unwrap();
        source.set_block(6, 64, 5, u32::from(water)).unwrap();
        source.set_block(7, 64, 5, u32::from(water)).unwrap();
        let soaked = soak(
            |[x, y, z]| source.block(x, y, z)?.try_into().ok(),
            [5, 64, 5],
            true,
        );
        let air = ferrite_data::blocks::default_state("air").unwrap();
        let wet = ferrite_data::blocks::default_state("wet_sponge").unwrap();
        assert_eq!(
            soaked.changes,
            [([6, 64, 5], air), ([7, 64, 5], air), ([5, 64, 5], wet)]
        );
        source.set_block(5, 64, 5, u32::from(wet)).unwrap();
        assert_eq!(dry_sponge(&source, [5, 64, 5], Dimension::Overworld), None);
        assert_eq!(
            dry_sponge(&source, [5, 64, 5], Dimension::Nether),
            Some(([5, 64, 5], sponge))
        );
        assert_eq!(source.block(5, 64, 5), Some(u32::from(sponge)));

        // In a wide sheet of water one that was placed drains a cell more than one that a change woke.
        let sea = |at: [i32; 3]| match at {
            [0, 0, 0] => Some(sponge),
            [_, 0, _] => Some(water),
            _ => Some(air),
        };
        for (placed, cells) in [(true, 65), (false, 64)] {
            let soaked = soak(sea, [0, 0, 0], placed);
            assert_eq!(soaked.changes.len(), cells + 1, "{placed}");
            assert_eq!(soaked.changes.last(), Some(&([0, 0, 0], wet)));
        }

        // 2. Bone meal advances wheat crop age.
        let wheat = ferrite_data::blocks::default_state("wheat").unwrap();
        source.set_block(2, 64, 2, u32::from(wheat)).unwrap();
        let grown =
            apply_bone_meal(&source, [2, 64, 2], wheat, &mut ferrite_entity::Rng::new(1)).unwrap();
        let age: u8 = property(grown.changes[0].1, "age")
            .unwrap()
            .parse()
            .unwrap();
        assert!(
            (2..=5).contains(&age),
            "wheat grows by two to five stages, got {age}"
        );

        // 3. Respawn anchor charges with glowstone, sets respawn in Nether, explodes in Overworld.
        let anchor = ferrite_data::blocks::default_state("respawn_anchor").unwrap();
        source.set_block(3, 64, 3, u32::from(anchor)).unwrap();
        let RespawnAnchorOutcome::Charged(c1) =
            interact_respawn_anchor(&source, [3, 64, 3], anchor, true, Dimension::Nether).unwrap()
        else {
            panic!("expected Charged");
        };
        assert_eq!(property(c1, "charges"), Some("1"));
        assert_eq!(
            interact_respawn_anchor(&source, [3, 64, 3], c1, false, Dimension::Nether),
            Some(RespawnAnchorOutcome::SetRespawn)
        );
        assert!(matches!(
            interact_respawn_anchor(&source, [3, 64, 3], c1, false, Dimension::Overworld),
            Some(RespawnAnchorOutcome::Explode(_))
        ));

        // 4. Copper bulb toggles lit.
        let bulb = ferrite_data::blocks::default_state("copper_bulb").unwrap();
        let lit = toggle_copper_bulb(bulb).unwrap();
        assert_eq!(property(lit, "lit"), Some("true"));
        assert_eq!(
            property(toggle_copper_bulb(lit).unwrap(), "lit"),
            Some("false")
        );
    }

    async fn world() -> std::sync::Arc<AnvilChunkSource> {
        let source = AnvilChunkSource::new_memory();
        while source.get(0, 0, 0).is_none() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        source
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn bone_meal_follows_each_crops_vanilla_growth() {
        let source = world().await;
        let mut rng = ferrite_entity::Rng::new(9);
        let age_of = |state: u16| crop_age(state);
        // Wheat gains two to five stages, beetroots zero or one (`nextInt(2..5) / 3`), berries
        // and cocoa exactly one.
        let wheat = ferrite_data::blocks::default_state("wheat").unwrap();
        let mut gains = std::collections::BTreeSet::new();
        for _ in 0..200 {
            let grown = apply_bone_meal(&source, [1, 64, 1], wheat, &mut rng).unwrap();
            gains.insert(age_of(grown.changes[0].1));
        }
        assert_eq!(gains, (2..=5).collect());
        let beet = ferrite_data::blocks::default_state("beetroots").unwrap();
        let mut steps = std::collections::BTreeSet::new();
        for _ in 0..200 {
            let grown = apply_bone_meal(&source, [1, 64, 2], beet, &mut rng).unwrap();
            steps.insert(grown.changes.first().map_or(0, |c| age_of(c.1)));
        }
        assert_eq!(
            steps,
            [0, 1].into_iter().collect(),
            "an empty roll still uses the meal"
        );
        let bush = ferrite_data::blocks::default_state("sweet_berry_bush").unwrap();
        let grown = apply_bone_meal(&source, [1, 64, 3], bush, &mut rng).unwrap();
        assert_eq!(age_of(grown.changes[0].1), 1);
        // A full-grown crop is not a valid target, so the meal is kept.
        let full = with_props(wheat, &[("age", "7")]).unwrap();
        assert!(apply_bone_meal(&source, [1, 64, 4], full, &mut rng).is_none());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn bone_meal_on_a_sapling_rolls_forty_five_percent_and_grows_the_tree_at_stage_one() {
        let source = world().await;
        let mut rng = ferrite_entity::Rng::new(4);
        let stage0 = ferrite_data::blocks::default_state("oak_sapling").unwrap();
        let stage1 = with_props(stage0, &[("stage", "1")]).unwrap();
        let (mut advanced, mut trees, mut kept) = (0, 0, 0);
        for _ in 0..2000 {
            let first = apply_bone_meal(&source, [2, 64, 2], stage0, &mut rng).unwrap();
            if first.changes.is_empty() {
                kept += 1;
            } else {
                assert_eq!(property(first.changes[0].1, "stage"), Some("1"));
                advanced += 1;
            }
            let second = apply_bone_meal(&source, [2, 64, 3], stage1, &mut rng).unwrap();
            if second.grow_tree == Some([2, 64, 3]) {
                trees += 1;
            }
        }
        assert!(
            (800..=1000).contains(&advanced),
            "{advanced} of 2000 advanced"
        );
        assert_eq!(advanced + kept, 2000, "every use is valid and consumed");
        assert!((800..=1000).contains(&trees), "{trees} of 2000 grew a tree");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn bone_meal_ages_a_hanging_propagule_without_a_roll_and_not_past_four() {
        let source = world().await;
        let mut rng = ferrite_entity::Rng::new(1);
        let propagule = ferrite_data::blocks::default_state("mangrove_propagule").unwrap();
        let hanging = with_props(propagule, &[("hanging", "true"), ("age", "3")]).unwrap();
        let grown = apply_bone_meal(&source, [3, 64, 3], hanging, &mut rng).unwrap();
        assert_eq!(property(grown.changes[0].1, "age"), Some("4"));
        let done = with_props(hanging, &[("age", "4")]).unwrap();
        assert!(apply_bone_meal(&source, [3, 64, 3], done, &mut rng).is_none());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn bone_meal_on_a_grass_block_spreads_grass_over_the_neighbouring_grass() {
        let source = world().await;
        let mut rng = ferrite_entity::Rng::new(3);
        let grass = ferrite_data::blocks::default_state("grass_block").unwrap();
        for x in 0..12 {
            for z in 0..12 {
                let _ = source.set_block(x, 63, z, u32::from(grass));
                for y in 64..67 {
                    let _ = source.set_block(x, y, z, 0);
                }
            }
        }
        let outcome = apply_bone_meal(&source, [6, 63, 6], grass, &mut rng).unwrap();
        assert!(outcome.changes.len() > 10, "{}", outcome.changes.len());
        assert!(
            outcome
                .changes
                .iter()
                .all(|([_, y, _], _)| (64..=65).contains(y))
        );
        let short = ferrite_data::blocks::default_state("short_grass").unwrap();
        assert!(outcome.changes.iter().any(|(_, s)| *s == short));
        // Nothing grows on grass that is covered by a solid block.
        let stone = ferrite_data::blocks::default_state("stone").unwrap();
        let _ = source.set_block(6, 64, 6, u32::from(stone));
        let before = source.block(6, 64, 6);
        // `GrassBlock.isValidBonemealTarget` refuses a covered grass block, so the meal is not used.
        assert!(apply_bone_meal(&source, [6, 63, 6], grass, &mut rng).is_none());
        assert_eq!(source.block(6, 64, 6), before);
    }

    /// Regression: `GrassBlock.placeBonemealEffect` returns when the biome has no
    /// `can_spawn_from_bone_meal` feature, so the 12.5% roll places nothing instead of short grass.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_grass_flower_roll_without_a_biome_feature_places_nothing() {
        let source = world().await;
        let short = ferrite_data::blocks::default_state("short_grass").unwrap();
        let seed = (0u64..)
            .find(|seed| ferrite_entity::Rng::new(*seed).next_f32() < 0.125)
            .unwrap();
        let mut rng = ferrite_entity::Rng::new(seed);
        assert!(place_on_air(&source, [0, 64, 0], &mut rng, short).is_empty());
        let seed = (0u64..)
            .find(|seed| ferrite_entity::Rng::new(*seed).next_f32() >= 0.125)
            .unwrap();
        let mut rng = ferrite_entity::Rng::new(seed);
        assert_eq!(
            place_on_air(&source, [0, 64, 0], &mut rng, short),
            [([0, 64, 0], short)]
        );
    }

    /// A worldgen host whose data is the real vanilla `data/minecraft`, so bone meal can ask for
    /// the biome's `getBoneMealFeatures` list and place the chosen feature through it.
    struct FlowerHost {
        registry: std::sync::Arc<ferrite_world::RuntimeRegistry>,
        data: std::path::PathBuf,
    }

    impl crate::game::ChunkGenerator for FlowerHost {
        fn generate(
            &self,
            dimension: Dimension,
            _x: i32,
            _z: i32,
        ) -> anyhow::Result<crate::game::Generated> {
            let chunk = super::super::anvil::flat_chunk(&self.registry, 0, dimension)?;
            let light = ferrite_world::LightData {
                sky: vec![ferrite_world::LightSection::Empty; dimension.light_sections()],
                block: vec![ferrite_world::LightSection::Empty; dimension.light_sections()],
            };
            Ok(crate::game::Generated { chunk, light })
        }

        fn spawn_height(&self, _dimension: Dimension, _x: i32, _z: i32) -> anyhow::Result<i32> {
            Ok(65)
        }

        fn locate_biome(
            &self,
            _dimension: Dimension,
            _target: &str,
            _: [i32; 3],
            _radius: i32,
        ) -> anyhow::Result<Option<(i32, i32, i32)>> {
            Ok(None)
        }

        fn worldgen_data(&self) -> Option<std::path::PathBuf> {
            Some(self.data.clone())
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn bone_meal_on_grass_plants_the_biomes_flower_through_the_worldgen_host() {
        let generated =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vanilla/26.3/generated");
        let data = generated.join("data/minecraft");
        if !data.exists() {
            return;
        }
        let registry =
            std::sync::Arc::new(ferrite_world::RuntimeRegistry::load(&generated).unwrap());
        let host = FlowerHost {
            registry: std::sync::Arc::clone(&registry),
            data,
        };
        let source = AnvilChunkSource::new_memory_with_terrain(Some(std::sync::Arc::new(host)));
        while source.get(0, 0, 0).is_none() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let grass = ferrite_data::blocks::default_state("grass_block").unwrap();
        let air = ferrite_data::blocks::default_state("air").unwrap();
        for x in 0..12 {
            for z in 0..12 {
                let _ = source.set_block(x, 64, z, u32::from(grass));
                for y in 65..67 {
                    let _ = source.set_block(x, y, z, u32::from(air));
                }
            }
        }
        let mut rng = ferrite_entity::Rng::new(3);
        let outcome = apply_bone_meal(&source, [6, 64, 6], grass, &mut rng).unwrap();
        let plains = [
            "dandelion",
            "poppy",
            "azure_bluet",
            "oxeye_daisy",
            "cornflower",
            "orange_tulip",
            "red_tulip",
            "pink_tulip",
            "white_tulip",
        ];
        let planted: Vec<_> = outcome
            .changes
            .iter()
            .filter_map(|(at, state)| {
                let (name, _) = ferrite_data::blocks::state(*state)?;
                let short = name.strip_prefix("minecraft:")?;
                plains.contains(&short).then_some((*at, short))
            })
            .collect();
        assert!(
            !planted.is_empty(),
            "no flower among {} changes",
            outcome.changes.len()
        );
        assert!(planted.iter().all(|([_, y, _], _)| *y == 65));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn bone_meal_grows_a_pitcher_crop_one_stage_and_adds_the_upper_half_from_age_three() {
        let source = world().await;
        let mut rng = ferrite_entity::Rng::new(4);
        let id = |age: &str, half: &str| {
            ferrite_data::blocks::state_id("pitcher_crop", &[("age", age), ("half", half)]).unwrap()
        };
        let _ = source.set_block(2, 64, 2, u32::from(id("1", "lower")));
        let grown = apply_bone_meal(&source, [2, 64, 2], id("1", "lower"), &mut rng).unwrap();
        assert_eq!(grown.changes.len(), 1);
        assert_eq!(property(grown.changes[0].1, "age"), Some("2"));
        let grown = apply_bone_meal(&source, [2, 64, 2], id("2", "lower"), &mut rng).unwrap();
        assert_eq!(grown.changes.len(), 2);
        assert_eq!(property(grown.changes[1].1, "half"), Some("upper"));
        // Blocked above: nothing grows.
        let stone = ferrite_data::blocks::default_state("stone").unwrap();
        let _ = source.set_block(5, 65, 5, u32::from(stone));
        assert!(apply_bone_meal(&source, [5, 64, 5], id("2", "lower"), &mut rng).is_none());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn bone_meal_on_a_pitcher_crop_needs_a_cell_for_its_upper_half_in_the_build_height() {
        let source = world().await;
        let mut rng = ferrite_entity::Rng::new(4);
        let id = |age: &str, half: &str| {
            ferrite_data::blocks::state_id("pitcher_crop", &[("age", age), ("half", half)]).unwrap()
        };
        // The overworld tops out at y = 319, so a lower half there can never place its upper half
        // (`canGrow` requires `isInsideBuildHeight(pos.above())`).
        let _ = source.set_block(3, 319, 3, u32::from(id("3", "lower")));
        assert!(
            apply_bone_meal(&source, [3, 319, 3], id("3", "lower"), &mut rng).is_none(),
            "the top of the build height has no cell for the upper half"
        );
        // Inside the build height a full crop still grows into both cells.
        let _ = source.set_block(7, 64, 7, u32::from(id("3", "lower")));
        let grown = apply_bone_meal(&source, [7, 64, 7], id("3", "lower"), &mut rng).unwrap();
        assert_eq!(grown.changes.len(), 2);
        assert_eq!(grown.changes[1].0, [7, 65, 7]);
        assert_eq!(property(grown.changes[1].1, "age"), Some("4"));
        assert_eq!(property(grown.changes[1].1, "half"), Some("upper"));

        // `hasSufficientLight`: a covered crop is too dark even for a single-stage growth.
        let _ = source.set_block(6, 64, 6, u32::from(id("1", "lower")));
        let _ = source.set_block(
            6,
            65,
            6,
            u32::from(ferrite_data::blocks::default_state("stone").unwrap()),
        );
        assert!(
            apply_bone_meal(&source, [6, 64, 6], id("1", "lower"), &mut rng).is_none(),
            "a covered crop has no light"
        );
        let _ = source.set_block(6, 65, 6, 0);
        let grown = apply_bone_meal(&source, [6, 64, 6], id("1", "lower"), &mut rng).unwrap();
        assert_eq!(property(grown.changes[0].1, "age"), Some("2"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn bone_meal_grows_kelp_seagrass_sea_pickle_and_netherrack_to_nylium() {
        let source = world().await;
        let mut rng = ferrite_entity::Rng::new(9);
        let water = ferrite_data::blocks::default_state("water").unwrap();

        let kelp = ferrite_data::blocks::default_state("kelp").unwrap();
        let _ = source.set_block(1, 64, 1, u32::from(kelp));
        let _ = source.set_block(1, 65, 1, u32::from(water));
        let grown_kelp = apply_bone_meal(&source, [1, 64, 1], kelp, &mut rng).unwrap();
        assert_eq!(grown_kelp.changes.len(), 2);
        assert_eq!(
            ferrite_data::blocks::state(grown_kelp.changes[1].1).map(|s| s.0),
            Some("minecraft:kelp")
        );

        let seagrass = ferrite_data::blocks::default_state("seagrass").unwrap();
        let _ = source.set_block(3, 64, 1, u32::from(seagrass));
        let _ = source.set_block(3, 65, 1, u32::from(water));
        let grown_seagrass = apply_bone_meal(&source, [3, 64, 1], seagrass, &mut rng).unwrap();
        assert_eq!(grown_seagrass.changes.len(), 2);
        assert_eq!(property(grown_seagrass.changes[1].1, "half"), Some("upper"));

        let pickle = ferrite_data::blocks::state_id(
            "sea_pickle",
            &[("pickles", "2"), ("waterlogged", "true")],
        )
        .unwrap();
        let _ = source.set_block(5, 64, 1, u32::from(pickle));
        let grown_pickle = apply_bone_meal(&source, [5, 64, 1], pickle, &mut rng).unwrap();
        assert_eq!(property(grown_pickle.changes[0].1, "pickles"), Some("3"));

        let netherrack = ferrite_data::blocks::default_state("netherrack").unwrap();
        let crimson = ferrite_data::blocks::default_state("crimson_nylium").unwrap();
        let _ = source.set_block(10, 64, 10, u32::from(netherrack));
        let _ = source.set_block(11, 64, 10, u32::from(crimson));
        let grown_nylium = apply_bone_meal(&source, [10, 64, 10], netherrack, &mut rng).unwrap();
        assert_eq!(
            ferrite_data::blocks::state(grown_nylium.changes[0].1).map(|s| s.0),
            Some("minecraft:crimson_nylium")
        );
    }
}
