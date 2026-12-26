//! Places the template pieces of ruined portals, nether fossils, shipwrecks, igloos, ocean ruins,
//! mansions and end cities, after `TemplateStructurePiece.postProcess`,
//! `StructureTemplate.placeInWorld` and the piece classes of 26.3. Written from the behaviour of the
//! server; no Mojang code or assets.
//!
//! Callers: `rust_gen` while it decorates a chunk. A piece is placed once per chunk it touches, on
//! the blocks as they stand then: some pieces look for their height there, blocks in water become
//! waterlogged, and fences or stairs around the piece take their new shape.

use std::sync::{Arc, OnceLock};

use ferrite_data::block_props::{self, FluidKind};
use ferrite_nbt::{Compound, List, Tag};
use ferrite_world::BlockEntity;
use ferrite_worldgen::random::get_seed;

use super::ShardedOnceCache;
use super::fortress::Legacy;
use super::ore_features::{Tile, WorldgenRandom, is_water_source, set_property};
use super::pieces::{self, PieceKind, TemplatePiece};
use super::structure_blocks::{capped_order, waterlog};
use crate::game::neighbors::{
    BlockWorld, GeneratedWorld, full_block, post_process_shape, update_shapes_around,
};
use crate::game::structure_template::{Mirror, Rotation, Template, transform_state};

/// The blocks a decoration may change: its own chunk and the eight around it.
pub(super) struct Site<'a> {
    pub(super) chunk: (i32, i32),
    pub(super) min_y: i32,
    pub(super) height: i32,
    pub(super) blocks: &'a mut [u16],
    pub(super) around: &'a Tile,
    pub(super) air: u16,
}

impl Site<'_> {
    fn index(&self, [x, y, z]: [i32; 3]) -> Option<usize> {
        ((x >> 4, z >> 4) == self.chunk && self.holds(y))
            .then(|| ((y - self.min_y) * 256 + (z & 15) * 16 + (x & 15)) as usize)
    }

    fn holds(&self, y: i32) -> bool {
        (self.min_y..self.min_y + self.height).contains(&y)
    }

    /// `WorldGenRegion.getBlockState`: air outside the build height.
    pub(super) fn get(&self, pos: [i32; 3]) -> u16 {
        match self.index(pos) {
            Some(at) => self.blocks[at],
            None if self.holds(pos[1]) => {
                let [x, y, z] = pos;
                self.around.get(x, y, z).unwrap_or(self.air)
            }
            None => self.air,
        }
    }

    pub(super) fn set(&mut self, pos: [i32; 3], state: u16) {
        match self.index(pos) {
            Some(at) => self.blocks[at] = state,
            None => self.around.set(pos[0], pos[1], pos[2], state),
        }
    }
}

impl BlockWorld for Site<'_> {
    fn block(&self, x: i32, y: i32, z: i32) -> Option<u16> {
        Some(self.get([x, y, z]))
    }
}

impl GeneratedWorld for Site<'_> {
    fn put(&mut self, pos: [i32; 3], state: u16) {
        self.set(pos, state);
    }
}

/// What placing pieces leaves besides blocks.
#[derive(Default)]
pub(super) struct Placed {
    pub(super) block_entities: Vec<([i32; 3], BlockEntity)>,
    /// Mobs and item frames, as saved NBT.
    pub(super) spawned: Vec<Compound>,
    /// Air that took the place of ocean water: the water flows back once the chunk ticks.
    pub(super) drained: Vec<[i32; 3]>,
}

/// The surroundings of a piece that do not change while it is placed.
pub(super) struct Context<'a> {
    pub(super) seed: u64,
    pub(super) sea_level: i32,
    /// The first free height of a column in a worldgen heightmap, of the ocean floor if `true`.
    pub(super) height: &'a dyn Fn(i32, i32, bool) -> i32,
    /// The random numbers of the first chunk that places the piece, unless that is this one.
    pub(super) first_random: Option<WorldgenRandom>,
    /// The id of a block entity type.
    pub(super) entity_id: &'a dyn Fn(&str) -> Option<u32>,
}

struct Block {
    pos: [i32; 3],
    state: u16,
    nbt: Option<Compound>,
}

fn state_of(name: &str) -> u16 {
    ferrite_data::blocks::default_state(name).unwrap_or(0)
}

fn name_of(state: u16) -> &'static str {
    ferrite_data::blocks::state(state).map_or("", |(name, _)| {
        name.strip_prefix("minecraft:").unwrap_or(name)
    })
}

fn is_air(state: u16) -> bool {
    block_props::get(state).is_air
}

/// Whether the state holds a full source of any fluid.
fn is_source(state: u16) -> bool {
    matches!(
        block_props::get(state).fluid,
        Some((FluidKind::Water | FluidKind::Lava, ..))
    )
}

fn holds_water(state: u16) -> bool {
    matches!(
        block_props::get(state).fluid,
        Some((FluidKind::Water | FluidKind::FlowingWater, ..))
    )
}

fn in_tag(tag: &str, state: u16) -> bool {
    ferrite_data::blocks::state(state).is_some_and(|(name, _)| {
        crate::game::block_tags::members(tag).is_some_and(|members| members.contains(name))
    })
}

/// `LiquidBlockContainer.placeLiquid` for the fluid of `fluid_of`.
fn place_liquid(state: u16, fluid_of: u16) -> u16 {
    if is_water_source(fluid_of) {
        waterlog(state)
    } else {
        state
    }
}

pub(super) fn template(location: &str) -> Option<Arc<Template>> {
    type Cache = ShardedOnceCache<String, Option<Arc<Template>>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();
    CACHE
        .get_or_init(|| ShardedOnceCache::new(2048))
        .slot(location.to_owned())
        .get_or_init(|| Template::load(location).map(Arc::new))
        .clone()
}

/// `TemplateStructurePiece.postProcess` of one piece for the chunk of `site`.
pub(super) fn place_piece(
    piece: &TemplatePiece,
    site: &mut Site<'_>,
    random: &mut WorldgenRandom,
    context: &mut Context<'_>,
    out: &mut Placed,
) {
    let Some(template) = template(&piece.location) else {
        return;
    };
    let origin = origin_of(piece, &template, site, random, context);
    let relative = |local| {
        let at = pieces::transform(local, piece.mirror, piece.rotation, piece.pivot);
        [0, 1, 2].map(|axis| origin[axis] + at[axis])
    };
    // Portals and fossils widen the box they may write to by their own.
    let whole = matches!(
        piece.kind,
        PieceKind::RuinedPortal | PieceKind::NetherFossil
    );
    let (chunk, min_y, height) = (site.chunk, site.min_y, site.height);
    let writable = |[x, y, z]: [i32; 3]| {
        (whole || (x >> 4, z >> 4) == chunk) && y > min_y && y < min_y + height
    };
    // `StructurePlaceSettings.getRandomPalette`.
    let palette = match template.palette_count() {
        0 | 1 => 0,
        n => Legacy::new(get_seed(origin[0], origin[1], origin[2]) as i64).next_int(n as i32),
    } as usize;

    let mut blocks = processed(
        piece,
        &template,
        palette,
        site,
        context.seed,
        origin,
        &relative,
    );
    blocks.retain(|block| writable(block.pos));
    if piece.kind == PieceKind::RuinedPortal && !piece.air_pocket {
        out.drained.extend(
            blocks
                .iter()
                .filter(|b| is_air(b.state) && is_water_source(site.get(b.pos)))
                .map(|b| b.pos),
        );
    }
    let mirror = match piece.mirror {
        1 => Mirror::LeftRight,
        2 => Mirror::FrontBack,
        _ => Mirror::None,
    };
    let rotation = Rotation::from_steps(piece.rotation);
    for block in &mut blocks {
        block.state = transform_state(block.state, rotation, mirror);
    }
    let waterlogs = piece.kind != PieceKind::Igloo;
    place_blocks(&blocks, site, random, waterlogs, context, out);
    for block in blocks
        .iter()
        .filter(|b| super::ore_features::is_fungus(b.state))
    {
        site.around.mark(block.pos);
    }

    if !matches!(piece.kind, PieceKind::Mansion | PieceKind::EndCity { .. }) {
        place_entities(piece, &template, origin, rotation, mirror, chunk, out);
    }
    for (local, state, nbt) in template.raw_blocks() {
        let pos = relative(local);
        if name_of(state) != "structure_block" || !writable(pos) {
            continue;
        }
        if let Some(Tag::String(metadata)) = nbt.and_then(|nbt| nbt.get("metadata"))
            && nbt.is_some_and(|nbt| nbt.get("mode") == Some(&Tag::String("DATA".into())))
        {
            place_marker(piece, metadata, pos, site, random, context, out);
        }
    }
    for &(local, state) in template.jigsaws() {
        let pos = relative(local);
        if writable(pos) {
            site.set(pos, state);
        }
    }
    match piece.kind {
        PieceKind::Igloo if piece.location == "igloo/top" => {
            let pos = relative([3, 0, 5]);
            let below = site.get([pos[0], pos[1] - 1, pos[2]]);
            if !is_air(below) && name_of(below) != "ladder" {
                site.set(pos, state_of("minecraft:snow_block"));
            }
        }
        PieceKind::NetherFossil => place_dried_ghast(piece, site, context.seed),
        PieceKind::RuinedPortal => {
            // `getSurfaceY`.
            let surface = |x, z| (context.height)(x, z, piece.ocean_floor) - 1;
            pieces::spread_ruined_portal(piece, site, random, surface);
        }
        _ => {}
    }
}

/// Where the template goes: some pieces only find their height when they are placed.
fn origin_of(
    piece: &TemplatePiece,
    template: &Template,
    site: &Site<'_>,
    random: &mut WorldgenRandom,
    context: &mut Context<'_>,
) -> [i32; 3] {
    let [x, y, z] = piece.origin;
    let size = template.size;
    let y = match piece.kind {
        PieceKind::Shipwreck { beached } => {
            let (mut lowest, mut sum) = (site.min_y + site.height, 0);
            for column_z in z..z + size[2] {
                for column_x in x..x + size[0] {
                    let height = (context.height)(column_x, column_z, !beached);
                    lowest = lowest.min(height);
                    sum += height;
                }
            }
            if beached {
                let first = context.first_random.as_mut().unwrap_or(random);
                lowest - size[1] / 2 - first.next_i32_bound(3)
            } else {
                sum / (size[0] * size[2])
            }
        }
        PieceKind::Igloo => {
            // `IglooPieces.OFFSETS`.
            let offset = match piece.location.as_str() {
                "igloo/middle" => [2, 4],
                "igloo/bottom" => [0, -2],
                _ => [0, 0],
            };
            let entrance = [3 - offset[0], 0, -offset[1]];
            let at = pieces::transform(entrance, piece.mirror, piece.rotation, piece.pivot);
            y + (context.height)(x + at[0], z + at[2], false) - 90 - 1
        }
        PieceKind::OceanRuin { .. } => {
            let floor = (context.height)(x, z, true);
            let corner = [size[0] - 1, 0, size[2] - 1];
            let corner = pieces::transform(corner, 0, piece.rotation, [0, 0]);
            ruin_height(site, [x, floor, z], [x + corner[0], z + corner[2]])
        }
        _ => y,
    };
    [x, y, z]
}

/// `OceanRuinPiece.getHeight`: the lowest ground under the ruin if most of it would float.
fn ruin_height(site: &Site<'_>, [x, y, z]: [i32; 3], corner: [i32; 2]) -> i32 {
    let mut lowest = 512;
    let base = y - 1;
    let mut floating = 0;
    for column_x in x.min(corner[0])..=x.max(corner[0]) {
        for column_z in z.min(corner[1])..=z.max(corner[1]) {
            let mut at = base;
            while at > site.min_y + 1 && {
                let state = site.get([column_x, at, column_z]);
                is_air(state) || holds_water(state) || in_tag("minecraft:ice", state)
            } {
                at -= 1;
            }
            lowest = lowest.min(at);
            floating += i32::from(at < base - 2);
        }
    }
    let span = (x - corner[0]).abs();
    if base - lowest > 2 && floating > span - 2 {
        lowest + 1
    } else {
        y
    }
}

/// `StructureTemplate.processBlockInfos` with the processors of the piece.
fn processed(
    piece: &TemplatePiece,
    template: &Template,
    palette: usize,
    site: &Site<'_>,
    seed: u64,
    origin: [i32; 3],
    relative: &dyn Fn([i32; 3]) -> [i32; 3],
) -> Vec<Block> {
    let keeps_air = match piece.kind {
        PieceKind::Igloo | PieceKind::Mansion => true,
        PieceKind::EndCity { overwrite } => overwrite,
        PieceKind::RuinedPortal => piece.air_pocket,
        _ => false,
    };
    let mut blocks = Vec::new();
    for (local, state, nbt) in template.palette_blocks(palette) {
        // Until the whole template stands, a jigsaw is a solid block like any other.
        let state = if template.jigsaws().iter().any(|&(at, _)| at == local) {
            state_of("minecraft:jigsaw")
        } else {
            state
        };
        let name = name_of(state);
        if matches!(name, "structure_block" | "structure_void") || !keeps_air && name == "air" {
            continue;
        }
        let pos = relative(local);
        let [x, y, z] = pos;
        let state = match piece.kind {
            PieceKind::OceanRuin { integrity, .. } => {
                // `BlockRotProcessor`.
                if Legacy::new(get_seed(x, y, z) as i64).next_float() > integrity {
                    continue;
                }
                state
            }
            PieceKind::RuinedPortal => {
                let aged = pieces::age_block(
                    pieces::portal_rules(state, piece, pos),
                    piece.mossiness,
                    x,
                    y,
                    z,
                );
                let location = site.get(pos);
                if in_tag("minecraft:features_cannot_replace", location) {
                    continue;
                }
                let submerged = name_of(location) == "lava" && !full_block(aged);
                let state = if submerged { location } else { aged };
                if piece.replace_with_blackstone {
                    pieces::blackstone(state)
                } else {
                    state
                }
            }
            _ => state,
        };
        blocks.push(Block {
            pos,
            state,
            nbt: nbt.cloned(),
        });
    }
    if let PieceKind::OceanRuin { warm, .. } = piece.kind {
        // `CappedProcessor` around a rule that hides loot in five blocks.
        let (from, to, table) = if warm {
            ("sand", "suspicious_sand", "warm")
        } else {
            ("gravel", "suspicious_gravel", "cold")
        };
        let hidden = capped_order(seed, origin, blocks.len())
            .into_iter()
            .filter(|&at| name_of(blocks[at].state) == from)
            .take(5)
            .collect::<Vec<_>>();
        for at in hidden {
            let block = &mut blocks[at];
            let [x, y, z] = block.pos;
            let mut nbt = Compound::new();
            nbt.insert("id".into(), Tag::String("minecraft:brushable_block".into()));
            set_loot(
                &mut nbt,
                &format!("minecraft:archaeology/ocean_ruin_{table}"),
                Legacy::new(get_seed(x, y, z) as i64).next_long(),
            );
            block.state = state_of(&format!("minecraft:{to}"));
            block.nbt = Some(nbt);
        }
    }
    blocks
}

fn set_loot(nbt: &mut Compound, table: &str, seed: i64) {
    nbt.insert("LootTable".into(), Tag::String(table.into()));
    nbt.insert("LootTableSeed".into(), Tag::Long(seed));
}

/// The part of `StructureTemplate.placeInWorld` that writes blocks.
fn place_blocks(
    blocks: &[Block],
    site: &mut Site<'_>,
    random: &mut WorldgenRandom,
    waterlogs: bool,
    context: &Context<'_>,
    out: &mut Placed,
) {
    settle(
        site,
        blocks.iter().map(|block| (block.pos, block.state)),
        waterlogs,
    );
    for block in blocks {
        out.block_entities.retain(|(pos, _)| *pos != block.pos);
        let Some(nbt) = &block.nbt else {
            continue;
        };
        let mut data = nbt.clone();
        // `RandomizableContainer`: the seed is drawn whether or not there is loot.
        if pieces::is_randomizable_container(block.state) {
            let seed = random.next_i64();
            if data.get("LootTable").is_some() {
                data.insert("LootTableSeed".into(), Tag::Long(seed));
            }
        }
        if let Some(Tag::String(id)) = nbt.get("id")
            && let Some(type_id) = (context.entity_id)(id)
        {
            for field in ["id", "x", "y", "z"] {
                data.shift_remove(field);
            }
            out.block_entities
                .push((block.pos, BlockEntity { type_id, data }));
        }
    }
}

/// The block at a position, air outside the build height.
fn state_at(world: &impl BlockWorld, [x, y, z]: [i32; 3]) -> u16 {
    world.block(x, y, z).unwrap_or(0)
}

/// Writes the blocks of a template, floods those that hold water where they stand in it, and gives
/// them and their neighbours the shape they take next to each other.
pub(super) fn settle(
    world: &mut impl GeneratedWorld,
    blocks: impl Iterator<Item = ([i32; 3], u16)> + Clone,
    waterlogs: bool,
) {
    // Blocks that bring their own fluid, and those that may still take one from a neighbour.
    let mut wet: Vec<[i32; 3]> = Vec::new();
    let mut dry: Vec<[i32; 3]> = Vec::new();
    for (pos, state) in blocks.clone() {
        let before = state_at(world, pos);
        world.put(pos, state);
        if !waterlogs {
            continue;
        }
        if is_source(state) {
            wet.push(pos);
        } else if waterlog(state) != state {
            world.put(pos, place_liquid(state, before));
            if !is_source(before) {
                dry.push(pos);
            }
        }
    }
    let mut changed = true;
    while changed && !dry.is_empty() {
        changed = false;
        dry.retain(|&[x, y, z]| {
            let source = [
                [x, y + 1, z],
                [x, y, z - 1],
                [x + 1, y, z],
                [x, y, z + 1],
                [x - 1, y, z],
            ]
            .into_iter()
            .map(|next| (next, state_at(world, next)))
            .find(|(next, state)| is_source(*state) && !wet.contains(next));
            let Some((_, source)) = source else {
                return true;
            };
            let filled = place_liquid(state_at(world, [x, y, z]), source);
            world.put([x, y, z], filled);
            changed = true;
            false
        });
    }
    update_shapes_around(world, blocks.clone().map(|(pos, _)| pos));
    for (pos, _) in blocks {
        let state = state_at(world, pos);
        let shaped = post_process_shape(state, pos, world, false);
        if shaped != state {
            world.put(pos, shaped);
        }
    }
}

/// `StructureTemplate.placeEntities`.
fn place_entities(
    piece: &TemplatePiece,
    template: &Template,
    origin: [i32; 3],
    rotation: Rotation,
    mirror: Mirror,
    chunk: (i32, i32),
    out: &mut Placed,
) {
    // `Template::place_entities` turns around the origin.
    let pivot = pieces::transform([0, 0, 0], piece.mirror, piece.rotation, piece.pivot);
    let shift = [0, 1, 2].map(|axis| origin[axis] + pivot[axis]);
    for mut entity in template.place_entities(rotation, mirror) {
        let at = [0, 1, 2].map(|axis| f64::from(shift[axis]) + entity.pos[axis]);
        if ((at[0].floor() as i32) >> 4, (at[2].floor() as i32) >> 4) != chunk {
            continue;
        }
        entity
            .nbt
            .insert("Pos".into(), Tag::List(List::Double(at.to_vec())));
        if let Some(block) = entity.block_pos {
            let block = [0, 1, 2].map(|axis| shift[axis] + block[axis]);
            entity
                .nbt
                .insert("block_pos".into(), Tag::IntArray(block.to_vec()));
        }
        out.spawned.push(entity.nbt);
    }
}

fn entity(id: &str, [x, y, z]: [f64; 3]) -> Compound {
    let mut nbt = Compound::new();
    nbt.insert("id".into(), Tag::String(id.into()));
    nbt.insert("Pos".into(), Tag::List(List::Double(vec![x, y, z])));
    nbt
}

pub(super) fn mob(id: &str, [x, y, z]: [i32; 3]) -> Compound {
    let at = [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5];
    let mut nbt = entity(id, at);
    nbt.insert("PersistenceRequired".into(), Tag::Byte(1));
    nbt
}

/// `RandomizableContainer.setBlockEntityLootTable`.
fn fill_container(
    site: &Site<'_>,
    pos: [i32; 3],
    table: &str,
    random: &mut WorldgenRandom,
    out: &mut Placed,
) {
    if !pieces::is_randomizable_container(site.get(pos)) {
        return;
    }
    let seed = random.next_i64();
    if let Some((_, entity)) = out.block_entities.iter_mut().find(|(at, _)| *at == pos) {
        set_loot(&mut entity.data, table, seed);
    }
}

/// A new chest with loot.
fn place_chest(
    site: &mut Site<'_>,
    pos: [i32; 3],
    chest: u16,
    table: &str,
    random: &mut WorldgenRandom,
    context: &Context<'_>,
    out: &mut Placed,
) {
    site.set(pos, chest);
    let mut data = Compound::new();
    set_loot(&mut data, table, random.next_i64());
    out.block_entities.retain(|(at, _)| *at != pos);
    if let Some(type_id) = (context.entity_id)("minecraft:chest") {
        out.block_entities
            .push((pos, BlockEntity { type_id, data }));
    }
}

/// `TemplateStructurePiece.handleDataMarker` of every piece class.
fn place_marker(
    piece: &TemplatePiece,
    metadata: &str,
    pos: [i32; 3],
    site: &mut Site<'_>,
    random: &mut WorldgenRandom,
    context: &Context<'_>,
    out: &mut Placed,
) {
    let [x, y, z] = pos;
    let below = [x, y - 1, z];
    match piece.kind {
        PieceKind::Shipwreck { .. } => {
            let table = match metadata {
                "map_chest" => "minecraft:chests/shipwreck_map",
                "treasure_chest" => "minecraft:chests/shipwreck_treasure",
                "supply_chest" => "minecraft:chests/shipwreck_supply",
                _ => return,
            };
            fill_container(site, below, table, random, out);
        }
        PieceKind::Igloo if metadata == "chest" => {
            site.set(pos, site.air);
            fill_container(site, below, "minecraft:chests/igloo_chest", random, out);
        }
        PieceKind::OceanRuin { large, .. } => match metadata {
            "chest" => {
                let mut chest = state_of("minecraft:chest");
                if holds_water(site.get(pos)) {
                    chest = set_property(chest, "waterlogged", "true");
                }
                let table = if large {
                    "minecraft:chests/underwater_ruin_big"
                } else {
                    "minecraft:chests/underwater_ruin_small"
                };
                place_chest(site, pos, chest, table, random, context, out);
            }
            "drowned" => {
                out.spawned.push(mob("minecraft:drowned", pos));
                let filler = if y > context.sea_level {
                    site.air
                } else {
                    state_of("minecraft:water")
                };
                site.set(pos, filler);
            }
            _ => {}
        },
        PieceKind::EndCity { .. } => {
            if metadata.starts_with("Chest") {
                let table = "minecraft:chests/end_city_treasure";
                fill_container(site, below, table, random, out);
            } else if metadata.starts_with("Sentry") {
                let at = [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5];
                out.spawned.push(entity("minecraft:shulker", at));
            } else if metadata.starts_with("Elytra") {
                // The frame faces what was south in the template.
                let (step, facing) = [([0, 1], 3), ([-1, 0], 4), ([0, -1], 2), ([1, 0], 5)]
                    [usize::from(piece.rotation & 3)];
                let mut frame = entity(
                    "minecraft:item_frame",
                    [
                        f64::from(x) + 0.5 - f64::from(step[0]) * 0.46875,
                        f64::from(y) + 0.5,
                        f64::from(z) + 0.5 - f64::from(step[1]) * 0.46875,
                    ],
                );
                let mut item = Compound::new();
                item.insert("id".into(), Tag::String("minecraft:elytra".into()));
                item.insert("count".into(), Tag::Int(1));
                frame.insert("Item".into(), Tag::Compound(item));
                frame.insert("Facing".into(), Tag::Byte(facing));
                frame.insert("block_pos".into(), Tag::IntArray(pos.to_vec()));
                out.spawned.push(frame);
            }
        }
        PieceKind::Mansion => {
            if metadata.starts_with("Chest") {
                let facing = match metadata {
                    "ChestWest" => "west",
                    "ChestEast" => "east",
                    "ChestSouth" => "south",
                    _ => "north",
                };
                if name_of(site.get(pos)) != "chest" {
                    let chest = set_property(state_of("minecraft:chest"), "facing", facing);
                    let rotation = Rotation::from_steps(piece.rotation);
                    let chest = transform_state(chest, rotation, Mirror::None);
                    let table = "minecraft:chests/woodland_mansion";
                    place_chest(site, pos, chest, table, random, context, out);
                }
                return;
            }
            let (id, count) = match metadata {
                "Mage" => ("minecraft:evoker", 1),
                "Warrior" => ("minecraft:vindicator", 1),
                "Group of Allays" => {
                    let mut region = super::ore_features::region_random(context.seed, site.chunk);
                    ("minecraft:allay", region.next_i32_bound(3) + 1)
                }
                _ => return,
            };
            for _ in 0..count {
                let mut mob = mob(id, pos);
                if id == "minecraft:vindicator" {
                    let mut axe = Compound::new();
                    axe.insert("id".into(), Tag::String("minecraft:iron_axe".into()));
                    axe.insert("count".into(), Tag::Int(1));
                    let mut equipment = Compound::new();
                    equipment.insert("mainhand".into(), Tag::Compound(axe));
                    mob.insert("equipment".into(), Tag::Compound(equipment));
                }
                out.spawned.push(mob);
            }
            site.set(pos, site.air);
        }
        _ => {}
    }
}

/// `NetherFossilPiece.placeDriedGhast`.
fn place_dried_ghast(piece: &TemplatePiece, site: &mut Site<'_>, seed: u64) {
    let [x0, y0, z0, x1, y1, z1] = piece.bounds;
    let span = [x1 - x0 + 1, y1 - y0 + 1, z1 - z0 + 1];
    let centre = [x0 + span[0] / 2, y0 + span[1] / 2, z0 + span[2] / 2];
    let factory = Legacy::new(seed as i64).next_long();
    let mut random = Legacy::new(get_seed(centre[0], centre[1], centre[2]) as i64 ^ factory);
    if random.next_float() >= 0.5 {
        return;
    }
    let x = x0 + random.next_int(span[0]);
    let z = z0 + random.next_int(span[2]);
    if is_air(site.get([x, y0, z])) {
        let rotation = Rotation::from_steps(random.next_int(4) as u8);
        let ghast = state_of("minecraft:dried_ghast");
        site.set([x, y0, z], transform_state(ghast, rotation, Mirror::None));
    }
}

/// `WoodlandMansionStructure.afterPlace`: cobblestone below the mansion down to the ground.
pub(super) fn place_mansion_foundation(pieces: &[TemplatePiece], site: &mut Site<'_>) {
    let Some(floor) = pieces.iter().map(|piece| piece.bounds[1]).min() else {
        return;
    };
    let cobblestone = state_of("minecraft:cobblestone");
    let (west, north) = (site.chunk.0 * 16, site.chunk.1 * 16);
    for x in west..west + 16 {
        for z in north..north + 16 {
            let inside = pieces.iter().any(|piece| {
                let [x0, y0, z0, x1, y1, z1] = piece.bounds;
                (x0..=x1).contains(&x) && (y0..=y1).contains(&floor) && (z0..=z1).contains(&z)
            });
            if !inside || is_air(site.get([x, floor, z])) {
                continue;
            }
            let mut y = floor - 1;
            while y > site.min_y {
                let state = site.get([x, y, z]);
                if !is_air(state) && !matches!(name_of(state), "water" | "lava" | "bubble_column") {
                    break;
                }
                site.set([x, y, z], cobblestone);
                y -= 1;
            }
        }
    }
}
