//! Desert pyramids, jungle temples, swamp huts and buried treasure, written from the behaviour of
//! the 26.3 server (`ScatteredFeaturePiece` and its subclasses, `BuriedTreasurePieces`,
//! `DesertPyramidStructure.afterPlace`); no Mojang code or assets.
//!
//! These pieces look for the ground on the blocks as they stand when the first chunk places them,
//! after the lakes and the earlier structures.

use ferrite_data::block_props;
use ferrite_nbt::{Compound, Tag};
use ferrite_world::BlockEntity;
use ferrite_worldgen::random::get_seed;

use super::fortress::{Dir, Legacy};
use super::ore_features::{WorldgenRandom, region_random, set_property};
use super::template_place::{Placed, Site, mob};
use crate::game::structure_template::{Mirror, Rotation, transform_state};

const AIR: &str = "air";

/// Whether `short` (structure id without `minecraft:`) is placed by [`place`] or by the ocean
/// monument.
pub(super) fn has_scattered_structure(short: &str) -> bool {
    matches!(
        short,
        "buried_treasure" | "swamp_hut" | "desert_pyramid" | "jungle_pyramid" | "monument"
    )
}

/// The default state of a block without `minecraft:`, or with some properties in brackets.
fn block(text: &str) -> u16 {
    let (name, properties) = text.split_once('[').unwrap_or((text, "]"));
    let state = ferrite_data::blocks::default_state(&format!("minecraft:{name}")).unwrap_or(0);
    properties
        .trim_end_matches(']')
        .split(',')
        .filter_map(|property| property.split_once('='))
        .fold(state, |state, (key, value)| set_property(state, key, value))
}

fn name_of(state: u16) -> &'static str {
    ferrite_data::blocks::state(state).map_or("", |(name, _)| {
        name.strip_prefix("minecraft:").unwrap_or(name)
    })
}

/// `StructurePiece.isReplaceableByStructures`.
pub(super) fn replaceable_by_structures(state: u16) -> bool {
    matches!(
        name_of(state),
        "air"
            | "cave_air"
            | "void_air"
            | "water"
            | "lava"
            | "bubble_column"
            | "glow_lichen"
            | "seagrass"
            | "tall_seagrass"
    )
}

/// `Direction.Plane.HORIZONTAL.getRandomDirection`.
pub(super) fn random_direction(random: &mut Legacy) -> Dir {
    match random.next_int(4) {
        0 => Dir::North,
        1 => Dir::East,
        2 => Dir::South,
        _ => Dir::West,
    }
}

/// `StructurePiece.getWorldPos` of a piece with these bounds.
pub(super) fn world(b: [i32; 6], dir: Dir, [x, y, z]: [i32; 3]) -> [i32; 3] {
    let (wx, wz) = match dir {
        Dir::North => (b[0] + x, b[5] - z),
        Dir::South => (b[0] + x, b[2] + z),
        Dir::West => (b[3] - z, b[2] + x),
        Dir::East => (b[0] + z, b[2] + x),
    };
    [wx, y + b[1], wz]
}

/// `Util.shuffle`.
fn shuffle<T>(list: &mut [T], random: &mut Legacy) {
    for left in (2..=list.len()).rev() {
        list.swap(left - 1, random.next_int(left as i32) as usize);
    }
}

/// `RandomSource.createThreadLocalInstance(seed).forkPositional().at(pos)`.
fn positional(seed: u64, [x, y, z]: [i32; 3]) -> Legacy {
    let factory = Legacy::new(seed as i64).next_long();
    Legacy::new(get_seed(x, y, z) as i64 ^ factory)
}

/// First free height of a column (`MOTION_BLOCKING_NO_LEAVES`) as the blocks stand now.
fn ground(site: &Site<'_>, x: i32, z: i32) -> i32 {
    let blocks = |y: &i32| {
        block_props::get(site.get([x, *y, z])).heightmaps & block_props::MOTION_BLOCKING_NO_LEAVES
            != 0
    };
    (site.min_y..site.min_y + site.height)
        .rev()
        .find(blocks)
        .map_or(site.min_y, |y| y + 1)
}

/// The height one of these chunks found, if any of them is decorated already.
type SettledHeight<'a> = dyn Fn(&[(i32, i32)]) -> Option<i32> + 'a;

/// What a piece needs besides the blocks.
pub(super) struct Context<'a> {
    pub(super) seed: u64,
    /// Chunk the structure starts in.
    pub(super) start: (i32, i32),
    /// `OCEAN_FLOOR_WG` of a column of the chunk being decorated.
    pub(super) ocean_floor: &'a dyn Fn(i32, i32) -> i32,
    /// The height the piece found in the first chunk that placed it, `None` if this is the first
    /// of these chunks.
    pub(super) settled: &'a SettledHeight<'a>,
    /// The id of a block entity type.
    pub(super) entity_id: &'a dyn Fn(&str) -> Option<u32>,
}

struct Placer<'a, 'b> {
    site: &'a mut Site<'b>,
    random: &'a mut WorldgenRandom,
    context: &'a Context<'a>,
    out: &'a mut Placed,
    bounds: [i32; 6],
    dir: Dir,
}

impl Placer<'_, '_> {
    fn holds(&self, [x, y, z]: [i32; 3]) -> bool {
        let bottom = self.site.min_y;
        (x >> 4, z >> 4) == self.site.chunk && y > bottom && y < bottom + self.site.height
    }

    /// `placeBlock` of a state that faces the way the piece does before it turns.
    fn put_state(&mut self, state: u16, at: [i32; 3]) {
        let pos = world(self.bounds, self.dir, at);
        if self.holds(pos) {
            let (rotation, mirror) = match self.dir {
                Dir::North => (Rotation::None, Mirror::None),
                Dir::South => (Rotation::None, Mirror::LeftRight),
                Dir::West => (Rotation::Clockwise90, Mirror::LeftRight),
                Dir::East => (Rotation::Clockwise90, Mirror::None),
            };
            self.site.set(pos, transform_state(state, rotation, mirror));
            if super::stronghold_blocks::is_shape_checked(state) {
                self.site.around.mark(pos);
            }
        }
    }

    fn put(&mut self, state: &str, at: [i32; 3]) {
        self.put_state(block(state), at);
    }

    fn each(b: [i32; 6]) -> impl Iterator<Item = [i32; 3]> {
        (b[1]..=b[4]).flat_map(move |y| {
            (b[0]..=b[3]).flat_map(move |x| (b[2]..=b[5]).map(move |z| [x, y, z]))
        })
    }

    fn cube(&mut self, b: [i32; 6], state: &str) {
        let state = block(state);
        for at in Self::each(b) {
            self.put_state(state, at);
        }
    }

    /// `generateBox` with different blocks outside and inside.
    fn shell(&mut self, b: [i32; 6], outside: &str, inside: &str) {
        let (outside, inside) = (block(outside), block(inside));
        for at in Self::each(b) {
            let edge = (0..3).any(|axis| at[axis] == b[axis] || at[axis] == b[axis + 3]);
            self.put_state(if edge { outside } else { inside }, at);
        }
    }

    /// `generateBox(.., skipAir)`: only where there is a block already.
    fn replace_solid(&mut self, b: [i32; 6], state: &str) {
        let state = block(state);
        for at in Self::each(b) {
            let pos = world(self.bounds, self.dir, at);
            if self.holds(pos) && !block_props::get(self.site.get(pos)).is_air {
                self.put_state(state, at);
            }
        }
    }

    /// `generateBox` with the jungle temple's `MossStoneSelector`, which draws for every block,
    /// in this chunk or not.
    fn stone(&mut self, b: [i32; 6]) {
        let (plain, mossy) = (block("cobblestone"), block("mossy_cobblestone"));
        for at in Self::each(b) {
            let state = if self.random.next_f32() < 0.4 {
                plain
            } else {
                mossy
            };
            self.put_state(state, at);
        }
    }

    /// `fillColumnDown`.
    fn column_down(&mut self, state: &str, at: [i32; 3]) {
        let state = block(state);
        let mut pos = world(self.bounds, self.dir, at);
        while self.holds(pos)
            && pos[1] > self.site.min_y + 1
            && replaceable_by_structures(self.site.get(pos))
        {
            self.site.set(pos, state);
            pos[1] -= 1;
        }
    }

    /// A block entity at `pos` whose loot comes from `table`.
    fn loot(&mut self, pos: [i32; 3], id: &str, table: &str, seed: i64) {
        let mut data = Compound::new();
        data.insert(
            "LootTable".into(),
            Tag::String(format!("minecraft:{table}")),
        );
        data.insert("LootTableSeed".into(), Tag::Long(seed));
        self.out.block_entities.retain(|(at, _)| *at != pos);
        if let Some(type_id) = (self.context.entity_id)(id) {
            self.out
                .block_entities
                .push((pos, BlockEntity { type_id, data }));
        }
    }

    /// `createChest` with the chest turned away from the walls around it.
    fn chest(&mut self, pos: [i32; 3], table: &str) {
        if !self.holds(pos) || name_of(self.site.get(pos)) == "chest" {
            return;
        }
        let site = &*self.site;
        let chest = crate::game::neighbors::reoriented_chest(block("chest"), pos, |pos| {
            Some(site.get(pos))
        });
        self.site.set(pos, chest);
        let seed = self.random.next_i64();
        self.loot(pos, "minecraft:chest", table, seed);
    }

    /// `createDispenser`.
    fn dispenser(&mut self, at: [i32; 3], facing: &str) {
        let pos = world(self.bounds, self.dir, at);
        if !self.holds(pos) || name_of(self.site.get(pos)) == "dispenser" {
            return;
        }
        self.put(&format!("dispenser[facing={facing}]"), at);
        let seed = self.random.next_i64();
        let table = "chests/jungle_temple_dispenser";
        self.loot(pos, "minecraft:dispenser", table, seed);
    }

    /// A mob that never despawns.
    fn mob(&mut self, id: &str, at: [i32; 3], variant: Option<&str>) {
        let pos = world(self.bounds, self.dir, at);
        if !self.holds(pos) {
            return;
        }
        let mut mob = mob(&format!("minecraft:{id}"), pos);
        if let Some(variant) = variant {
            mob.insert(
                "variant".into(),
                Tag::String(format!("minecraft:{variant}")),
            );
        }
        self.out.spawned.push(mob);
    }
}

/// Places the part of a structure that lies in the chunk of `site`. Returns the height of the
/// piece, for the chunks that place it later.
pub(super) fn place(
    short: &str,
    site: &mut Site<'_>,
    random: &mut WorldgenRandom,
    context: &Context<'_>,
    out: &mut Placed,
) -> Option<i32> {
    let (x, z) = (context.start.0 * 16, context.start.1 * 16);
    if short == "buried_treasure" {
        if context.start == site.chunk {
            buried_treasure([x + 9, z + 9], site, random, context, out);
        }
        return None;
    }
    let mut structure_random =
        Legacy::large_feature_seed(context.seed as i64, context.start.0, context.start.1);
    let dir = random_direction(&mut structure_random);
    let [width, height, depth] = match short {
        "swamp_hut" => [7, 7, 9],
        "desert_pyramid" => [21, 15, 21],
        "jungle_pyramid" => [12, 10, 15],
        _ => return None,
    };
    let (size_x, size_z) = match dir {
        Dir::North | Dir::South => (width, depth),
        Dir::East | Dir::West => (depth, width),
    };
    let chunks: Vec<(i32, i32)> = (z >> 4..=(z + size_z - 1) >> 4)
        .flat_map(|cz| (x >> 4..=(x + size_x - 1) >> 4).map(move |cx| (cx, cz)))
        .collect();
    if !chunks.contains(&site.chunk) {
        return None;
    }
    let columns = || (z..z + size_z).flat_map(|cz| (x..x + size_x).map(move |cx| (cx, cz)));
    // `updateHeightPositionToLowestGroundHeight` draws in every chunk, but only the first keeps
    // the height; the smaller pieces fill one chunk (`updateAverageGroundHeight`).
    let sunk = if short == "desert_pyramid" {
        random.next_i32_bound(3)
    } else {
        0
    };
    let y = (context.settled)(&chunks).unwrap_or_else(|| {
        let heights = columns().map(|(cx, cz)| ground(site, cx, cz));
        if short == "desert_pyramid" {
            heights.min().unwrap_or_default() - sunk
        } else {
            heights.sum::<i32>() / (size_x * size_z)
        }
    });
    let mut placer = Placer {
        site,
        random,
        context,
        out,
        bounds: [x, y, z, x + size_x - 1, y + height - 1, z + size_z - 1],
        dir,
    };
    match short {
        "swamp_hut" => swamp_hut(&mut placer),
        "desert_pyramid" => desert_pyramid(&mut placer),
        _ => jungle_pyramid(&mut placer),
    }
    Some(y)
}

/// `BuriedTreasurePiece.postProcess`.
fn buried_treasure(
    [x, z]: [i32; 2],
    site: &mut Site<'_>,
    random: &mut WorldgenRandom,
    context: &Context<'_>,
    out: &mut Placed,
) {
    let empty =
        |state| block_props::get(state).is_air || matches!(name_of(state), "water" | "lava");
    for y in (site.min_y + 1..=(context.ocean_floor)(x, z)).rev() {
        let below = site.get([x, y - 1, z]);
        if !matches!(
            name_of(below),
            "sandstone" | "stone" | "andesite" | "granite" | "diorite"
        ) {
            continue;
        }
        let here = site.get([x, y, z]);
        let cover = if empty(here) { block("sand") } else { here };
        // `Direction.values()`.
        for [dx, dy, dz] in [
            [0, -1, 0],
            [0, 1, 0],
            [0, 0, -1],
            [0, 0, 1],
            [-1, 0, 0],
            [1, 0, 0],
        ] {
            let side = [x + dx, y + dy, z + dz];
            if empty(site.get(side)) {
                let hangs = dy != 1 && empty(site.get([side[0], side[1] - 1, side[2]]));
                site.set(side, if hangs { below } else { cover });
            }
        }
        let mut placer = Placer {
            site,
            random,
            context,
            out,
            bounds: [x, y, z, x, y, z],
            dir: Dir::South,
        };
        placer.chest([x, y, z], "chests/buried_treasure");
        return;
    }
}

/// `DesertPyramidStructure.afterPlace`: sand over the cellar, five to seven of it suspicious.
fn suspicious_sand(p: &mut Placer<'_, '_>) {
    let mut sand: Vec<[i32; 3]> = Placer::each([14, -3, 11, 18, -1, 15]).collect();
    for y in [-3, -2] {
        sand.extend([[19, y, 13], [13, y, 13], [16, y, 16], [16, y, 10]]);
    }
    let mut sand: Vec<[i32; 3]> = sand
        .into_iter()
        .map(|at| world(p.bounds, p.dir, at))
        .collect();
    // `Vec3i.compareTo`.
    sand.sort_unstable_by_key(|&[x, y, z]| (y, z, x));
    let hide = |p: &mut Placer<'_, '_>, pos: [i32; 3]| {
        if p.holds(pos) {
            p.site.set(pos, block("suspicious_sand"));
            let [x, y, z] = pos.map(i64::from);
            let seed = (x & 0x3FF_FFFF) << 38 | (z & 0x3FF_FFFF) << 12 | y & 0xFFF;
            let table = "archaeology/desert_pyramid";
            p.loot(pos, "minecraft:brushable_block", table, seed);
        }
    };
    let mut roof = positional(p.context.seed, world(p.bounds, p.dir, [14, 0, 11]));
    let (x, z) = (14 + roof.next_int(5), 11 + roof.next_int(5));
    hide(p, world(p.bounds, p.dir, [x, 0, z]));

    let b = p.bounds;
    let centre = [0, 1, 2].map(|axis| b[axis] + (b[axis + 3] - b[axis] + 1) / 2);
    let mut random = positional(p.context.seed, centre);
    shuffle(&mut sand, &mut random);
    let hidden = 5 + random.next_int(3) as usize;
    for (at, pos) in sand.into_iter().enumerate() {
        if at < hidden {
            hide(p, pos);
        } else if p.holds(pos) {
            p.site.set(pos, block("sand"));
        }
    }
}

/// `DesertPyramidPiece.postProcess`.
fn desert_pyramid(p: &mut Placer<'_, '_>) {
    p.cube([0, -4, 0, 20, 0, 20], "sandstone");
    for a in 1..=9 {
        p.cube([a, a, a, 20 - a, a, 20 - a], "sandstone");
        p.cube([a + 1, a, a + 1, 19 - a, a, 19 - a], AIR);
    }
    for a in 0..21 {
        for b in 0..21 {
            p.column_down("sandstone", [a, -5, b]);
        }
    }
    p.shell([0, 0, 0, 4, 9, 4], "sandstone", AIR);
    p.cube([1, 10, 1, 3, 10, 3], "sandstone");
    p.put("sandstone_stairs[facing=north]", [2, 10, 0]);
    p.put("sandstone_stairs[facing=south]", [2, 10, 4]);
    p.put("sandstone_stairs[facing=east]", [0, 10, 2]);
    p.put("sandstone_stairs[facing=west]", [4, 10, 2]);
    p.shell([16, 0, 0, 20, 9, 4], "sandstone", AIR);
    p.cube([17, 10, 1, 19, 10, 3], "sandstone");
    p.put("sandstone_stairs[facing=north]", [18, 10, 0]);
    p.put("sandstone_stairs[facing=south]", [18, 10, 4]);
    p.put("sandstone_stairs[facing=east]", [16, 10, 2]);
    p.put("sandstone_stairs[facing=west]", [20, 10, 2]);
    p.shell([8, 0, 0, 12, 4, 4], "sandstone", AIR);
    p.cube([9, 1, 0, 11, 3, 4], AIR);
    p.put("cut_sandstone", [9, 1, 1]);
    p.put("cut_sandstone", [9, 2, 1]);
    p.put("cut_sandstone", [9, 3, 1]);
    p.put("cut_sandstone", [10, 3, 1]);
    p.put("cut_sandstone", [11, 3, 1]);
    p.put("cut_sandstone", [11, 2, 1]);
    p.put("cut_sandstone", [11, 1, 1]);
    p.shell([4, 1, 1, 8, 3, 3], "sandstone", AIR);
    p.cube([4, 1, 2, 8, 2, 2], AIR);
    p.shell([12, 1, 1, 16, 3, 3], "sandstone", AIR);
    p.cube([12, 1, 2, 16, 2, 2], AIR);
    p.cube([5, 4, 5, 15, 4, 15], "sandstone");
    p.cube([9, 4, 9, 11, 4, 11], AIR);
    p.cube([8, 1, 8, 8, 3, 8], "cut_sandstone");
    p.cube([12, 1, 8, 12, 3, 8], "cut_sandstone");
    p.cube([8, 1, 12, 8, 3, 12], "cut_sandstone");
    p.cube([12, 1, 12, 12, 3, 12], "cut_sandstone");
    p.cube([1, 1, 5, 4, 4, 11], "sandstone");
    p.cube([16, 1, 5, 19, 4, 11], "sandstone");
    p.cube([6, 7, 9, 6, 7, 11], "sandstone");
    p.cube([14, 7, 9, 14, 7, 11], "sandstone");
    p.cube([5, 5, 9, 5, 7, 11], "cut_sandstone");
    p.cube([15, 5, 9, 15, 7, 11], "cut_sandstone");
    p.put(AIR, [5, 5, 10]);
    p.put(AIR, [5, 6, 10]);
    p.put(AIR, [6, 6, 10]);
    p.put(AIR, [15, 5, 10]);
    p.put(AIR, [15, 6, 10]);
    p.put(AIR, [14, 6, 10]);
    p.cube([2, 4, 4, 2, 6, 4], AIR);
    p.cube([18, 4, 4, 18, 6, 4], AIR);
    p.put("sandstone_stairs[facing=north]", [2, 4, 5]);
    p.put("sandstone_stairs[facing=north]", [2, 3, 4]);
    p.put("sandstone_stairs[facing=north]", [18, 4, 5]);
    p.put("sandstone_stairs[facing=north]", [18, 3, 4]);
    p.cube([1, 1, 3, 2, 2, 3], "sandstone");
    p.cube([18, 1, 3, 19, 2, 3], "sandstone");
    p.put("sandstone", [1, 1, 2]);
    p.put("sandstone", [19, 1, 2]);
    p.put("sandstone_slab", [1, 2, 2]);
    p.put("sandstone_slab", [19, 2, 2]);
    p.put("sandstone_stairs[facing=west]", [2, 1, 2]);
    p.put("sandstone_stairs[facing=east]", [18, 1, 2]);
    p.cube([4, 3, 5, 4, 3, 17], "sandstone");
    p.cube([16, 3, 5, 16, 3, 17], "sandstone");
    p.cube([3, 1, 5, 4, 2, 16], AIR);
    p.cube([15, 1, 5, 16, 2, 16], AIR);
    for i in (5..=17).step_by(2) {
        p.put("cut_sandstone", [4, 1, i]);
        p.put("chiseled_sandstone", [4, 2, i]);
        p.put("cut_sandstone", [16, 1, i]);
        p.put("chiseled_sandstone", [16, 2, i]);
    }
    p.put("orange_terracotta", [10, 0, 7]);
    p.put("orange_terracotta", [10, 0, 8]);
    p.put("orange_terracotta", [9, 0, 9]);
    p.put("orange_terracotta", [11, 0, 9]);
    p.put("orange_terracotta", [8, 0, 10]);
    p.put("orange_terracotta", [12, 0, 10]);
    p.put("orange_terracotta", [7, 0, 10]);
    p.put("orange_terracotta", [13, 0, 10]);
    p.put("orange_terracotta", [9, 0, 11]);
    p.put("orange_terracotta", [11, 0, 11]);
    p.put("orange_terracotta", [10, 0, 12]);
    p.put("orange_terracotta", [10, 0, 13]);
    p.put("blue_terracotta", [10, 0, 10]);
    for i in [0, 20] {
        p.put("cut_sandstone", [i, 2, 1]);
        p.put("orange_terracotta", [i, 2, 2]);
        p.put("cut_sandstone", [i, 2, 3]);
        p.put("cut_sandstone", [i, 3, 1]);
        p.put("orange_terracotta", [i, 3, 2]);
        p.put("cut_sandstone", [i, 3, 3]);
        p.put("orange_terracotta", [i, 4, 1]);
        p.put("chiseled_sandstone", [i, 4, 2]);
        p.put("orange_terracotta", [i, 4, 3]);
        p.put("cut_sandstone", [i, 5, 1]);
        p.put("orange_terracotta", [i, 5, 2]);
        p.put("cut_sandstone", [i, 5, 3]);
        p.put("orange_terracotta", [i, 6, 1]);
        p.put("chiseled_sandstone", [i, 6, 2]);
        p.put("orange_terracotta", [i, 6, 3]);
        p.put("orange_terracotta", [i, 7, 1]);
        p.put("orange_terracotta", [i, 7, 2]);
        p.put("orange_terracotta", [i, 7, 3]);
        p.put("cut_sandstone", [i, 8, 1]);
        p.put("cut_sandstone", [i, 8, 2]);
        p.put("cut_sandstone", [i, 8, 3]);
    }
    for i in [2, 18] {
        p.put("cut_sandstone", [i - 1, 2, 0]);
        p.put("orange_terracotta", [i, 2, 0]);
        p.put("cut_sandstone", [i + 1, 2, 0]);
        p.put("cut_sandstone", [i - 1, 3, 0]);
        p.put("orange_terracotta", [i, 3, 0]);
        p.put("cut_sandstone", [i + 1, 3, 0]);
        p.put("orange_terracotta", [i - 1, 4, 0]);
        p.put("chiseled_sandstone", [i, 4, 0]);
        p.put("orange_terracotta", [i + 1, 4, 0]);
        p.put("cut_sandstone", [i - 1, 5, 0]);
        p.put("orange_terracotta", [i, 5, 0]);
        p.put("cut_sandstone", [i + 1, 5, 0]);
        p.put("orange_terracotta", [i - 1, 6, 0]);
        p.put("chiseled_sandstone", [i, 6, 0]);
        p.put("orange_terracotta", [i + 1, 6, 0]);
        p.put("orange_terracotta", [i - 1, 7, 0]);
        p.put("orange_terracotta", [i, 7, 0]);
        p.put("orange_terracotta", [i + 1, 7, 0]);
        p.put("cut_sandstone", [i - 1, 8, 0]);
        p.put("cut_sandstone", [i, 8, 0]);
        p.put("cut_sandstone", [i + 1, 8, 0]);
    }
    p.cube([8, 4, 0, 12, 6, 0], "cut_sandstone");
    p.put(AIR, [8, 6, 0]);
    p.put(AIR, [12, 6, 0]);
    p.put("orange_terracotta", [9, 5, 0]);
    p.put("chiseled_sandstone", [10, 5, 0]);
    p.put("orange_terracotta", [11, 5, 0]);
    p.cube([8, -14, 8, 12, -11, 12], "cut_sandstone");
    p.cube([8, -10, 8, 12, -10, 12], "chiseled_sandstone");
    p.cube([8, -9, 8, 12, -9, 12], "cut_sandstone");
    p.cube([8, -8, 8, 12, -1, 12], "sandstone");
    p.cube([9, -11, 9, 11, -1, 11], AIR);
    p.put("stone_pressure_plate", [10, -11, 10]);
    p.shell([9, -13, 9, 11, -13, 11], "tnt", AIR);
    p.put(AIR, [8, -11, 10]);
    p.put(AIR, [8, -10, 10]);
    p.put("chiseled_sandstone", [7, -10, 10]);
    p.put("cut_sandstone", [7, -11, 10]);
    p.put(AIR, [12, -11, 10]);
    p.put(AIR, [12, -10, 10]);
    p.put("chiseled_sandstone", [13, -10, 10]);
    p.put("cut_sandstone", [13, -11, 10]);
    p.put(AIR, [10, -11, 8]);
    p.put(AIR, [10, -10, 8]);
    p.put("chiseled_sandstone", [10, -10, 7]);
    p.put("cut_sandstone", [10, -11, 7]);
    p.put(AIR, [10, -11, 12]);
    p.put(AIR, [10, -10, 12]);
    p.put("chiseled_sandstone", [10, -10, 13]);
    p.put("cut_sandstone", [10, -11, 13]);
    for [x, z] in [[10, 8], [12, 10], [10, 12], [8, 10]] {
        let pos = world(p.bounds, p.dir, [x, -11, z]);
        p.chest(pos, "chests/desert_pyramid");
    }
    desert_cellar(p);
    suspicious_sand(p);
}

/// `DesertPyramidPiece.addCellar`.
fn desert_cellar(p: &mut Placer<'_, '_>) {
    p.put("sandstone_stairs[facing=west]", [13, -1, 17]);
    p.put("sandstone_stairs[facing=west]", [14, -2, 17]);
    p.put("sandstone_stairs[facing=west]", [15, -3, 17]);
    // `WorldGenRegion.getRandom`, not the random of the structure.
    let mut region = region_random(p.context.seed, p.site.chunk);
    let (left, right) = if region.next_u64() & 1 != 0 {
        ("sand", "sandstone")
    } else {
        ("sandstone", "sand")
    };
    p.put("sand", [12, 0, 17]);
    p.put("sand", [13, 0, 17]);
    p.put("sand", [14, 0, 17]);
    p.put("sand", [15, 0, 17]);
    p.put("sand", [16, 0, 17]);
    p.put("sand", [14, -1, 17]);
    p.put(left, [15, -1, 17]);
    p.put(right, [16, -1, 17]);
    p.put("sand", [15, -2, 17]);
    p.put("sandstone", [16, -2, 17]);
    p.put("sand", [16, -3, 17]);
    p.replace_solid([13, -3, 10, 13, -3, 15], "cut_sandstone");
    p.replace_solid([19, -3, 10, 19, -3, 15], "cut_sandstone");
    p.replace_solid([13, -3, 10, 19, -3, 11], "cut_sandstone");
    p.replace_solid([13, -3, 16, 19, -3, 16], "cut_sandstone");
    p.replace_solid([13, -2, 10, 13, -2, 15], "chiseled_sandstone");
    p.replace_solid([19, -2, 10, 19, -2, 15], "chiseled_sandstone");
    p.replace_solid([13, -2, 10, 19, -2, 11], "chiseled_sandstone");
    p.replace_solid([13, -2, 16, 19, -2, 16], "chiseled_sandstone");
    p.replace_solid([13, -1, 10, 13, -1, 15], "cut_sandstone");
    p.replace_solid([19, -1, 10, 19, -1, 15], "cut_sandstone");
    p.replace_solid([13, -1, 10, 19, -1, 11], "cut_sandstone");
    p.replace_solid([13, -1, 16, 19, -1, 16], "cut_sandstone");
    // `placeCollapsedRoof`.
    for x in 14..=18 {
        for z in 11..=15 {
            let state = if region.next_f32() < 0.33 {
                "sandstone"
            } else {
                "sand"
            };
            p.put(state, [x, 0, z]);
        }
    }
    p.put("blue_terracotta", [16, -4, 13]);
    p.put("orange_terracotta", [17, -4, 12]);
    p.put("orange_terracotta", [17, -4, 14]);
    p.put("orange_terracotta", [15, -4, 12]);
    p.put("orange_terracotta", [15, -4, 14]);
    p.put("orange_terracotta", [18, -4, 13]);
    p.put("orange_terracotta", [14, -4, 13]);
    p.put("orange_terracotta", [16, -4, 15]);
    p.put("orange_terracotta", [16, -4, 11]);
    p.put("orange_terracotta", [19, -4, 13]);
    p.put("cut_sandstone", [20, -3, 13]);
    p.put("chiseled_sandstone", [20, -2, 13]);
    p.put("orange_terracotta", [13, -4, 13]);
    p.put("cut_sandstone", [12, -3, 13]);
    p.put("chiseled_sandstone", [12, -2, 13]);
    p.put("orange_terracotta", [16, -4, 16]);
    p.put("orange_terracotta", [16, -4, 10]);
    p.put("cut_sandstone", [16, -3, 9]);
    p.put("chiseled_sandstone", [16, -2, 9]);
}

/// `JungleTemplePiece.postProcess`.
fn jungle_pyramid(p: &mut Placer<'_, '_>) {
    p.stone([0, -4, 0, 11, 0, 14]);
    p.stone([2, 1, 2, 9, 2, 2]);
    p.stone([2, 1, 12, 9, 2, 12]);
    p.stone([2, 1, 3, 2, 2, 11]);
    p.stone([9, 1, 3, 9, 2, 11]);
    p.stone([1, 3, 1, 10, 6, 1]);
    p.stone([1, 3, 13, 10, 6, 13]);
    p.stone([1, 3, 2, 1, 6, 12]);
    p.stone([10, 3, 2, 10, 6, 12]);
    p.stone([2, 3, 2, 9, 3, 12]);
    p.stone([2, 6, 2, 9, 6, 12]);
    p.stone([3, 7, 3, 8, 7, 11]);
    p.stone([4, 8, 4, 7, 8, 10]);
    p.cube([3, 1, 3, 8, 2, 11], AIR);
    p.cube([4, 3, 6, 7, 3, 9], AIR);
    p.cube([2, 4, 2, 9, 5, 12], AIR);
    p.cube([4, 6, 5, 7, 6, 9], AIR);
    p.cube([5, 7, 6, 6, 7, 8], AIR);
    p.cube([5, 1, 2, 6, 2, 2], AIR);
    p.cube([5, 2, 12, 6, 2, 12], AIR);
    p.cube([5, 5, 1, 6, 5, 1], AIR);
    p.cube([5, 5, 13, 6, 5, 13], AIR);
    p.put(AIR, [1, 5, 5]);
    p.put(AIR, [10, 5, 5]);
    p.put(AIR, [1, 5, 9]);
    p.put(AIR, [10, 5, 9]);
    for a in (0..=14).step_by(14) {
        p.stone([2, 4, a, 2, 5, a]);
        p.stone([4, 4, a, 4, 5, a]);
        p.stone([7, 4, a, 7, 5, a]);
        p.stone([9, 4, a, 9, 5, a]);
    }
    p.stone([5, 6, 0, 6, 6, 0]);
    for a in (0..=11).step_by(11) {
        for b in (2..=12).step_by(2) {
            p.stone([a, 4, b, a, 5, b]);
        }
        p.stone([a, 6, 5, a, 6, 5]);
        p.stone([a, 6, 9, a, 6, 9]);
    }
    p.stone([2, 7, 2, 2, 9, 2]);
    p.stone([9, 7, 2, 9, 9, 2]);
    p.stone([2, 7, 12, 2, 9, 12]);
    p.stone([9, 7, 12, 9, 9, 12]);
    p.stone([4, 9, 4, 4, 9, 4]);
    p.stone([7, 9, 4, 7, 9, 4]);
    p.stone([4, 9, 10, 4, 9, 10]);
    p.stone([7, 9, 10, 7, 9, 10]);
    p.stone([5, 9, 7, 6, 9, 7]);
    p.put("cobblestone_stairs[facing=north]", [5, 9, 6]);
    p.put("cobblestone_stairs[facing=north]", [6, 9, 6]);
    p.put("cobblestone_stairs[facing=south]", [5, 9, 8]);
    p.put("cobblestone_stairs[facing=south]", [6, 9, 8]);
    p.put("cobblestone_stairs[facing=north]", [4, 0, 0]);
    p.put("cobblestone_stairs[facing=north]", [5, 0, 0]);
    p.put("cobblestone_stairs[facing=north]", [6, 0, 0]);
    p.put("cobblestone_stairs[facing=north]", [7, 0, 0]);
    p.put("cobblestone_stairs[facing=north]", [4, 1, 8]);
    p.put("cobblestone_stairs[facing=north]", [4, 2, 9]);
    p.put("cobblestone_stairs[facing=north]", [4, 3, 10]);
    p.put("cobblestone_stairs[facing=north]", [7, 1, 8]);
    p.put("cobblestone_stairs[facing=north]", [7, 2, 9]);
    p.put("cobblestone_stairs[facing=north]", [7, 3, 10]);
    p.stone([4, 1, 9, 4, 1, 9]);
    p.stone([7, 1, 9, 7, 1, 9]);
    p.stone([4, 1, 10, 7, 2, 10]);
    p.stone([5, 4, 5, 6, 4, 5]);
    p.put("cobblestone_stairs[facing=east]", [4, 4, 5]);
    p.put("cobblestone_stairs[facing=west]", [7, 4, 5]);
    for i in 0..4 {
        p.put("cobblestone_stairs[facing=south]", [5, -i, 6 + i]);
        p.put("cobblestone_stairs[facing=south]", [6, -i, 6 + i]);
        p.cube([5, -i, 7 + i, 6, -i, 9 + i], AIR);
    }
    p.cube([1, -3, 12, 10, -1, 13], AIR);
    p.cube([1, -3, 1, 3, -1, 13], AIR);
    p.cube([1, -3, 1, 9, -1, 5], AIR);
    for i in (1..=13).step_by(2) {
        p.stone([1, -3, i, 1, -2, i]);
    }
    for i in (2..=12).step_by(2) {
        p.stone([1, -1, i, 3, -1, i]);
    }
    p.stone([2, -2, 1, 5, -2, 1]);
    p.stone([7, -2, 1, 9, -2, 1]);
    p.stone([6, -3, 1, 6, -3, 1]);
    p.stone([6, -1, 1, 6, -1, 1]);
    p.put("tripwire_hook[facing=east,attached=true]", [1, -3, 8]);
    p.put("tripwire_hook[facing=west,attached=true]", [4, -3, 8]);
    p.put("tripwire[east=true,west=true,attached=true]", [2, -3, 8]);
    p.put("tripwire[east=true,west=true,attached=true]", [3, -3, 8]);
    p.put("redstone_wire[north=side,south=side]", [5, -3, 7]);
    p.put("redstone_wire[north=side,south=side]", [5, -3, 6]);
    p.put("redstone_wire[north=side,south=side]", [5, -3, 5]);
    p.put("redstone_wire[north=side,south=side]", [5, -3, 4]);
    p.put("redstone_wire[north=side,south=side]", [5, -3, 3]);
    p.put("redstone_wire[north=side,south=side]", [5, -3, 2]);
    p.put("redstone_wire[north=side,west=side]", [5, -3, 1]);
    p.put("redstone_wire[east=side,west=side]", [4, -3, 1]);
    p.put("mossy_cobblestone", [3, -3, 1]);
    p.dispenser([3, -2, 1], "north");
    p.put("vine[south=true]", [3, -2, 2]);
    p.put("tripwire_hook[facing=north,attached=true]", [7, -3, 1]);
    p.put("tripwire_hook[facing=south,attached=true]", [7, -3, 5]);
    p.put("tripwire[north=true,south=true,attached=true]", [7, -3, 2]);
    p.put("tripwire[north=true,south=true,attached=true]", [7, -3, 3]);
    p.put("tripwire[north=true,south=true,attached=true]", [7, -3, 4]);
    p.put("redstone_wire[east=side,west=side]", [8, -3, 6]);
    p.put("redstone_wire[west=side,south=side]", [9, -3, 6]);
    p.put("redstone_wire[north=side,south=up]", [9, -3, 5]);
    p.put("mossy_cobblestone", [9, -3, 4]);
    p.put("redstone_wire[north=side,south=side]", [9, -2, 4]);
    p.dispenser([9, -2, 3], "west");
    p.put("vine[east=true]", [8, -1, 3]);
    p.put("vine[east=true]", [8, -2, 3]);
    p.chest(world(p.bounds, p.dir, [8, -3, 3]), "chests/jungle_temple");
    p.put("mossy_cobblestone", [9, -3, 2]);
    p.put("mossy_cobblestone", [8, -3, 1]);
    p.put("mossy_cobblestone", [4, -3, 5]);
    p.put("mossy_cobblestone", [5, -2, 5]);
    p.put("mossy_cobblestone", [5, -1, 5]);
    p.put("mossy_cobblestone", [6, -3, 5]);
    p.put("mossy_cobblestone", [7, -2, 5]);
    p.put("mossy_cobblestone", [7, -1, 5]);
    p.put("mossy_cobblestone", [8, -3, 5]);
    p.stone([9, -1, 1, 9, -1, 5]);
    p.cube([8, -3, 8, 10, -1, 10], AIR);
    p.put("chiseled_stone_bricks", [8, -2, 11]);
    p.put("chiseled_stone_bricks", [9, -2, 11]);
    p.put("chiseled_stone_bricks", [10, -2, 11]);
    p.put("lever[facing=north,face=wall]", [8, -2, 12]);
    p.put("lever[facing=north,face=wall]", [9, -2, 12]);
    p.put("lever[facing=north,face=wall]", [10, -2, 12]);
    p.stone([8, -3, 8, 8, -3, 10]);
    p.stone([10, -3, 8, 10, -3, 10]);
    p.put("mossy_cobblestone", [10, -2, 9]);
    p.put("redstone_wire[north=side,south=side]", [8, -2, 9]);
    p.put("redstone_wire[north=side,south=side]", [8, -2, 10]);
    p.put(
        "redstone_wire[north=side,south=side,east=side,west=side]",
        [10, -1, 9],
    );
    p.put("sticky_piston[facing=up]", [9, -2, 8]);
    p.put("sticky_piston[facing=west]", [10, -2, 8]);
    p.put("sticky_piston[facing=west]", [10, -1, 8]);
    p.put("repeater[facing=north]", [10, -2, 10]);
    p.chest(world(p.bounds, p.dir, [9, -3, 10]), "chests/jungle_temple");
}

/// `SwampHutPiece.postProcess`.
fn swamp_hut(p: &mut Placer<'_, '_>) {
    p.cube([1, 1, 1, 5, 1, 7], "spruce_planks");
    p.cube([1, 4, 2, 5, 4, 7], "spruce_planks");
    p.cube([2, 1, 0, 4, 1, 0], "spruce_planks");
    p.cube([2, 2, 2, 3, 3, 2], "spruce_planks");
    p.cube([1, 2, 3, 1, 3, 6], "spruce_planks");
    p.cube([5, 2, 3, 5, 3, 6], "spruce_planks");
    p.cube([2, 2, 7, 4, 3, 7], "spruce_planks");
    p.cube([1, 0, 2, 1, 3, 2], "oak_log");
    p.cube([5, 0, 2, 5, 3, 2], "oak_log");
    p.cube([1, 0, 7, 1, 3, 7], "oak_log");
    p.cube([5, 0, 7, 5, 3, 7], "oak_log");
    p.put("oak_fence", [2, 3, 2]);
    p.put("oak_fence", [3, 3, 7]);
    p.put(AIR, [1, 3, 4]);
    p.put(AIR, [5, 3, 4]);
    p.put(AIR, [5, 3, 5]);
    p.put("potted_red_mushroom", [1, 3, 5]);
    p.put("crafting_table", [3, 2, 6]);
    p.put("cauldron", [4, 2, 6]);
    p.put("oak_fence", [1, 2, 1]);
    p.put("oak_fence", [5, 2, 1]);
    p.cube([0, 4, 1, 6, 4, 1], "spruce_stairs[facing=north]");
    p.cube([0, 4, 2, 0, 4, 7], "spruce_stairs[facing=east]");
    p.cube([6, 4, 2, 6, 4, 7], "spruce_stairs[facing=west]");
    p.cube([0, 4, 8, 6, 4, 8], "spruce_stairs[facing=south]");
    p.put("spruce_stairs[facing=north,shape=outer_right]", [0, 4, 1]);
    p.put("spruce_stairs[facing=north,shape=outer_left]", [6, 4, 1]);
    p.put("spruce_stairs[facing=south,shape=outer_left]", [0, 4, 8]);
    p.put("spruce_stairs[facing=south,shape=outer_right]", [6, 4, 8]);
    for i in (2..=7).step_by(5) {
        for x in (1..=5).step_by(4) {
            p.column_down("oak_log", [x, -1, i]);
        }
    }
    p.mob("witch", [2, 2, 5], None);
    p.mob("cat", [2, 2, 5], Some("all_black"));
}

#[cfg(test)]
mod tests {
    use super::super::ore_features::{Tile, decoration_random};
    use super::*;

    /// Places `short`, which starts in chunk (0, 0), in that chunk on sand that ends below y 60.
    fn placed(short: &str) -> (Vec<u16>, Placed, Option<i32>) {
        let air = block(AIR);
        let mut blocks = vec![air; 96 * 256];
        blocks[..55 * 256].fill(block("stone"));
        blocks[55 * 256..60 * 256].fill(block("sand"));
        let around = Tile::new((0, 0), 0, 96);
        for (x, z) in (-16..32).flat_map(|x| (-16..32).map(move |z| (x, z))) {
            for y in 0..96 {
                around.set(x, y, z, blocks[y as usize * 256]);
            }
        }
        let mut site = Site {
            chunk: (0, 0),
            min_y: 0,
            height: 96,
            blocks: &mut blocks,
            around: &around,
            air,
        };
        let context = Context {
            seed: 777,
            start: (0, 0),
            ocean_floor: &|_, _| 60,
            settled: &|_| None,
            entity_id: &|_| Some(1),
        };
        let mut out = Placed::default();
        let mut random = decoration_random(777, 0, 0, 0, 4);
        let height = place(short, &mut site, &mut random, &context, &mut out);
        (blocks, out, height)
    }

    fn count(blocks: &[u16], name: &str) -> usize {
        blocks
            .iter()
            .filter(|&&state| name_of(state) == name)
            .count()
    }

    #[test]
    fn buried_treasure_is_one_chest_in_the_ground() {
        let (blocks, out, _) = placed("buried_treasure");
        assert_eq!(count(&blocks, "chest"), 1);
        let [(pos, chest)] = &out.block_entities[..] else {
            panic!("one chest");
        };
        assert_eq!([pos[0], pos[2]], [9, 9]);
        let table = Tag::String("minecraft:chests/buried_treasure".into());
        assert_eq!(chest.data.get("LootTable"), Some(&table));
    }

    #[test]
    fn a_swamp_hut_stands_on_legs_with_its_witch_and_cat() {
        let (blocks, out, _) = placed("swamp_hut");
        assert_eq!(count(&blocks, "cauldron"), 1);
        assert_eq!(count(&blocks, "crafting_table"), 1);
        assert_eq!(count(&blocks, "potted_red_mushroom"), 1);
        // The four corners of the roof.
        let corners = blocks.iter().filter(|&&state| {
            let (name, props) = ferrite_data::blocks::state(state).unwrap();
            name == "minecraft:spruce_stairs"
                && props
                    .iter()
                    .any(|(k, v)| *k == "shape" && v.starts_with("outer"))
        });
        assert_eq!(corners.count(), 4);
        assert_eq!(out.spawned.len(), 2);
    }

    #[test]
    fn a_desert_pyramid_hides_chests_and_suspicious_sand() {
        let (blocks, out, height) = placed("desert_pyramid");
        assert!(height.is_some(), "the first chunk settles the height");
        assert!(count(&blocks, "sandstone") > 500);
        assert!(count(&blocks, "tnt") > 0);
        assert!(!out.block_entities.is_empty());
    }

    #[test]
    fn a_jungle_temple_is_mossy_and_has_its_traps() {
        let (blocks, out, _) = placed("jungle_pyramid");
        assert!(count(&blocks, "mossy_cobblestone") > count(&blocks, "cobblestone"));
        assert_eq!(count(&blocks, "sticky_piston"), 3);
        assert!(!out.block_entities.is_empty());
    }

    /// A structure only writes to the chunks its pieces are in.
    #[test]
    fn nothing_is_placed_in_a_chunk_the_piece_does_not_reach() {
        let mut blocks = vec![block("stone"); 96 * 256];
        let around = Tile::new((3, 3), 0, 96);
        let mut site = Site {
            chunk: (3, 3),
            min_y: 0,
            height: 96,
            blocks: &mut blocks,
            around: &around,
            air: block(AIR),
        };
        let context = Context {
            seed: 777,
            start: (0, 0),
            ocean_floor: &|_, _| 60,
            settled: &|_| None,
            entity_id: &|_| Some(1),
        };
        let mut out = Placed::default();
        let mut random = decoration_random(777, 3, 3, 0, 4);
        for short in [
            "buried_treasure",
            "swamp_hut",
            "desert_pyramid",
            "jungle_pyramid",
        ] {
            place(short, &mut site, &mut random, &context, &mut out);
        }
        // The monument is 58 blocks wide around the middle of its chunk.
        super::super::ocean_monument::place(&mut site, &mut random, 777, 0, 0);
        assert_eq!(count(&blocks, "stone"), blocks.len());
    }
}
