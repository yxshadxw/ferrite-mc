//! `LevelChunk.postProcessGeneration`: what happens to a chunk when it is complete. Written from the
//! behaviour of the 26.3 server; no Mojang code or assets.
//!
//! Every position generation marked is visited once: a fluid flows one step from there, and any
//! other block takes the shape its neighbours give it. The aquifers mark the fluids that border on
//! another fluid level, so a cave that cuts into one has its water run out by a block.

use std::cell::{Ref, RefCell};
use std::collections::HashMap;
use std::sync::LazyLock;

use ferrite_data::block_props;
use ferrite_fluid::{FluidKind, FluidTicks, FluidWorld};

use super::{Bare, RustGenerator, cell_index, cell_position, decorations_around};
use crate::game::dimension::Dimension;
use crate::game::neighbors::{self, BlockWorld};

const LIQUID: u8 = 1;
const FLUID: u8 = 2;
const OPEN_TO_WATER: u8 = 4;
const OPEN_TO_LAVA: u8 = 8;
const REACTS: u8 = 16;

/// What a mark may do to each block state.
static TRAITS: LazyLock<Vec<u8>> = LazyLock::new(|| {
    (0..ferrite_data::blocks::STATE_COUNT as u16)
        .map(|state| {
            let id = u32::from(state);
            let fluid = ferrite_fluid::fluid_state(id).kind != FluidKind::Empty;
            let open = |kind| !fluid && ferrite_fluid::can_hold_fluid(id, kind);
            let traits = [
                (LIQUID, ferrite_fluid::is_liquid_block(id)),
                (FLUID, fluid),
                (OPEN_TO_WATER, open(FluidKind::Water)),
                (OPEN_TO_LAVA, open(FluidKind::Lava)),
                (REACTS, neighbors::shape_reacts(state)),
            ];
            traits
                .iter()
                .filter(|(_, holds)| *holds)
                .fold(0, |all, (bit, _)| all | bit)
        })
        .collect()
});

/// The trait of the blocks the fluid in `state` can flow into.
fn open_to(state: u16) -> u8 {
    match ferrite_fluid::fluid_state(u32::from(state)).kind {
        FluidKind::Water => OPEN_TO_WATER,
        FluidKind::Lava => OPEN_TO_LAVA,
        FluidKind::Empty => 0,
    }
}

/// The marks of the aquifers at `cells`, in the order they are made: the terrain is filled column by
/// column, each from its top, and then carved. A fluid can get a mark from both.
fn marks_in_order(mut cells: Vec<u32>, bare: &Bare) -> Vec<u32> {
    let Bare::Overworld(terrain) = bare else {
        return cells;
    };
    cells.sort_unstable();
    let carved: Vec<_> = terrain
        .carved
        .iter()
        .filter(|carved| cells.binary_search(&carved.index).is_ok())
        .collect();
    cells.retain(|&at| {
        carved
            .iter()
            .all(|carved| carved.index != at || carved.filled_before)
    });
    cells.sort_unstable_by_key(|&at| (at & 255, std::cmp::Reverse(at >> 8)));
    cells.extend(carved.iter().map(|carved| carved.index));
    cells
}

/// The blocks of `chunk`, as far as the decorations around the chunk `centre` determine them: all
/// of them if it is the centre, else those near it.
pub(super) fn blocks_seen_from(
    generator: &RustGenerator,
    dimension: Dimension,
    centre: (i32, i32),
    chunk: (i32, i32),
) -> Vec<u16> {
    let mut blocks = generator.bare_blocks(dimension, chunk.0, chunk.1).to_vec();
    for (origin, _) in decorations_around(centre.0, centre.1) {
        if (origin.0 - chunk.0).abs() > 1 || (origin.1 - chunk.1).abs() > 1 {
            continue;
        }
        let decoration = generator.decoration(dimension, origin);
        let filled = blocks.len().max(decoration.filled(origin, chunk));
        blocks.resize(filled, generator.deco.air as u16);
        for &(at, state) in decoration.writes_to(origin, chunk) {
            blocks[at as usize] = state;
        }
    }
    blocks
}

/// A complete chunk whose marks are being visited.
pub(super) struct Settling<'a> {
    generator: &'a RustGenerator,
    dimension: Dimension,
    chunk: (i32, i32),
    min_y: i32,
    blocks: &'a mut [u16],
    /// The neighbours looked at so far. What flows into them only counts here: they find it out
    /// again when they are complete.
    neighbours: RefCell<HashMap<(i32, i32), Vec<u16>>>,
}

impl BlockWorld for Settling<'_> {
    fn block(&self, x: i32, y: i32, z: i32) -> Option<u16> {
        let layer = usize::try_from(y - self.min_y).ok()?;
        if layer >= self.blocks.len() / 256 {
            return None;
        }
        let at = cell_index([x, y, z], self.min_y);
        let chunk = (x >> 4, z >> 4);
        if chunk == self.chunk {
            return Some(self.blocks[at]);
        }
        let known = Ref::filter_map(self.neighbours.borrow(), |known| known.get(&chunk)).ok();
        let state = match known {
            Some(blocks) => blocks.get(at).copied(),
            None => {
                let blocks = blocks_seen_from(self.generator, self.dimension, self.chunk, chunk);
                let state = blocks.get(at).copied();
                self.neighbours.borrow_mut().insert(chunk, blocks);
                state
            }
        };
        Some(state.unwrap_or(self.generator.deco.air as u16))
    }
}

impl FluidWorld for Settling<'_> {
    fn block(&self, x: i32, y: i32, z: i32) -> u32 {
        BlockWorld::block(self, x, y, z).map_or(self.generator.deco.air, u32::from)
    }

    fn set_block(&mut self, x: i32, y: i32, z: i32, state: u32) {
        self.set([x, y, z], state as u16);
    }

    fn ultrawarm(&self) -> bool {
        self.dimension == Dimension::Nether
    }

    fn static_collision_shape(&self, x: i32, y: i32, z: i32) -> Option<&'static [[f64; 6]]> {
        let state = BlockWorld::block(self, x, y, z).unwrap_or(0);
        Some(block_props::collision_shape(state))
    }
}

impl<'a> Settling<'a> {
    pub(super) fn new(
        generator: &'a RustGenerator,
        dimension: Dimension,
        chunk: (i32, i32),
        min_y: i32,
        blocks: &'a mut [u16],
    ) -> Self {
        Self {
            generator,
            dimension,
            chunk,
            min_y,
            blocks,
            neighbours: RefCell::default(),
        }
    }

    /// The block at a cell of the chunk.
    pub(super) fn state(&self, at: u32) -> u16 {
        self.blocks[at as usize]
    }

    /// `Level.setBlock`: the blocks around the new one react to it.
    fn set(&mut self, pos: [i32; 3], state: u16) {
        if BlockWorld::block(self, pos[0], pos[1], pos[2]).is_none_or(|old| old == state) {
            return;
        }
        let at = cell_index(pos, self.min_y);
        let chunk = (pos[0] >> 4, pos[2] >> 4);
        if chunk == self.chunk {
            self.blocks[at] = state;
        } else if let Some(cell) = self
            .neighbours
            .get_mut()
            .get_mut(&chunk)
            .and_then(|blocks| blocks.get_mut(at))
        {
            *cell = state;
        }
        for toward in neighbors::SHAPE_ORDER {
            let (dx, dy, dz) = toward.step();
            let beside = [pos[0] + dx, pos[1] + dy, pos[2] + dz];
            let Some(old) = BlockWorld::block(self, beside[0], beside[1], beside[2]) else {
                continue;
            };
            if TRAITS[usize::from(old)] & REACTS != 0 {
                let new =
                    neighbors::generated_shape(old, toward.opposite(), state, beside, self, false);
                self.set(beside, new);
            }
        }
    }

    /// Visits marked cells of the chunk in their order. `bright` tells where the raw brightness
    /// reaches 13.
    pub(super) fn visit(&mut self, marks: &[u32], bright: impl Fn([i32; 3]) -> bool) {
        for &at in marks {
            let pos = cell_position(at as usize, self.chunk, self.min_y);
            let state = self.blocks[at as usize];
            self.flow(pos, state);
            if TRAITS[usize::from(state)] & LIQUID == 0 {
                let shaped = neighbors::post_process_shape(state, pos, self, bright(pos));
                if shaped != state {
                    self.blocks[at as usize] = shaped;
                }
            }
        }
    }

    /// One tick of the fluid in `state` at a position.
    fn flow(&mut self, pos: [i32; 3], state: u16) {
        if TRAITS[usize::from(state)] & FLUID != 0 {
            let mut ticks = FluidTicks::default();
            ticks.schedule((pos[0], pos[1], pos[2]), 0);
            ticks.run_until(self, 0);
        }
    }

    /// The cells the aquifers marked, as far as a visit changes anything there, in the order the
    /// terrain is filled: column by column, each from its top.
    pub(super) fn aquifer_marks(&self) -> Vec<u32> {
        if self.dimension != Dimension::Overworld {
            return Vec::new();
        }
        let bare = self
            .generator
            .bare_blocks(self.dimension, self.chunk.0, self.chunk.1);
        let traits = &*TRAITS;
        let mut cells = Vec::new();
        for (layer, row) in bare.as_chunks::<256>().0.iter().enumerate() {
            if !row.iter().any(|&state| self.is_bare_fluid(state)) {
                continue;
            }
            for (column, &state) in row.iter().enumerate() {
                if !self.is_bare_fluid(state) {
                    continue;
                }
                let at = layer * 256 + column;
                let now = self.blocks[at];
                let what = traits[usize::from(now)];
                // Something else may stand there by now, or nothing: then the fluid of an earlier
                // mark can have come back.
                if what & (OPEN_TO_WATER | OPEN_TO_LAVA) != 0
                    || what & (LIQUID | REACTS) == REACTS
                    || what & FLUID != 0 && self.is_open(at, open_to(now))
                {
                    cells.push(at as u32);
                }
            }
        }
        self.scheduled(self.chunk, &mut cells);
        marks_in_order(cells, &bare)
    }

    fn is_bare_fluid(&self, state: u16) -> bool {
        let lava = || {
            static LAVA: LazyLock<u16> =
                LazyLock::new(|| ferrite_data::blocks::default_state("minecraft:lava").unwrap());
            *LAVA
        };
        u32::from(state) == self.generator.deco.water || state == lava()
    }

    /// Whether a fluid can leave a cell of the chunk downwards or sidewards.
    fn is_open(&self, at: usize, open: u8) -> bool {
        let traits = &*TRAITS;
        let holds = |at: usize| traits[usize::from(self.blocks[at])] & open != 0;
        let (x, z) = (at & 15, at >> 4 & 15);
        if at >= 256 && holds(at - 256)
            || x > 0 && holds(at - 1)
            || x < 15 && holds(at + 1)
            || z > 0 && holds(at - 16)
            || z < 15 && holds(at + 16)
        {
            return true;
        }
        let beyond = |dx: i32, dz: i32| {
            let [x, y, z] = cell_position(at, self.chunk, self.min_y);
            BlockWorld::block(self, x + dx, y, z + dz)
                .is_some_and(|state| traits[usize::from(state)] & open != 0)
        };
        x == 0 && beyond(-1, 0)
            || x == 15 && beyond(1, 0)
            || z == 0 && beyond(0, -1)
            || z == 15 && beyond(0, 1)
    }

    /// Keeps the cells of `chunk` whose fluid its aquifers mark.
    fn scheduled(&self, chunk: (i32, i32), cells: &mut Vec<u32>) {
        if cells.is_empty() {
            return;
        }
        let positions: Vec<[i32; 3]> = cells
            .iter()
            .map(|&at| cell_position(at as usize, chunk, self.min_y))
            .collect();
        let marked = self
            .generator
            .generator_for(self.dimension)
            .scheduled_fluids(chunk.0, chunk.1, &positions);
        let mut marked = marked.into_iter();
        cells.retain(|_| marked.next() == Some(true));
    }

    /// Lets the marked fluids at the borders of the neighbours flow into this chunk.
    pub(super) fn flow_in(&mut self) {
        if self.dimension != Dimension::Overworld {
            return;
        }
        let traits = &*TRAITS;
        for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            let chunk = (self.chunk.0 + dx, self.chunk.1 + dz);
            let bare = self.generator.bare_blocks(self.dimension, chunk.0, chunk.1);
            // The columns on both sides of the border.
            let columns = |i: usize| match (dx, dz) {
                (-1, _) => (i * 16 + 15, i * 16),
                (1, _) => (i * 16, i * 16 + 15),
                (_, -1) => (240 + i, i),
                _ => (i, 240 + i),
            };
            let mut cells = Vec::new();
            for (layer, row) in bare.as_chunks::<256>().0.iter().enumerate() {
                for i in 0..16 {
                    let (theirs, ours) = columns(i);
                    let inside = traits[usize::from(self.blocks[layer * 256 + ours])];
                    let state = row[theirs];
                    if inside & (OPEN_TO_WATER | OPEN_TO_LAVA) != 0
                        && self.is_bare_fluid(state)
                        && inside & open_to(state) != 0
                    {
                        cells.push((layer * 256 + theirs) as u32);
                    }
                }
            }
            self.scheduled(chunk, &mut cells);
            let mut marks = marks_in_order(cells, &bare);
            marks.sort_by_key(|&at| at >> 12);
            for at in marks {
                let pos = cell_position(at as usize, chunk, self.min_y);
                let state = BlockWorld::block(self, pos[0], pos[1], pos[2]).unwrap_or(0);
                self.flow(pos, state);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use ferrite_world::RuntimeRegistry;

    use super::super::{ChunkGenerator, RustGenerator};
    use super::*;

    fn id(name: &str) -> u16 {
        ferrite_data::blocks::default_state(name).unwrap()
    }

    fn generator() -> Option<RustGenerator> {
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vanilla/26.3/generated");
        let registry = RuntimeRegistry::load(&base).ok()?;
        Some(RustGenerator::with_vanilla_data(
            12345,
            Arc::new(registry),
            &base,
        ))
    }

    /// What a 26.3 server has around two places where aquifers run out: the fluid went one block
    /// from every mark, and a block that the terrain and the carvers both filled flowed twice.
    #[test]
    fn aquifers_run_out_like_on_the_26_3_server() {
        let Some(g) = generator() else { return };
        for (pos, level) in [
            ([-21341, 19, -1407], Some("1")),
            ([-21341, 19, -1406], Some("0")),
            ([-22753, 10, -21282], Some("1")),
            ([-22753, 9, -21283], Some("8")),
            ([-22753, 10, -21281], None),
            ([-23894, 12, -11985], Some("8")),
            ([-23897, 15, -11989], Some("0")),
        ] {
            let [x, y, z] = pos;
            let chunk = g
                .generate(Dimension::Overworld, x >> 4, z >> 4)
                .unwrap()
                .chunk;
            let state = chunk.block((x & 15) as u8, y, (z & 15) as u8).unwrap() as u16;
            let (name, properties) = ferrite_data::blocks::state(state).unwrap();
            let found = (name == "minecraft:water")
                .then(|| properties.iter().find(|(key, _)| *key == "level"))
                .flatten()
                .map(|&(_, value)| value);
            assert_eq!(found, level, "{pos:?}: {name}");
        }
    }

    /// A mark lets water flow one block, however far it could go, and what stood in its way takes
    /// the plants on it along.
    #[test]
    fn a_marked_fluid_flows_one_block_and_washes_plants_away() {
        let Some(g) = generator() else { return };
        let mut blocks = vec![id("stone"); 16 * 256];
        let at = |x: usize, y: usize, z: usize| y * 256 + z * 16 + x;
        for x in 3..13 {
            blocks[at(x, 5, 8)] = id("air");
            blocks[at(x, 6, 8)] = id("air");
        }
        blocks[at(8, 5, 8)] = id("water");
        blocks[at(8, 6, 8)] = id("stone");
        let grass = |half| ferrite_data::blocks::state_id("tall_grass", &[("half", half)]).unwrap();
        blocks[at(9, 5, 8)] = grass("lower");
        blocks[at(9, 6, 8)] = grass("upper");
        let mut settling = Settling::new(&g, Dimension::Overworld, (0, 0), 0, &mut blocks);
        settling.visit(&[at(8, 5, 8) as u32], |_| false);
        let flowed = ferrite_data::blocks::state_id("water", &[("level", "1")]).unwrap();
        assert_eq!(blocks[at(7, 5, 8)], flowed);
        assert_eq!(blocks[at(6, 5, 8)], id("air"));
        assert_eq!(blocks[at(9, 5, 8)], flowed);
        assert_eq!(blocks[at(9, 6, 8)], id("air"));
    }

    /// The marks stand in the order of the terrain, then in that of the carvers. A block the
    /// terrain filled before a carver did has two.
    #[test]
    fn terrain_marks_come_before_carver_marks() {
        let Some(g) = generator() else { return };
        let bare = g.bare_blocks(Dimension::Overworld, -23895 >> 4, -11988 >> 4);
        let Bare::Overworld(terrain) = &bare else {
            panic!("overworld terrain");
        };
        let twice = terrain.carved.iter().filter(|c| c.filled_before).count();
        assert!(!terrain.carved.is_empty());
        let cells: Vec<u32> = terrain.carved.iter().map(|carved| carved.index).collect();
        let marks = marks_in_order(cells.clone(), &bare);
        assert_eq!(marks.len(), twice + cells.len());
        assert_eq!(marks[twice..], cells);
    }
}
