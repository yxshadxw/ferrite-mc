//! Noise-based chunk generator using 4x8x4 trilinear density interpolation.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use ferrite_world::{BlockInfo, Chunk};

use crate::aquifer::{Aquifer, AquiferConfig, Fluid};
use crate::biome::{ClimateSampler, EndBiomeSource, MultiNoiseBiomeSource};
use crate::density::{
    Axis, BinaryOp, DensityFunction, EvalCache, FunctionContext, NoiseMap, OuterSingle,
};
use crate::noise::{NormalNoise, SimplexNoise};
use crate::random::{
    LegacyPositionalFactory, LegacyRandom, NoiseFactory, NoiseRandom, PositionalRandomFactory,
    XoroshiroRandom,
};

thread_local! {
    static EVAL_CACHE_POOL: std::cell::RefCell<Vec<EvalCache>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

struct EvalCacheGuard(Option<EvalCache>);

impl std::ops::Deref for EvalCacheGuard {
    type Target = EvalCache;
    fn deref(&self) -> &Self::Target {
        self.0.as_ref().expect("EvalCache present")
    }
}

impl std::ops::DerefMut for EvalCacheGuard {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.0.as_mut().expect("EvalCache present")
    }
}

impl Drop for EvalCacheGuard {
    fn drop(&mut self) {
        if let Some(cache) = self.0.take() {
            let _ = EVAL_CACHE_POOL.try_with(|cell| {
                if let Ok(mut pool) = cell.try_borrow_mut()
                    && pool.len() < 4
                {
                    pool.push(cache);
                }
            });
        }
    }
}

fn take_eval_cache(count: usize) -> EvalCacheGuard {
    let mut cache = EVAL_CACHE_POOL
        .try_with(|cell| {
            cell.try_borrow_mut()
                .ok()
                .and_then(|mut pool| pool.pop())
                .unwrap_or_else(|| EvalCache::new(count))
        })
        .unwrap_or_else(|_| EvalCache::new(count));
    cache.reset(count);
    EvalCacheGuard(Some(cache))
}

fn with_eval_cache<R>(count: usize, f: impl FnOnce(&mut EvalCache) -> R) -> R {
    let mut guard = take_eval_cache(count);
    f(&mut guard)
}

/// Target Minecraft dimension rules for chunk height, bedrock, fluid, and surface placement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DimensionKind {
    #[default]
    Overworld,
    Nether,
    End,
}

/// Block state IDs needed by the base terrain & surface pass.
#[derive(Debug, Clone, Copy, Default)]
pub struct TerrainPalette {
    pub air: u16,
    /// What the carvers leave behind; `0` (unset) falls back to `air`.
    pub cave_air: u16,
    pub stone: u16,
    pub deepslate: u16,
    pub bedrock: u16,
    pub water: u16,
    pub grass_block: u16,
    pub dirt: u16,
    pub sand: u16,
    pub netherrack: u16,
    pub lava: u16,
    pub end_stone: u16,
    pub red_sand: u16,
    pub terracotta: u16,
    pub snow_block: u16,
    pub gravel: u16,
    pub podzol: u16,
    pub mycelium: u16,
    pub soul_sand: u16,
    pub crimson_nylium: u16,
    pub warped_nylium: u16,
    pub blackstone: u16,
    pub basalt: u16,
}

/// Pre-resolved biome ID sets used by the fast surface pass.
#[derive(Debug, Clone, Default)]
pub struct SurfaceBiomeIds {
    pub sandy: Vec<u32>,
    pub badlands: Vec<u32>,
    pub snowy: Vec<u32>,
    pub podzol: Vec<u32>,
    pub mycelium: Vec<u32>,
    pub crimson: Vec<u32>,
    pub warped: Vec<u32>,
    pub soul_sand: Vec<u32>,
    pub basalt: Vec<u32>,
}

impl SurfaceBiomeIds {
    #[inline]
    fn has_nether(&self) -> bool {
        !(self.crimson.is_empty()
            && self.warped.is_empty()
            && self.soul_sand.is_empty()
            && self.basalt.is_empty())
    }
}

/// The positional random of a `vertical_gradient` surface condition (`bedrock_floor`/`roof`).
enum GradientRandom {
    Xoroshiro(PositionalRandomFactory),
    Legacy(LegacyPositionalFactory),
}

impl GradientRandom {
    /// `RandomState.getOrCreateRandomFactory(name)` for a world seed.
    fn new(seed: u64, legacy: bool, name: &str) -> Self {
        if legacy {
            let mut base = LegacyRandom::new(seed);
            let factory = base.fork_positional_rng();
            let mut named = factory.hash_of(name);
            Self::Legacy(named.fork_positional_rng())
        } else {
            let mut base = XoroshiroRandom::from_seed(seed);
            let factory = base.fork_positional();
            let mut named = factory.from_hash_of(name);
            Self::Xoroshiro(named.fork_positional())
        }
    }

    /// `VerticalGradientConditionSource`: true at and below `true_y`, false at and above
    /// `false_y`, a position-seeded chance in between.
    fn test(&self, x: i32, y: i32, z: i32, true_y: i32, false_y: i32) -> bool {
        if y <= true_y {
            return true;
        }
        if y >= false_y {
            return false;
        }
        let probability = 1.0 + f64::from(y - true_y) / f64::from(false_y - true_y) * (0.0 - 1.0);
        let value = match self {
            Self::Xoroshiro(f) => f.at(x, y, z).next_f32(),
            Self::Legacy(f) => f.at(x, y, z).next(24) as f32 / (1 << 24) as f32,
        };
        f64::from(value) < probability
    }
}

/// Configuration for a noise-based dimension (e.g. Overworld `-64..320`, sea level `63`).
#[derive(Debug, Clone)]
pub struct NoiseGeneratorSettings {
    pub dimension: DimensionKind,
    pub min_y: i32,
    pub height: i32,
    pub gen_height: i32,
    pub sea_level: i32,
    pub cell_w: usize,
    pub cell_h: usize,
    pub final_density: DensityFunction,
    /// Vanilla's aquifer (overworld only); `None` fills below sea level with the default fluid.
    pub aquifer: Option<Arc<AquiferConfig>>,
    /// What fills open space below y -54 in a world without aquifers, above which the palette's
    /// lava (the fluid of the Nether) reaches up to the sea level.
    pub deep_lava: u16,
    /// The carvers of the dimension's biomes, applied after the terrain fill.
    pub carvers: Vec<crate::carver::Carver>,
    /// The compiled `material_rule` (bedrock, surface layers); `None` keeps the approximate pass.
    pub material: Option<Arc<crate::material::MaterialSystem>>,
    /// The unsmoothed `preliminary_surface_level` density (overworld `chunk_surface_level`).
    pub preliminary_surface: Option<DensityFunction>,
    /// The compiled `ore_vein` rules' density functions (overworld copper and iron veins).
    pub ore_veins: Vec<crate::ore_vein::OreVeinFunctions>,
    pub climate: ClimateSampler,
    pub biome_source: MultiNoiseBiomeSource,
    pub end_biomes: Option<EndBiomeSource>,
    pub surface_biomes: SurfaceBiomeIds,
    /// Climate the world spawn search looks for; empty outside the overworld.
    pub spawn_target: Vec<crate::spawn::SpawnTarget>,
    pub palette: TerrainPalette,
}

/// The 2D climate channels of a quart column and its best `depth == 0` biome with distance.
type QuartColumn = ([f32; 6], Option<(u32, i64)>);

/// A surface-grid climate column: `Base` has only the batched noise math precomputed and resolves
/// the biome R-tree lookup on first use; `Ready` has the full column entry.
#[derive(Clone, Copy)]
enum SurfaceColumn {
    Base([f32; 6]),
    Ready(QuartColumn),
}

const CLIMATE_COLUMN_CACHE_LEN: usize = 2048;

#[derive(Clone, Copy)]
struct ClimateColumnSlot {
    generator_id: u64,
    quart_x: i32,
    quart_z: i32,
    column: QuartColumn,
}

const EMPTY_CLIMATE_COLUMN_SLOT: ClimateColumnSlot = ClimateColumnSlot {
    generator_id: 0,
    quart_x: 0,
    quart_z: 0,
    column: ([0.0; 6], None),
};

thread_local! {
    static CLIMATE_COLUMN_CACHE: std::cell::RefCell<Vec<ClimateColumnSlot>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

#[inline]
fn climate_column_index(generator_id: u64, quart_x: i32, quart_z: i32) -> usize {
    let mut h = generator_id.wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (quart_x as i64 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
        ^ (quart_z as i64 as u64).wrapping_mul(0x1656_67B1_9E37_79F9);
    h ^= h >> 29;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 32;
    (h as usize) & (CLIMATE_COLUMN_CACHE_LEN - 1)
}

#[inline]
fn climate_column_lookup(generator_id: u64, quart_x: i32, quart_z: i32) -> Option<QuartColumn> {
    if generator_id == 0 {
        return None;
    }
    CLIMATE_COLUMN_CACHE.with(|cell| {
        let cache = cell.borrow();
        if cache.is_empty() {
            return None;
        }
        let slot = &cache[climate_column_index(generator_id, quart_x, quart_z)];
        (slot.generator_id == generator_id && slot.quart_x == quart_x && slot.quart_z == quart_z)
            .then_some(slot.column)
    })
}

fn climate_column_store(generator_id: u64, quart_x: i32, quart_z: i32, column: QuartColumn) {
    if generator_id == 0 {
        return;
    }
    CLIMATE_COLUMN_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if cache.is_empty() {
            cache.resize(CLIMATE_COLUMN_CACHE_LEN, EMPTY_CLIMATE_COLUMN_SLOT);
        }
        cache[climate_column_index(generator_id, quart_x, quart_z)] = ClimateColumnSlot {
            generator_id,
            quart_x,
            quart_z,
            column,
        };
    });
}

/// Pure 2D climate channel values (`temperature`, `humidity`, `continentalness`, `erosion`,
/// weirdness) keyed by generator and quart column. Only the noise math is cached here; the
/// biome R-tree search is still done lazily at first use so its tie-breaking order is unchanged.
const BASE_COLUMN_CACHE_LEN: usize = 4096;

#[derive(Clone, Copy)]
struct BaseColumnSlot {
    generator_id: u64,
    quart_x: i32,
    quart_z: i32,
    base: [f32; 6],
}

const EMPTY_BASE_COLUMN_SLOT: BaseColumnSlot = BaseColumnSlot {
    generator_id: 0,
    quart_x: 0,
    quart_z: 0,
    base: [0.0; 6],
};

thread_local! {
    static BASE_COLUMN_CACHE: std::cell::RefCell<Vec<BaseColumnSlot>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

#[inline]
fn base_column_index(generator_id: u64, quart_x: i32, quart_z: i32) -> usize {
    let mut h = generator_id.wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (quart_x as i64 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
        ^ (quart_z as i64 as u64).wrapping_mul(0x1656_67B1_9E37_79F9);
    h ^= h >> 29;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 32;
    (h as usize) & (BASE_COLUMN_CACHE_LEN - 1)
}

#[inline]
fn base_column_lookup(generator_id: u64, quart_x: i32, quart_z: i32) -> Option<[f32; 6]> {
    if generator_id == 0 {
        return None;
    }
    BASE_COLUMN_CACHE.with(|cell| {
        let cache = cell.borrow();
        if cache.is_empty() {
            return None;
        }
        let slot = &cache[base_column_index(generator_id, quart_x, quart_z)];
        (slot.generator_id == generator_id && slot.quart_x == quart_x && slot.quart_z == quart_z)
            .then_some(slot.base)
    })
}

fn base_column_store(generator_id: u64, quart_x: i32, quart_z: i32, base: [f32; 6]) {
    if generator_id == 0 {
        return;
    }
    BASE_COLUMN_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if cache.is_empty() {
            cache.resize(BASE_COLUMN_CACHE_LEN, EMPTY_BASE_COLUMN_SLOT);
        }
        cache[base_column_index(generator_id, quart_x, quart_z)] = BaseColumnSlot {
            generator_id,
            quart_x,
            quart_z,
            base,
        };
    });
}

const CORNER_COLUMN_CACHE_LEN: usize = 1024;
const CORNER_COLUMN_MAX_Y: usize = 64;

#[derive(Clone, Copy)]
struct CornerColumnSlot {
    generator_id: u64,
    wx: i32,
    wz: i32,
    len: u16,
    /// How many values are known; the column is open above them.
    known: u16,
    values: [f32; CORNER_COLUMN_MAX_Y],
}

const EMPTY_CORNER_COLUMN_SLOT: CornerColumnSlot = CornerColumnSlot {
    generator_id: 0,
    wx: 0,
    wz: 0,
    len: 0,
    known: 0,
    values: [0.0; CORNER_COLUMN_MAX_Y],
};

thread_local! {
    static CORNER_COLUMN_CACHE: std::cell::RefCell<Vec<CornerColumnSlot>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

#[inline]
fn corner_column_index(generator_id: u64, wx: i32, wz: i32) -> usize {
    let mut h = generator_id.wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (wx as i64 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
        ^ (wz as i64 as u64).wrapping_mul(0x1656_67B1_9E37_79F9);
    h ^= h >> 29;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 32;
    (h as usize) & (CORNER_COLUMN_CACHE_LEN - 1)
}

fn corner_column_lookup(
    generator_id: u64,
    wx: i32,
    wz: i32,
    len: u16,
) -> Option<([f32; CORNER_COLUMN_MAX_Y], usize)> {
    if generator_id == 0 {
        return None;
    }
    CORNER_COLUMN_CACHE.with(|cell| {
        let cache = cell.borrow();
        if cache.is_empty() {
            return None;
        }
        let slot = &cache[corner_column_index(generator_id, wx, wz)];
        (slot.generator_id == generator_id && slot.wx == wx && slot.wz == wz && slot.len == len)
            .then_some((slot.values, usize::from(slot.known)))
    })
}

fn corner_column_store(
    generator_id: u64,
    wx: i32,
    wz: i32,
    len: u16,
    known: usize,
    values: &[f32],
) {
    if generator_id == 0 || values.len() > CORNER_COLUMN_MAX_Y {
        return;
    }
    CORNER_COLUMN_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if cache.is_empty() {
            cache.resize(CORNER_COLUMN_CACHE_LEN, EMPTY_CORNER_COLUMN_SLOT);
        }
        let slot = &mut cache[corner_column_index(generator_id, wx, wz)];
        slot.generator_id = generator_id;
        slot.wx = wx;
        slot.wz = wz;
        slot.len = len;
        slot.known = known as u16;
        slot.values[..values.len()].copy_from_slice(values);
    });
}

static NEXT_COLUMN_CACHE_ID: AtomicU64 = AtomicU64::new(1);

#[inline]
pub(crate) fn next_column_cache_id() -> u64 {
    NEXT_COLUMN_CACHE_ID.fetch_add(1, Ordering::Relaxed)
}

/// Global bits of the biome palette of generated chunks. 26.3 has 67 biomes, so ids reach 66 and
/// need 7 bits (the runtime registry's `biome_bits`); with 6 bits every id >= 64 was refused by
/// `set_biomes_u32` and silently left at biome 0 (`badlands`).
const GENERATED_BIOME_BITS: u8 = 7;

/// A fluid a carver left, which its aquifer may mark for post-processing.
#[derive(Clone, Copy, Debug)]
pub struct CarvedFluid {
    /// The block, as an index of the blocks of its chunk.
    pub index: u32,
    /// Whether the terrain had a fluid there already, which can have a mark of its own.
    pub filled_before: bool,
}

/// The biomes of a chunk, section by section.
type SectionBiomes = Vec<[u32; 64]>;

/// The world access of the surface build: biomes from the climate sampler and the preliminary
/// surface level of the chunk.
struct GenSurfaceEnv<'a> {
    generator: &'a NoiseChunkGenerator,
    cache: &'a mut EvalCache,
    /// Flat `6 x 6 x quart_height` biome cache (`u32::MAX` = uncomputed) for the chunk's quart range.
    biomes_grid: Vec<u32>,
    /// Flat `6 x 6` per-quart-column 2D climate cache.
    columns_grid: [Option<SurfaceColumn>; 36],
    /// Per column of `columns_grid`: `BiomeSource::on_surface_edge`, once a cell asked for it.
    edges_grid: [Option<bool>; 36],
    /// Fallback maps for any out-of-range quart coordinates.
    biomes_extra: std::collections::HashMap<(i32, i32, i32), u32>,
    columns_extra: std::collections::HashMap<(i32, i32), QuartColumn>,
    /// The biomes of neighbouring chunks that had a cell with two equally close biomes.
    tied_neighbors: Vec<((i32, i32), SectionBiomes)>,
    base_x: i32,
    base_z: i32,
    min_quart_x: i32,
    min_quart_z: i32,
    /// `chunk_surface_level` at the four chunk corners (`[x][z]`).
    corners: Option<[[f32; 2]; 2]>,
    min_quart_y: i32,
    max_quart_y: i32,
    veins: crate::ore_vein::VeinGrids,
    /// Per vein: the `y` gate of its density function (`None` = not built yet,
    /// `Some(None)` = the tree has no `y`-only top level range).
    vein_gates: Vec<Option<Option<crate::ore_vein::VeinFast<'a>>>>,
    /// Per vein: dense fused density table of the chunk volume (empty = tree not fused).
    vein_density_tables: Vec<Option<Vec<f32>>>,
}

impl<'a> GenSurfaceEnv<'a> {
    /// The biome a neighbouring chunk stores for a cell that may have two equally close ones.
    /// Vanilla's surface rules read it from that chunk.
    #[cold]
    fn tied_neighbor_biome(&mut self, quart_x: i32, quart_y: i32, quart_z: i32) -> u32 {
        let chunk = (quart_x >> 2, quart_z >> 2);
        let known = self.tied_neighbors.iter().position(|(at, _)| *at == chunk);
        let at = known.unwrap_or_else(|| {
            let sections = ((self.max_quart_y - self.min_quart_y + 1) / 4) as usize;
            let biomes = self.generator.ordered_biomes(chunk, sections, self.cache);
            self.tied_neighbors.push((chunk, biomes));
            self.tied_neighbors.len() - 1
        });
        let y = (quart_y - self.min_quart_y) as usize;
        let cell = ((y & 3) * 4 + (quart_z & 3) as usize) * 4 + (quart_x & 3) as usize;
        self.tied_neighbors[at].1[y >> 2][cell]
    }

    /// The shortcuts of vein `vein`'s density function, built on first use.
    fn vein_gate(&mut self, vein: usize) -> Option<&crate::ore_vein::VeinFast<'a>> {
        if self.vein_gates.len() <= vein {
            self.vein_gates.resize_with(vein + 1, || None);
        }
        if self.vein_gates[vein].is_none() {
            let generator = self.generator;
            let gate = generator
                .settings
                .ore_veins
                .get(vein)
                .and_then(|functions| {
                    let min_y = generator.settings.min_y;
                    let mut ctx = crate::ore_vein::VeinContext {
                        noises: &generator.noises,
                        cache: &mut *self.cache,
                        base_x: self.base_x,
                        base_z: self.base_z,
                        min_y,
                    };
                    crate::ore_vein::VeinFast::build(
                        &functions.density,
                        &mut ctx,
                        min_y,
                        min_y + generator.settings.height - 1,
                    )
                });
            self.vein_gates[vein] = Some(gate);
        }
        self.vein_gates[vein].as_ref().and_then(Option::as_ref)
    }

    fn vein_value(
        &mut self,
        vein: usize,
        x: i32,
        y: i32,
        z: i32,
        pick: fn(&crate::ore_vein::OreVeinFunctions) -> &DensityFunction,
    ) -> f32 {
        let generator = self.generator;
        let Some(functions) = generator.settings.ore_veins.get(vein) else {
            return 0.0;
        };
        let mut ctx = crate::ore_vein::VeinContext {
            noises: &generator.noises,
            cache: &mut *self.cache,
            base_x: self.base_x,
            base_z: self.base_z,
            min_y: generator.settings.min_y,
        };
        crate::ore_vein::sample_block(&mut self.veins, &mut ctx, pick(functions), x, y, z)
    }
}

impl crate::material::SurfaceEnv for GenSurfaceEnv<'_> {
    fn prewarm_quart_columns(&mut self, _min_quart_x: i32, _min_quart_z: i32) {}

    #[inline(always)]
    fn uniform_quart_biome(&self, px: i32, py: i32, pz: i32) -> Option<u32> {
        let dx = px - self.min_quart_x;
        let dz = pz - self.min_quart_z;
        if !(0..5).contains(&dx) || !(0..5).contains(&dz) {
            return None;
        }
        let py0 = py.clamp(self.min_quart_y, self.max_quart_y);
        let py1 = (py + 1).clamp(self.min_quart_y, self.max_quart_y);
        let dy0 = (py0 - self.min_quart_y) as usize;
        let base0 = (dy0 * 6 + dz as usize) * 6 + dx as usize;
        // SAFETY: `dx, dz < 5` and `dy0, dy1 <= max - min`, so `base{0,1} + 7` is inside the
        // `quart_height * 36` grid.
        let grid = self.biomes_grid.as_slice();
        let b = unsafe { *grid.get_unchecked(base0) };
        if b == u32::MAX
            || unsafe {
                *grid.get_unchecked(base0 + 1) != b
                    || *grid.get_unchecked(base0 + 6) != b
                    || *grid.get_unchecked(base0 + 7) != b
            }
        {
            return None;
        }
        if py1 != py0 {
            let dy1 = (py1 - self.min_quart_y) as usize;
            let base1 = (dy1 * 6 + dz as usize) * 6 + dx as usize;
            if unsafe {
                *grid.get_unchecked(base1) != b
                    || *grid.get_unchecked(base1 + 1) != b
                    || *grid.get_unchecked(base1 + 6) != b
                    || *grid.get_unchecked(base1 + 7) != b
            } {
                return None;
            }
        }
        Some(b)
    }

    #[inline]
    fn biome_cell_may_match(
        &mut self,
        px: i32,
        py: i32,
        pz: i32,
        ids: &crate::material::BiomeSet,
    ) -> bool {
        let dx = px - self.min_quart_x;
        let dz = pz - self.min_quart_z;
        if !(0..5).contains(&dx) || !(0..5).contains(&dz) {
            return true;
        }
        let py0 = py.clamp(self.min_quart_y, self.max_quart_y);
        let py1 = (py + 1).clamp(self.min_quart_y, self.max_quart_y);
        let mut any_unknown = false;
        {
            let grid = self.biomes_grid.as_slice();
            for qy in [py0, py1] {
                let dy = (qy - self.min_quart_y) as usize;
                let base = (dy * 6 + dz as usize) * 6 + dx as usize;
                // SAFETY: `dx, dz < 5` and `dy <= max - min`, so `base + 7` is in the grid.
                let corners = unsafe {
                    [
                        *grid.get_unchecked(base),
                        *grid.get_unchecked(base + 1),
                        *grid.get_unchecked(base + 6),
                        *grid.get_unchecked(base + 7),
                    ]
                };
                for b in corners {
                    if b == u32::MAX {
                        any_unknown = true;
                    } else if ids.contains(b) {
                        return true;
                    }
                }
            }
        }
        if !any_unknown {
            return false;
        }
        // Resolve the cell's uncached quart corners once. The fuzzy biome is always one of these
        // eight corner biomes, so when none belongs to `ids` the test can fail without running
        // the per-block jitter selection.
        for qx in [px, px + 1] {
            let cdx = qx - self.min_quart_x;
            if !(0..6).contains(&cdx) {
                continue;
            }
            for qz in [pz, pz + 1] {
                let cdz = qz - self.min_quart_z;
                if !(0..6).contains(&cdz) {
                    continue;
                }
                for qy in [py0, py1] {
                    let dy = (qy - self.min_quart_y) as usize;
                    let idx = (dy * 6 + cdz as usize) * 6 + cdx as usize;
                    // SAFETY: bounds checked above and `dy <= max_quart_y - min_quart_y`.
                    if unsafe { *self.biomes_grid.get_unchecked(idx) } == u32::MAX {
                        self.noise_biome(qx, qy, qz);
                    }
                }
            }
        }
        let grid = self.biomes_grid.as_slice();
        for qy in [py0, py1] {
            let dy = (qy - self.min_quart_y) as usize;
            let base = (dy * 6 + dz as usize) * 6 + dx as usize;
            // SAFETY: `dx, dz < 5` and `dy <= max - min`, so `base + 7` is in the grid.
            for b in unsafe {
                [
                    *grid.get_unchecked(base),
                    *grid.get_unchecked(base + 1),
                    *grid.get_unchecked(base + 6),
                    *grid.get_unchecked(base + 7),
                ]
            } {
                if b != u32::MAX && ids.contains(b) {
                    return true;
                }
            }
        }
        false
    }

    #[inline]
    fn noise_biome(&mut self, quart_x: i32, quart_y: i32, quart_z: i32) -> u32 {
        let quart_y = quart_y.clamp(self.min_quart_y, self.max_quart_y);
        let dx = quart_x - self.min_quart_x;
        let dz = quart_z - self.min_quart_z;
        let in_grid = (0..6).contains(&dx) && (0..6).contains(&dz);
        let grid_idx = if in_grid {
            let dy = (quart_y - self.min_quart_y) as usize;
            let idx = (dy * 6 + dz as usize) * 6 + dx as usize;
            // SAFETY: `in_grid` proves `dx, dz < 6`, and `quart_y` is clamped to
            // `min_quart_y..=max_quart_y`, so `idx < quart_height * 36`.
            let cached = unsafe { *self.biomes_grid.get_unchecked(idx) };
            if cached != u32::MAX {
                return cached;
            }
            Some(idx)
        } else {
            if let Some(&biome) = self.biomes_extra.get(&(quart_x, quart_y, quart_z)) {
                return biome;
            }
            None
        };
        let (wx, wy, wz) = (quart_x << 2, quart_y << 2, quart_z << 2);
        let generator = self.generator;
        let settings = &generator.settings;
        let biome = if settings.end_biomes.is_none()
            && !settings.climate.horizontal_channels_depend_on_y()
        {
            // The same column shortcut as the chunk's biome grid: one R-tree search per column
            // finds the best `depth == 0` biome, and only cave biomes are tested per height.
            let ctx_2d = FunctionContext::new(wx, settings.sea_level + 4, wz);
            let (base_2d, col_zero) = if in_grid {
                let col_idx = dz as usize * 6 + dx as usize;
                // SAFETY: `in_grid` proves `col_idx < 36`.
                match unsafe { *self.columns_grid.get_unchecked(col_idx) } {
                    Some(SurfaceColumn::Ready(entry)) => entry,
                    Some(SurfaceColumn::Base(base_2d)) => {
                        let entry = (
                            base_2d,
                            settings.biome_source.find_zero_depth_column_biome(base_2d),
                        );
                        // SAFETY: `in_grid` proves `col_idx < 36`.
                        unsafe {
                            *self.columns_grid.get_unchecked_mut(col_idx) =
                                Some(SurfaceColumn::Ready(entry));
                        }
                        entry
                    }
                    None => {
                        let base_2d = settings.climate.sample_2d_channels_cached(
                            ctx_2d,
                            &generator.noises,
                            self.cache,
                        );
                        base_column_store(generator.column_cache_id, quart_x, quart_z, base_2d);
                        let entry = (
                            base_2d,
                            settings.biome_source.find_zero_depth_column_biome(base_2d),
                        );
                        // SAFETY: `in_grid` proves `col_idx < 36`.
                        unsafe {
                            *self.columns_grid.get_unchecked_mut(col_idx) =
                                Some(SurfaceColumn::Ready(entry));
                        }
                        entry
                    }
                }
            } else {
                *self
                    .columns_extra
                    .entry((quart_x, quart_z))
                    .or_insert_with(|| {
                        let base_2d = settings.climate.sample_2d_channels_cached(
                            ctx_2d,
                            &generator.noises,
                            self.cache,
                        );
                        (
                            base_2d,
                            settings.biome_source.find_zero_depth_column_biome(base_2d),
                        )
                    })
            };
            let target = settings.climate.sample_depth_with_2d(
                FunctionContext::new(wx, wy, wz),
                &generator.noises,
                self.cache,
                base_2d,
            );
            let edge = col_zero.is_some()
                && if in_grid {
                    *self.edges_grid[dz as usize * 6 + dx as usize]
                        .get_or_insert_with(|| settings.biome_source.on_surface_edge(base_2d))
                } else {
                    settings.biome_source.on_surface_edge(base_2d)
                };
            match col_zero {
                Some((zero_biome, zero_dist))
                    if edge || settings.biome_source.may_tie(target, zero_biome, zero_dist) =>
                {
                    self.tied_neighbor_biome(quart_x, quart_y, quart_z)
                }
                Some((zero_biome, zero_dist)) => settings
                    .biome_source
                    .find_biome_with_column_zero_depth(target, zero_biome, zero_dist),
                None => generator.biome_from_sample(wx, wz, target),
            }
        } else {
            let target = settings.climate.sample_cached(
                FunctionContext::new(wx, wy, wz),
                &generator.noises,
                self.cache,
            );
            generator.biome_from_sample(wx, wz, target)
        };
        if let Some(idx) = grid_idx {
            // SAFETY: `grid_idx` came from the checked in-grid index computation above.
            unsafe {
                *self.biomes_grid.get_unchecked_mut(idx) = biome;
            }
        } else {
            self.biomes_extra.insert((quart_x, quart_y, quart_z), biome);
        }
        biome
    }

    #[inline]
    fn vein_density(&mut self, vein: usize, x: i32, y: i32, z: i32) -> f32 {
        if self.vein_gates[vein].is_none() {
            let _ = self.vein_gate(vein);
        }
        let generator = self.generator;
        let min_y = generator.settings.min_y;
        if let Some(Some(gate)) = self.vein_gates[vein].as_ref() {
            // `OreVeinRule` only calls this for a height whose mask was set by
            // `fill_vein_may_apply`. When the outer fallback is non-positive, that means the
            // height passed the y gate, so `constant_at` would return `None`; skip the lookup.
            if (vein >= 64 || !gate.y_fallback_nonpos())
                && let Some(value) = gate.y.constant_at(y)
            {
                return value;
            }
            let rel = y - min_y;
            let height = (crate::ore_vein::VOLUME_TOP - min_y) as usize;
            if vein >= 64 || (rel >= 0 && (rel as usize) < height) {
                if self.vein_density_tables[vein].is_none() {
                    let mut veinctx = crate::ore_vein::VeinContext {
                        noises: &generator.noises,
                        cache: &mut *self.cache,
                        base_x: self.base_x,
                        base_z: self.base_z,
                        min_y,
                    };
                    let table = gate.fused_density_table(&mut self.veins, &mut veinctx);
                    self.vein_density_tables[vein] = Some(table.unwrap_or_default());
                }
                if let Some(table) = self.vein_density_tables[vein].as_ref()
                    && !table.is_empty()
                {
                    let lx = (x - self.base_x) as u32;
                    let lz = (z - self.base_z) as u32;
                    debug_assert!(lx < 16 && lz < 16 && rel >= 0 && (rel as usize) < height);
                    if lx < 16 && lz < 16 && rel >= 0 && (rel as usize) < height {
                        let idx = (lz as usize * 16 + lx as usize) * height + rel as usize;
                        // SAFETY: `idx < 256 * height`; the table is either empty (checked above)
                        // or built for this chunk volume.
                        return unsafe { *table.get_unchecked(idx) };
                    }
                }
            }
        }
        let mut ctx = crate::ore_vein::VeinContext {
            noises: &generator.noises,
            cache: &mut *self.cache,
            base_x: self.base_x,
            base_z: self.base_z,
            min_y,
        };
        if let Some(Some(gate)) = self.vein_gates[vein].as_ref()
            && let Some(value) = gate.quick(&mut self.veins, &mut ctx, x, y, z)
        {
            return value;
        }
        let Some(functions) = generator.settings.ore_veins.get(vein) else {
            return 0.0;
        };
        crate::ore_vein::sample_block(&mut self.veins, &mut ctx, &functions.density, x, y, z)
    }

    fn vein_density_column(&mut self, vein: usize, x: i32, z: i32) -> Option<&[f32]> {
        let min_y = self.generator.settings.min_y;
        // The first call builds the table of a vein that has one. With another fallback the
        // table does not hold the heights outside the vein's range.
        let gate = self.vein_gate(vein)?;
        if vein >= 64 || !gate.y_fallback_nonpos() {
            return None;
        }
        if self.vein_density_tables[vein].is_none() {
            self.vein_density(vein, x, min_y, z);
        }
        let table = self.vein_density_tables[vein].as_ref()?;
        let height = (crate::ore_vein::VOLUME_TOP - min_y) as usize;
        let column = ((z - self.base_z) * 16 + x - self.base_x) as usize;
        table.get(column * height..(column + 1) * height)
    }

    fn vein_may_apply(&mut self, vein: usize, y: i32) -> bool {
        // `OreVeinRule` only places blocks where the density is positive.
        !self
            .vein_gate(vein)
            .and_then(|gate| gate.y.constant_at(y))
            .is_some_and(|value| value <= 0.0)
    }

    fn fill_vein_may_apply(&mut self, vein: usize, min_y: i32, out: &mut [bool]) {
        if let Some(gate) = self.vein_gate(vein) {
            for (i, slot) in out.iter_mut().enumerate() {
                *slot = gate.y.may_apply_at(min_y + i as i32);
            }
        } else {
            out.fill(true);
        }
    }

    fn vein_richness(&mut self, vein: usize, x: i32, y: i32, z: i32) -> f32 {
        self.vein_value(vein, x, y, z, |v| &v.richness)
    }

    fn vein_filler_gap(&mut self, vein: usize, x: i32, y: i32, z: i32) -> f32 {
        self.vein_value(vein, x, y, z, |v| &v.filler_gap)
    }

    fn preliminary_surface(&mut self, block_x: i32, block_z: i32) -> f32 {
        let Some(function) = &self.generator.settings.preliminary_surface else {
            return 0.0;
        };
        let corners = *self.corners.get_or_insert_with(|| {
            let mut c = [[0.0f32; 2]; 2];
            for (ix, row) in c.iter_mut().enumerate() {
                for (iz, value) in row.iter_mut().enumerate() {
                    *value = function.compute_cached(
                        FunctionContext::new(
                            self.base_x + ix as i32 * 16,
                            0,
                            self.base_z + iz as i32 * 16,
                        ),
                        &self.generator.noises,
                        self.cache,
                    ) as f32;
                }
            }
            c
        });
        let lerp = |a: f32, p0: f32, p1: f32| p0 + a * (p1 - p0);
        let ax = (block_x - self.base_x) as f32 * (1.0 / 16.0);
        let az = (block_z - self.base_z) as f32 * (1.0 / 16.0);
        let v0 = lerp(az, corners[0][0], corners[0][1]);
        let v1 = lerp(az, corners[1][0], corners[1][1]);
        lerp(ax, v0, v1)
    }
}

/// Interpolates five cell grids in one loop nest (same per-grid arithmetic and order as the
/// single-grid `fill` in `fill_base_terrain`, with shared loop/index work).
#[inline(always)]
#[allow(clippy::too_many_arguments)]
unsafe fn fill_many_5(dsts: [*mut f32; 5], corners: [[f32; 8]; 5], cell_w: usize, cell_h: usize) {
    let inv_xz = 1.0f32 / cell_w as f32;
    let inv_y = 1.0f32 / cell_h as f32;
    let y_stride = cell_w * cell_w;
    let lerp = |a: f32, p0: f32, p1: f32| p0 + a * (p1 - p0);
    for dz in 0..cell_w {
        let az = dz as f32 * inv_xz;
        let mut v00 = [0.0f32; 5];
        let mut v01 = [0.0f32; 5];
        let mut v10 = [0.0f32; 5];
        let mut v11 = [0.0f32; 5];
        for n in 0..5 {
            let c = corners[n];
            v00[n] = lerp(az, c[0], c[4]);
            v01[n] = lerp(az, c[2], c[6]);
            v10[n] = lerp(az, c[1], c[5]);
            v11[n] = lerp(az, c[3], c[7]);
        }
        for dx in 0..cell_w {
            let ax = dx as f32 * inv_xz;
            let mut values = [0.0f32; 5];
            let mut steps = [0.0f32; 5];
            for n in 0..5 {
                let v_0 = lerp(ax, v00[n], v10[n]);
                let v_1 = lerp(ax, v01[n], v11[n]);
                values[n] = v_0;
                steps[n] = (v_1 - v_0) * inv_y;
            }
            let mut at = dz * cell_w + dx;
            for _ in 0..cell_h {
                for n in 0..5 {
                    // SAFETY: caller passes 512-float destinations and cell_volume <= 512.
                    unsafe { *dsts[n].add(at) = values[n] };
                    values[n] += steps[n];
                }
                at += y_stride;
            }
        }
    }
}

/// Interpolate two adjacent rows at once, keeping the same Z, X and
/// repeated Y additions as fill_many_5. Only the vanilla 4x4x8 shape.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn fill_4x4x8(out: &mut [f32; 512], c: [f32; 8]) {
    use core::arch::x86_64::*;
    let ax = _mm256_setr_ps(0., 0.25, 0.5, 0.75, 0., 0.25, 0.5, 0.75);
    let lerp = |a, p, q| _mm256_add_ps(p, _mm256_mul_ps(a, _mm256_sub_ps(q, p)));
    for (offset, z) in [(0, 0.0), (8, 0.5)] {
        let az = _mm256_setr_ps(z, z, z, z, z + 0.25, z + 0.25, z + 0.25, z + 0.25);
        let edge = |i: usize| lerp(az, _mm256_set1_ps(c[i]), _mm256_set1_ps(c[i + 4]));
        let mut v = lerp(ax, edge(0), edge(1));
        let top = lerp(ax, edge(2), edge(3));
        let step = _mm256_mul_ps(_mm256_sub_ps(top, v), _mm256_set1_ps(0.125));
        for y in 0..8 {
            // SAFETY: the final store ends at float 127 of the 512-float cell.
            unsafe {
                _mm256_storeu_ps(out.as_mut_ptr().add(y * 16 + offset), v);
            }
            v = _mm256_add_ps(v, step);
        }
    }
}

/// Whether a noodle cave can open a cell, given the four `interpolated` inputs of the noodle
/// expression (gate, thickness, ridge a, ridge b) at the cell's eight corners. A tunnel follows
/// the line where both ridges cross zero, so it can run through a cell whose corners are all solid.
fn noodle_may_open_cell([gate, thickness, ridge_a, ridge_b]: [[f32; 8]; 4]) -> bool {
    // Absorbs the rounding of the cell interpolation.
    const MARGIN: f32 = 1.0e-4;
    if gate.iter().all(|&v| v < -MARGIN) {
        return false;
    }
    let lowest = |v: [f32; 8]| v.into_iter().fold(f32::INFINITY, f32::min);
    // The smallest `|v|` interpolation can reach: zero once the corners differ in sign.
    let lowest_abs = |v: [f32; 8]| lowest(v).max(lowest(v.map(|x| -x))).max(0.0);
    lowest(thickness) + lowest_abs(ridge_a).max(lowest_abs(ridge_b)) * 1.5 <= MARGIN
}

/// Evaluates `min(primary(in), noodle)` for a whole cell (8 blocks at a time) with AVX2. The
/// scalar expression is bit-identical: same operation order, no FMA, finite inputs only.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
#[allow(clippy::too_many_arguments)]
unsafe fn transform_cell_outer_avx2(
    primary: OuterSingle,
    dens: &mut [f32],
    nodes: &[[f32; 512]; 8],
) {
    use core::arch::x86_64::*;
    let sign = _mm256_set1_ps(-0.0);
    let one = _mm256_set1_ps(1.0);
    let neg1 = _mm256_set1_ps(-1.0);
    let half = _mm256_set1_ps(0.5);
    let quarter = _mm256_set1_ps(0.25);
    let twentyfour = _mm256_set1_ps(24.0);
    let zero = _mm256_setzero_ps();
    let lo = _mm256_set1_ps(-1_000_000.0);
    let scale = _mm256_set1_ps(1.5);
    let sixtyfour = _mm256_set1_ps(64.0);
    let len = dens.len();
    let mut i = 0usize;
    while i + 8 <= len {
        let x = unsafe { _mm256_loadu_ps(dens.as_ptr().add(i)) };
        let p = match primary {
            OuterSingle::Identity => x,
            OuterSingle::Abs => _mm256_andnot_ps(sign, x),
            OuterSingle::Square => _mm256_mul_ps(x, x),
            OuterSingle::Cube => _mm256_mul_ps(_mm256_mul_ps(x, x), x),
            OuterSingle::HalfNegative => {
                let mask = _mm256_cmp_ps::<_CMP_GT_OQ>(x, zero);
                _mm256_blendv_ps(_mm256_mul_ps(x, half), x, mask)
            }
            OuterSingle::QuarterNegative => {
                let mask = _mm256_cmp_ps::<_CMP_GT_OQ>(x, zero);
                _mm256_blendv_ps(_mm256_mul_ps(x, quarter), x, mask)
            }
            OuterSingle::Squeeze => {
                let c = _mm256_min_ps(_mm256_max_ps(x, neg1), one);
                let cf = _mm256_mul_ps(c, half);
                let c2 = _mm256_mul_ps(c, c);
                let c3 = _mm256_mul_ps(c2, c);
                let cdiv = _mm256_div_ps(c3, twentyfour);
                _mm256_sub_ps(cf, cdiv)
            }
            OuterSingle::Negate => _mm256_xor_ps(x, sign),
        };
        let g0 = unsafe { _mm256_loadu_ps(nodes[0].as_ptr().add(i)) };
        let g1 = unsafe { _mm256_loadu_ps(nodes[1].as_ptr().add(i)) };
        let g2 = unsafe { _mm256_loadu_ps(nodes[2].as_ptr().add(i)) };
        let g3 = unsafe { _mm256_loadu_ps(nodes[3].as_ptr().add(i)) };
        let a = _mm256_andnot_ps(sign, g2);
        let b = _mm256_andnot_ps(sign, g3);
        let m = _mm256_max_ps(a, b);
        let other = _mm256_add_ps(g1, _mm256_mul_ps(m, scale));
        let ge = _mm256_cmp_ps::<_CMP_GE_OQ>(g0, lo);
        let lt = _mm256_cmp_ps::<_CMP_LT_OQ>(g0, zero);
        let cond = _mm256_and_ps(ge, lt);
        let noodle = _mm256_blendv_ps(other, sixtyfour, cond);
        let res = _mm256_min_ps(p, noodle);
        unsafe { _mm256_storeu_ps(dens.as_mut_ptr().add(i), res) };
        i += 8;
    }
}

/// Vanilla-style noise chunk generator with cell density interpolation.
#[derive(Debug, Clone)]
pub struct NoiseChunkGenerator {
    pub seed: u64,
    pub noises: NoiseMap,
    pub cache_count: usize,
    pub(crate) column_cache_id: u64,
    pub(crate) carver_cache: crate::carver::CarverCache,
    pub settings: NoiseGeneratorSettings,
}

impl NoiseChunkGenerator {
    /// Creates a default Overworld-like generator for `seed` with the given `palette`.
    pub fn overworld(
        seed: u64,
        palette: TerrainPalette,
        biome_source: MultiNoiseBiomeSource,
    ) -> Self {
        let mut rng = XoroshiroRandom::from_seed(seed);
        let mut noises = NoiseMap::new();
        for (name, first_oct, amps) in [
            (
                "minecraft:temperature",
                -10,
                &[1.5, 0.0, 1.0, 0.0, 0.0, 0.0][..],
            ),
            (
                "minecraft:vegetation",
                -8,
                &[1.0, 1.0, 0.0, 0.0, 0.0, 0.0][..],
            ),
            (
                "minecraft:continentalness",
                -9,
                &[1.0, 1.0, 2.0, 2.0, 2.0, 1.0, 1.0, 1.0, 1.0][..],
            ),
            ("minecraft:erosion", -9, &[1.0, 1.0, 0.0, 1.0, 1.0][..]),
            ("minecraft:ridge", -7, &[1.0, 2.0, 1.0, 0.0, 0.0, 0.0][..]),
            (
                "minecraft:jagged",
                -16,
                &[
                    1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0,
                ][..],
            ),
        ] {
            let mut n_rng = rng.fork();
            noises.insert(
                name.to_string(),
                Arc::new(NormalNoise::new(&mut n_rng, first_oct, amps)),
            );
        }

        let continents = DensityFunction::Noise {
            noise_id: "minecraft:continentalness".to_string(),
            noise: None,
            xz_scale: 0.25,
            y_scale: 0.0,
            shift_x: None,
            shift_z: None,
        };
        let y_grad = DensityFunction::Gradient {
            axis: Axis::Y,
            from_coordinate: -64,
            to_coordinate: 320,
            from_value: 1.5,
            to_value: -1.5,
        };
        let mut final_density = DensityFunction::Binary {
            op: BinaryOp::Add,
            arg1: Box::new(y_grad),
            arg2: Box::new(continents.clone()),
        };

        let mut climate = ClimateSampler {
            temperature: DensityFunction::Noise {
                noise_id: "minecraft:temperature".to_string(),
                noise: None,
                xz_scale: 0.25,
                y_scale: 0.0,
                shift_x: None,
                shift_z: None,
            },
            humidity: DensityFunction::Noise {
                noise_id: "minecraft:vegetation".to_string(),
                noise: None,
                xz_scale: 0.25,
                y_scale: 0.0,
                shift_x: None,
                shift_z: None,
            },
            continentalness: continents,
            erosion: DensityFunction::Noise {
                noise_id: "minecraft:erosion".to_string(),
                noise: None,
                xz_scale: 0.25,
                y_scale: 0.0,
                shift_x: None,
                shift_z: None,
            },
            depth: DensityFunction::Gradient {
                axis: Axis::Y,
                from_coordinate: -64,
                to_coordinate: 320,
                from_value: 1.5,
                to_value: -1.5,
            },
            weirdness: DensityFunction::Noise {
                noise_id: "minecraft:ridge".to_string(),
                noise: None,
                xz_scale: 0.25,
                y_scale: 0.0,
                shift_x: None,
                shift_z: None,
            },
        };
        final_density.bind_noises(&noises);
        climate.bind_noises(&noises);

        Self {
            seed,
            noises,
            cache_count: 0,
            column_cache_id: next_column_cache_id(),
            carver_cache: Default::default(),
            settings: NoiseGeneratorSettings {
                dimension: DimensionKind::Overworld,
                min_y: -64,
                height: 384,
                gen_height: 384,
                sea_level: 63,
                cell_w: 4,
                cell_h: 8,
                final_density,
                aquifer: None,
                carvers: Vec::new(),
                deep_lava: palette.lava,
                material: None,
                preliminary_surface: None,
                ore_veins: Vec::new(),
                climate,
                biome_source,
                end_biomes: None,
                surface_biomes: SurfaceBiomeIds::default(),
                spawn_target: Vec::new(),
                palette,
            },
        }
    }

    /// Creates a fallback Nether-like generator when vanilla JSON is unavailable.
    pub fn nether(seed: u64, palette: TerrainPalette, biome_source: MultiNoiseBiomeSource) -> Self {
        let mut rng = XoroshiroRandom::from_seed(seed);
        let mut noises = NoiseMap::new();
        for (name, oct) in [
            ("minecraft:nether/base_3d_noise", -7),
            ("minecraft:nether/temperature", -7),
            ("minecraft:nether/vegetation", -7),
        ] {
            let mut n_rng = rng.fork();
            noises.insert(
                name.to_string(),
                Arc::new(NormalNoise::new(&mut n_rng, oct, &[1.0, 1.0, 0.5])),
            );
        }
        let ceiling = DensityFunction::Gradient {
            axis: Axis::Y,
            from_coordinate: 104,
            to_coordinate: 128,
            from_value: 1.0,
            to_value: 0.0,
        };
        let floor = DensityFunction::Gradient {
            axis: Axis::Y,
            from_coordinate: -8,
            to_coordinate: 24,
            from_value: 0.0,
            to_value: 1.0,
        };
        let mut final_density = DensityFunction::Lerp {
            alpha: Box::new(floor),
            first: Box::new(DensityFunction::Constant(2.5)),
            second: Box::new(DensityFunction::Lerp {
                alpha: Box::new(ceiling),
                first: Box::new(DensityFunction::Constant(0.9375)),
                second: Box::new(DensityFunction::Noise {
                    noise_id: "minecraft:nether/base_3d_noise".to_string(),
                    noise: None,
                    xz_scale: 0.25,
                    y_scale: 0.25,
                    shift_x: None,
                    shift_z: None,
                }),
            }),
        };
        let mut climate = ClimateSampler {
            temperature: DensityFunction::Noise {
                noise_id: "minecraft:nether/temperature".to_string(),
                noise: None,
                xz_scale: 0.25,
                y_scale: 0.0,
                shift_x: None,
                shift_z: None,
            },
            humidity: DensityFunction::Noise {
                noise_id: "minecraft:nether/vegetation".to_string(),
                noise: None,
                xz_scale: 0.25,
                y_scale: 0.0,
                shift_x: None,
                shift_z: None,
            },
            continentalness: DensityFunction::Constant(0.0),
            erosion: DensityFunction::Constant(0.0),
            depth: DensityFunction::Constant(0.0),
            weirdness: DensityFunction::Constant(0.0),
        };
        final_density.bind_noises(&noises);
        climate.bind_noises(&noises);
        Self {
            seed,
            noises,
            cache_count: 0,
            column_cache_id: next_column_cache_id(),
            carver_cache: Default::default(),
            settings: NoiseGeneratorSettings {
                dimension: DimensionKind::Nether,
                min_y: 0,
                height: 256,
                gen_height: 128,
                sea_level: 32,
                cell_w: 4,
                cell_h: 8,
                final_density,
                aquifer: None,
                carvers: Vec::new(),
                deep_lava: palette.lava,
                material: None,
                preliminary_surface: None,
                ore_veins: Vec::new(),
                climate,
                biome_source,
                end_biomes: None,
                surface_biomes: SurfaceBiomeIds::default(),
                spawn_target: Vec::new(),
                palette,
            },
        }
    }

    /// Creates a fallback End-like generator when vanilla JSON is unavailable.
    pub fn end(seed: u64, palette: TerrainPalette, end_biomes: EndBiomeSource) -> Self {
        let mut rng = XoroshiroRandom::from_seed(seed);
        let simplex = Arc::new(SimplexNoise::new(&mut rng));
        let islands = DensityFunction::EndOuterIslands(simplex);
        let y_grad = DensityFunction::Gradient {
            axis: Axis::Y,
            from_coordinate: 0,
            to_coordinate: 128,
            from_value: 0.6,
            to_value: -0.9,
        };
        let final_density = DensityFunction::Binary {
            op: BinaryOp::Add,
            arg1: Box::new(y_grad),
            arg2: Box::new(islands.clone()),
        };
        let climate = ClimateSampler {
            temperature: DensityFunction::Constant(0.0),
            humidity: DensityFunction::Constant(0.0),
            continentalness: DensityFunction::Constant(0.0),
            erosion: islands,
            depth: DensityFunction::Constant(0.0),
            weirdness: DensityFunction::Constant(0.0),
        };
        Self {
            seed,
            noises: NoiseMap::new(),
            cache_count: 0,
            column_cache_id: next_column_cache_id(),
            carver_cache: Default::default(),
            settings: NoiseGeneratorSettings {
                dimension: DimensionKind::End,
                min_y: 0,
                height: 256,
                gen_height: 128,
                sea_level: 0,
                cell_w: 8,
                cell_h: 4,
                final_density,
                aquifer: None,
                carvers: Vec::new(),
                deep_lava: palette.lava,
                material: None,
                preliminary_surface: None,
                ore_veins: Vec::new(),
                climate,
                biome_source: MultiNoiseBiomeSource::new(Vec::new()),
                end_biomes: Some(end_biomes),
                surface_biomes: SurfaceBiomeIds::default(),
                spawn_target: Vec::new(),
                palette,
            },
        }
    }

    #[inline]
    fn biome_from_sample(&self, wx: i32, wz: i32, target: [f32; 6]) -> u32 {
        if let Some(end_biomes) = &self.settings.end_biomes {
            // The end samples its height noise once per chunk, at the chunk's weird coordinates.
            let (sx, sz) = EndBiomeSource::erosion_sample_xz(wx, wz);
            let erosion = if end_biomes.is_central_island(wx, wz) {
                target[3]
            } else {
                self.settings
                    .climate
                    .erosion
                    .compute(FunctionContext::new(sx, 0, sz), &self.noises) as f32
            };
            end_biomes.find_biome(wx, wz, erosion)
        } else {
            self.settings.biome_source.find_biome(target)
        }
    }

    /// The raw climate target `[temperature, humidity, continentalness, erosion, depth, weirdness]`.
    pub fn climate_target(&self, wx: i32, wy: i32, wz: i32) -> [f32; 6] {
        with_eval_cache(self.cache_count, |cache| {
            self.settings.climate.sample_cached(
                FunctionContext::new(wx, wy, wz),
                &self.noises,
                cache,
            )
        })
    }

    /// Which of the fluids at `positions` in a chunk its aquifer marks for post-processing.
    pub fn scheduled_fluids(
        &self,
        chunk_x: i32,
        chunk_z: i32,
        positions: &[[i32; 3]],
    ) -> Vec<bool> {
        let Some(config) = self.settings.aquifer.as_deref() else {
            return vec![false; positions.len()];
        };
        let (base_x, base_z, min_y) = (chunk_x * 16, chunk_z * 16, self.settings.min_y);
        let top = min_y + self.settings.gen_height.min(self.settings.height) - 1;
        let mut cache = take_eval_cache(self.cache_count);
        let mut aquifer = Aquifer::new(
            config,
            &self.noises,
            &mut cache,
            [base_x, min_y, base_z],
            [base_x + 15, top, base_z + 15],
        );
        positions
            .iter()
            .map(|&[x, y, z]| aquifer.schedules_fluid(x, y, z))
            .collect()
    }

    /// Returns the biome registry ID at block coordinates `(wx, wy, wz)`.
    pub fn biome_id_at(&self, wx: i32, wy: i32, wz: i32) -> u32 {
        let settings = &self.settings;
        if settings.end_biomes.is_none() && !settings.climate.horizontal_channels_depend_on_y() {
            let (quart_x, quart_z) = (wx >> 2, wz >> 2);
            let cache_id = self.column_cache_id;
            return with_eval_cache(self.cache_count, |cache| {
                let (base_2d, col_zero) =
                    if let Some(cached) = climate_column_lookup(cache_id, quart_x, quart_z) {
                        cached
                    } else {
                        let ctx_2d = FunctionContext::new(wx, settings.sea_level + 4, wz);
                        let base_2d =
                            settings
                                .climate
                                .sample_2d_channels_cached(ctx_2d, &self.noises, cache);
                        let entry = (
                            base_2d,
                            settings.biome_source.find_zero_depth_column_biome(base_2d),
                        );
                        climate_column_store(cache_id, quart_x, quart_z, entry);
                        entry
                    };
                let target = settings.climate.sample_depth_with_2d(
                    FunctionContext::new(wx, wy, wz),
                    &self.noises,
                    cache,
                    base_2d,
                );
                match col_zero {
                    Some((zero_biome, zero_dist))
                        if settings.biome_source.may_tie(target, zero_biome, zero_dist)
                            || settings.biome_source.on_surface_edge(base_2d) =>
                    {
                        self.stored_tied_biome(wx, wy, wz, cache)
                    }
                    Some((zero_biome, zero_dist)) => settings
                        .biome_source
                        .find_biome_with_column_zero_depth(target, zero_biome, zero_dist),
                    None => self.biome_from_sample(wx, wz, target),
                }
            });
        }
        with_eval_cache(self.cache_count, |cache| {
            let target = settings.climate.sample_cached(
                FunctionContext::new(wx, wy, wz),
                &self.noises,
                cache,
            );
            self.biome_from_sample(wx, wz, target)
        })
    }

    /// Calls `visit` with every biome [`Self::biome_id_at`] gives in the column of quarts at
    /// `(wx, wz)`, some of them more than once.
    pub fn visit_column_biomes(&self, wx: i32, wz: i32, mut visit: impl FnMut(u32)) {
        let settings = &self.settings;
        let heights = (settings.min_y..settings.min_y + settings.height).step_by(4);
        // The climate of the column, and its biome where there is no depth.
        visit(self.biome_id_at(wx, settings.min_y, wz));
        let column = climate_column_lookup(self.column_cache_id, wx >> 2, wz >> 2);
        let Some((base_2d, Some((surface, distance)))) = column else {
            heights.for_each(|wy| visit(self.biome_id_at(wx, wy, wz)));
            return;
        };
        let source = &settings.biome_source;
        let edge = source.on_surface_edge(base_2d);
        with_eval_cache(self.cache_count, |cache| {
            for wy in heights {
                let at = FunctionContext::new(wx, wy, wz);
                let target =
                    (settings.climate).sample_depth_with_2d(at, &self.noises, cache, base_2d);
                if edge || source.may_tie(target, surface, distance) {
                    visit(self.stored_tied_biome(wx, wy, wz, cache));
                } else if settings.dimension == DimensionKind::Overworld && target[4] <= 0.0 {
                    // The overworld's depth only falls with height.
                    visit(surface);
                    return;
                } else {
                    visit(source.find_biome_with_column_zero_depth(target, surface, distance));
                }
            }
        });
    }

    /// Returns the biome registry IDs at 16 block positions sharing the same `wy`.
    pub fn biome_ids_at_y_batch(&self, xs: &[i32; 16], wy: i32, zs: &[i32; 16]) -> [u32; 16] {
        let settings = &self.settings;
        if settings.end_biomes.is_none() && !settings.climate.horizontal_channels_depend_on_y() {
            let cache_id = self.column_cache_id;
            let mut columns: [Option<QuartColumn>; 16] = [None; 16];
            let mut miss_x = [0i32; 16];
            let mut miss_z = [0i32; 16];
            let mut miss_at = [0usize; 16];
            let mut misses = 0usize;
            for i in 0..16 {
                let (quart_x, quart_z) = (xs[i] >> 2, zs[i] >> 2);
                if let Some(cached) = climate_column_lookup(cache_id, quart_x, quart_z) {
                    columns[i] = Some(cached);
                } else {
                    miss_x[misses] = xs[i];
                    miss_z[misses] = zs[i];
                    miss_at[misses] = i;
                    misses += 1;
                }
            }
            return with_eval_cache(self.cache_count, |cache| {
                if misses > 0 {
                    for j in misses..16 {
                        miss_x[j] = miss_x[0];
                        miss_z[j] = miss_z[0];
                    }
                    let base = settings.climate.sample_batch_2d_cached_16(
                        &miss_x,
                        settings.sea_level + 4,
                        &miss_z,
                        &self.noises,
                        cache,
                        false,
                    );
                    for j in 0..misses {
                        let base_2d = base[j];
                        let entry = (
                            base_2d,
                            settings.biome_source.find_zero_depth_column_biome(base_2d),
                        );
                        climate_column_store(cache_id, miss_x[j] >> 2, miss_z[j] >> 2, entry);
                        columns[miss_at[j]] = Some(entry);
                    }
                }
                std::array::from_fn(|i| {
                    let (base_2d, col_zero) = columns[i].expect("column sampled");
                    let target = settings.climate.sample_depth_with_2d(
                        FunctionContext::new(xs[i], wy, zs[i]),
                        &self.noises,
                        cache,
                        base_2d,
                    );
                    match col_zero {
                        Some((zero_biome, zero_dist)) => settings
                            .biome_source
                            .find_biome_with_column_zero_depth(target, zero_biome, zero_dist),
                        None => self.biome_from_sample(xs[i], zs[i], target),
                    }
                })
            });
        }
        with_eval_cache(self.cache_count, |cache| {
            let targets =
                settings
                    .climate
                    .sample_batch_2d_cached_16(xs, wy, zs, &self.noises, cache, true);
            std::array::from_fn(|i| self.biome_from_sample(xs[i], zs[i], targets[i]))
        })
    }

    /// `BiomeSource.findClosestBiome3d` as `/locate biome` asks it: walks columns 32 blocks apart
    /// in a spiral, in each one the heights 64 blocks apart from the origin's outwards, and gives
    /// the first position with a biome of `target_ids`.
    pub fn locate_biome(
        &self,
        target_ids: &[u32],
        origin: [i32; 3],
        radius: i32,
        heights: std::ops::Range<i32>,
    ) -> Option<(i32, i32, i32)> {
        const ACROSS: i32 = 32;
        const UP: i32 = 64;
        let settings = &self.settings;
        let possible = |id: &u32| match &settings.end_biomes {
            Some(end) => [
                end.the_end,
                end.highlands,
                end.midlands,
                end.islands,
                end.barrens,
            ]
            .contains(id),
            None => settings
                .biome_source
                .entries
                .iter()
                .any(|(_, there)| there == id),
        };
        let wanted: Vec<u32> = target_ids.iter().copied().filter(possible).collect();
        if wanted.is_empty() {
            return None;
        }
        let heights = out_from(origin[1], heights.start + 1, heights.end, UP);
        // The biome of a block is that of its 4x4x4 cell.
        let cell = |block: i32| block & !3;
        with_eval_cache(self.cache_count, |cache| {
            spiral(radius.max(0) / ACROSS).find_map(|(dx, dz)| {
                let (x, z) = (origin[0] + dx * ACROSS, origin[2] + dz * ACROSS);
                let y = heights.iter().copied().find(|&y| {
                    let (x, y, z) = (cell(x), cell(y), cell(z));
                    let target = settings.climate.sample_cached(
                        FunctionContext::new(x, y, z),
                        &self.noises,
                        cache,
                    );
                    wanted.contains(&self.biome_from_sample(x, z, target))
                })?;
                Some((x, y, z))
            })
        })
    }

    /// Generates a full chunk at `(chunk_x, chunk_z)` using cell trilinear density interpolation.
    pub fn generate_chunk(&self, chunk_x: i32, chunk_z: i32, info: &impl BlockInfo) -> Chunk {
        thread_local! {
            static GEN_BLOCKS: std::cell::RefCell<Vec<u16>> = const { std::cell::RefCell::new(Vec::new()) };
        }
        let mut blocks = GEN_BLOCKS.with(|cell| std::mem::take(&mut *cell.borrow_mut()));
        let (mut chunk, active_sections) =
            self.generate_chunk_into_u16(chunk_x, chunk_z, &mut blocks);
        for sy in 0..active_sections {
            let _ =
                chunk.sections_mut()[sy].set_blocks_u16(&blocks[sy * 4096..(sy + 1) * 4096], info);
        }
        chunk.compute_heightmaps_from_u16(&blocks[..active_sections * 4096], info);
        GEN_BLOCKS.with(|cell| {
            *cell.borrow_mut() = blocks;
        });
        chunk
    }

    /// Populates biomes on a fresh [`Chunk`] and writes raw terrain + surface block state IDs into
    /// `blocks` (`blocks[y_idx * 256 + lz * 16 + lx]`) without packing block sections or computing
    /// heightmaps yet. Returns `(chunk, active_sections)`.
    pub fn generate_chunk_into_u16(
        &self,
        chunk_x: i32,
        chunk_z: i32,
        blocks: &mut Vec<u16>,
    ) -> (Chunk, usize) {
        let (chunk, sections, _) =
            self.generate_chunk_into_u16_with(chunk_x, chunk_z, blocks, None, false);
        (chunk, sections)
    }

    /// Fast path for `ChunkGenerator.getBaseHeight` (`WORLD_SURFACE_WG` and `OCEAN_FLOOR_WG`):
    /// evaluates only the uncarved 3D noise + aquifer terrain (skipping biomes, surface material
    /// rules, ore veins, carvers, and `Chunk` allocation).
    pub fn generate_base_heights(&self, chunk_x: i32, chunk_z: i32) -> (i32, Vec<[i16; 2]>) {
        thread_local! {
            static HEIGHT_BLOCKS: std::cell::RefCell<Vec<u16>> =
                const { std::cell::RefCell::new(Vec::new()) };
        }
        let min_y = self.settings.min_y;
        let chunk_height = self.settings.height;
        let gen_height = self.settings.gen_height.min(chunk_height) as usize;
        let (air, water) = (self.settings.palette.air, self.settings.palette.water);
        let mut raw = HEIGHT_BLOCKS.with(|cell| std::mem::take(&mut *cell.borrow_mut()));
        let mut eval_cache = take_eval_cache(self.cache_count);
        let _ = self.fill_base_terrain(chunk_x, chunk_z, &mut raw, None, &mut eval_cache);
        let mut columns = vec![[0_i16; 2]; 256];
        for y_idx in (0..gen_height).rev() {
            let row = &raw[y_idx * 256..(y_idx + 1) * 256];
            for (column, &block) in columns.iter_mut().zip(row) {
                if column[0] == 0 && block != air {
                    column[0] = y_idx as i16 + 1;
                }
                if column[1] == 0 && block != air && block != water {
                    column[1] = y_idx as i16 + 1;
                }
            }
        }
        HEIGHT_BLOCKS.with(|cell| {
            let mut slot = cell.borrow_mut();
            if raw.capacity() > slot.capacity() {
                *slot = raw;
            }
        });
        (min_y, columns)
    }

    /// [`Self::generate_chunk_into_u16`] with the terrain adaptation of nearby structures (the
    /// beardifier is added to the final density of every block, outside `interpolated`) and,
    /// when `carve` is set, the caves and ravines. The plain variant stays carver-free because
    /// vanilla's base height queries use the uncarved noise column.
    pub fn generate_chunk_into_u16_with(
        &self,
        chunk_x: i32,
        chunk_z: i32,
        blocks: &mut Vec<u16>,
        beardifier: Option<&crate::beardifier::Beardifier>,
        carve: bool,
    ) -> (Chunk, usize, Vec<CarvedFluid>) {
        let min_y = self.settings.min_y;
        let chunk_height = self.settings.height;
        let gen_height = self.settings.gen_height.min(chunk_height);
        let pal = self.settings.palette;
        let sea_level = self.settings.sea_level;
        let dim = self.settings.dimension;
        let base_x = chunk_x * 16;
        let base_z = chunk_z * 16;
        let mut eval_cache = take_eval_cache(self.cache_count);
        let (max_solid_y, mut aquifer, aquifer_skip_y) =
            self.fill_base_terrain(chunk_x, chunk_z, blocks, beardifier, &mut eval_cache);
        let chunk = Chunk::new(
            min_y,
            chunk_height as u32,
            self.settings.palette.air as u32,
            0,
            16,
            GENERATED_BIOME_BITS,
        )
        .expect("valid chunk dimensions");
        self.finish_chunk_surface_and_biomes(
            chunk_x,
            chunk_z,
            base_x,
            base_z,
            min_y,
            chunk_height,
            gen_height,
            pal,
            sea_level,
            dim,
            carve,
            &max_solid_y,
            &mut aquifer,
            aquifer_skip_y,
            blocks,
            chunk,
        )
    }

    /// How many corner levels need their real densities: from the last of them upwards, every
    /// corner column of the chunk is open and above the sea.
    fn levels_below_open_air(
        &self,
        inner: &DensityFunction,
        (base_x, base_z): (i32, i32),
        (cells_x, cells_y, cells_z): (usize, usize, usize),
        cache: &mut EvalCache,
    ) -> usize {
        let min_y = self.settings.min_y;
        let (cell_w, cell_h) = (self.settings.cell_w.max(1), self.settings.cell_h.max(1));
        let above_sea = (self.settings.sea_level - min_y).max(0) as usize;
        let mut open = above_sea.div_ceil(cell_h).min(cells_y);
        for cz in 0..cells_z {
            let wz = base_z + (cz * cell_w) as i32;
            for cx in 0..cells_x {
                let wx = base_x + (cx * cell_w) as i32;
                let closed = (open..cells_y).rev().find(|&cy| {
                    let ctx = FunctionContext::new(wx, min_y + (cy * cell_h) as i32, wz);
                    inner.upper_limit(ctx, &self.noises, cache) > -1.0e-3
                });
                open = closed.map_or(open, |cy| cy + 1);
            }
        }
        (open + 1).min(cells_y)
    }

    /// The densities of a corner column, shared by the chunks that meet there. Those from the
    /// level `known` on may be any value of an open corner.
    fn corner_column(
        &self,
        inner: &DensityFunction,
        wx: i32,
        wz: i32,
        levels: usize,
        known: usize,
        cache: &mut EvalCache,
    ) -> [f32; CORNER_COLUMN_MAX_Y] {
        let id = self.column_cache_id;
        let (mut values, cached) = corner_column_lookup(id, wx, wz, levels as u16)
            .unwrap_or(([-1.0; CORNER_COLUMN_MAX_Y], 0));
        if cached >= known {
            return values;
        }
        for (level, value) in values.iter_mut().enumerate().take(known).skip(cached) {
            let wy = self.settings.min_y + (level * self.settings.cell_h.max(1)) as i32;
            *value = inner.compute_cached_clamped(
                FunctionContext::new(wx, wy, wz),
                &self.noises,
                cache,
                f64::NEG_INFINITY,
                f64::INFINITY,
            ) as f32;
        }
        corner_column_store(id, wx, wz, levels as u16, known, &values[..levels]);
        values
    }

    fn fill_base_terrain<'a>(
        &'a self,
        chunk_x: i32,
        chunk_z: i32,
        blocks: &mut Vec<u16>,
        beardifier: Option<&crate::beardifier::Beardifier>,
        eval_cache: &'a mut EvalCache,
    ) -> ([i32; 256], Option<Aquifer<'a>>, i32) {
        let beardifier = beardifier.filter(|b| !b.is_empty());
        let min_y = self.settings.min_y;
        let chunk_height = self.settings.height;
        let gen_height = self.settings.gen_height.min(chunk_height);

        let cell_w = self.settings.cell_w.max(1);
        let cell_h = self.settings.cell_h.max(1);
        let cells_x = 16 / cell_w + 1;
        let cells_z = 16 / cell_w + 1;
        let cells_y = (gen_height as usize) / cell_h + 1;

        let base_x = chunk_x * 16;
        let base_z = chunk_z * 16;

        // Pre-warm all 2D `Cached` nodes in post-order across the `5x5` cell corners via batched
        // SIMD noise evaluation so subsequent vertical Y loops hit `slots_2d` with zero misses.
        let prewarm_timer = crate::stage::enter(crate::stage::Stage::Prewarm2d);
        if cells_x * cells_z <= 32 {
            let mut wx_arr = [0i32; 32];
            let mut wz_arr = [0i32; 32];
            let mut k = 0usize;
            for cz in 0..cells_z {
                let wz = base_z + (cz * cell_w) as i32;
                for cx in 0..cells_x {
                    wx_arr[k] = base_x + (cx * cell_w) as i32;
                    wz_arr[k] = wz;
                    k += 1;
                }
            }
            self.settings.final_density.prewarm_2d_caches(
                &wx_arr[..k],
                &wz_arr[..k],
                &self.noises,
                eval_cache,
            );
        }
        drop(prewarm_timer);
        let corners_timer = crate::stage::enter(crate::stage::Stage::Corners);

        // Sample density at cell corners (column-major so 2D caches stay hot across all Y).
        thread_local! {
            static GEN_CORNERS: std::cell::RefCell<Vec<f64>> = const { std::cell::RefCell::new(Vec::new()) };
        }
        let corner_count = cells_x * cells_y * cells_z;
        let mut corners = GEN_CORNERS.with(|cell| std::mem::take(&mut *cell.borrow_mut()));
        corners.clear();
        corners.resize(corner_count, 0.0);
        let idx = |cx: usize, cy: usize, cz: usize| (cy * cells_z + cz) * cells_x + cx;
        // The corners of the levels from here on are open and hold no real density.
        let mut known_levels = cells_y;
        // Vanilla interpolates the `interpolated` input and evaluates the rest per block in f32.
        let exact_inner = self
            .settings
            .final_density
            .sole_interpolated()
            .filter(|_| self.settings.final_density.eval_outer_f32(0.0) == 0.0);

        // `min(squeeze(interpolated(..)), other)`: the first operand is interpolated exactly, the
        // second one is sampled at the corners that matter and interpolated alongside it.
        let min_exact =
            self.settings
                .final_density
                .as_top_level_min()
                .filter(|(primary, secondary)| {
                    !secondary.has_cached_nodes()
                        && primary.sole_interpolated().is_some()
                        && primary.eval_outer_f32(0.0) == 0.0
                });
        let primary_fast = min_exact.and_then(|(primary, _)| OuterSingle::detect(primary));
        thread_local! {
            static GEN_INNER_C: std::cell::RefCell<Vec<f32>> = const { std::cell::RefCell::new(Vec::new()) };
            static GEN_SEC_C: std::cell::RefCell<Vec<f32>> = const { std::cell::RefCell::new(Vec::new()) };
            static GEN_SEC_INPUTS: std::cell::RefCell<Vec<Vec<f32>>> = const { std::cell::RefCell::new(Vec::new()) };
        }
        let mut inner_c = GEN_INNER_C.with(|cell| std::mem::take(&mut *cell.borrow_mut()));
        let mut sec_c = GEN_SEC_C.with(|cell| std::mem::take(&mut *cell.borrow_mut()));
        // The second operand (noodle caves) holds its own `interpolated` nodes: vanilla
        // interpolates each of them and evaluates the expression around them per block.
        let mut sec_nodes: Vec<&DensityFunction> = Vec::new();
        let sec_pure = min_exact
            .is_some_and(|(_, secondary)| secondary.pure_outer_interpolated(&mut sec_nodes))
            && !sec_nodes.is_empty()
            && sec_nodes.len() <= 8;
        let mut sec_inputs = GEN_SEC_INPUTS.with(|cell| std::mem::take(&mut *cell.borrow_mut()));
        thread_local! {
            static SEC_PROG_CACHE: std::cell::RefCell<(usize, Option<crate::density::OuterProgram>)> = const { std::cell::RefCell::new((0, None)) };
        }
        let sec_prog = if sec_pure {
            min_exact.and_then(|(_, secondary)| {
                let key = std::ptr::from_ref(secondary) as usize;
                SEC_PROG_CACHE.with(|cell| {
                    let mut cache = cell.borrow_mut();
                    if cache.0 != key {
                        cache.0 = key;
                        cache.1 = crate::density::OuterProgram::compile(secondary);
                    }
                    cache.1.clone()
                })
            })
        } else {
            None
        };
        // Which corners have the inputs of the second operand.
        let mut sec_known = vec![false; if sec_pure { corner_count } else { 0 }];
        let cell_volume = cell_w * cell_w * cell_h;
        let noodle_secondary = sec_pure
            && sec_nodes.len() == 4
            && sec_prog
                .as_ref()
                .is_some_and(crate::density::OuterProgram::is_noodle_fast);
        #[cfg(target_arch = "x86_64")]
        let fast_outer = min_exact.is_some()
            && primary_fast.is_some()
            && noodle_secondary
            && cell_volume.is_multiple_of(8)
            && cell_volume <= 512
            && std::arch::is_x86_feature_detected!("avx2");
        #[cfg(not(target_arch = "x86_64"))]
        let fast_outer = false;
        if min_exact.is_some() {
            inner_c.clear();
            inner_c.resize(corner_count, 0.0);
            if sec_pure {
                sec_inputs.resize_with(sec_nodes.len(), Vec::new);
                for buf in &mut sec_inputs[..sec_nodes.len()] {
                    buf.clear();
                    buf.resize(corner_count, 0.0);
                }
            } else {
                sec_c.clear();
                sec_c.resize(corner_count, 1.0e9);
            }
        }

        if let Some((primary, secondary)) = self.settings.final_density.as_top_level_min()
            && !secondary.has_cached_nodes()
            && exact_inner.is_none()
        {
            let inner_opt = primary.sole_interpolated().filter(|_| min_exact.is_some());
            let use_corner_cache = inner_opt.is_some() && cells_y <= CORNER_COLUMN_MAX_Y;
            let mut y_has_pos = [false; 128];
            let mut y_has_pos_heap = if cells_y > 128 {
                vec![false; cells_y]
            } else {
                Vec::new()
            };
            let y_flags: &mut [bool] = if cells_y <= 128 {
                &mut y_has_pos[..cells_y]
            } else {
                &mut y_has_pos_heap
            };
            if let Some(inner) = inner_opt.filter(|_| use_corner_cache) {
                // Cells that are open at every corner are skipped above the sea and the aquifer,
                // whatever their densities are: high above the ground those are not computed.
                if self.settings.dimension == DimensionKind::Overworld && beardifier.is_none() {
                    known_levels = self.levels_below_open_air(
                        inner,
                        (base_x, base_z),
                        (cells_x, cells_y, cells_z),
                        eval_cache,
                    );
                }
                for cz in 0..cells_z {
                    let wz = base_z + (cz * cell_w) as i32;
                    for cx in 0..cells_x {
                        let wx = base_x + (cx * cell_w) as i32;
                        let column =
                            self.corner_column(inner, wx, wz, cells_y, known_levels, eval_cache);
                        for cy in 0..cells_y {
                            let v = column[cy];
                            inner_c[idx(cx, cy, cz)] = v;
                            let val = f64::from(primary.eval_outer_f32(v));
                            corners[idx(cx, cy, cz)] = val;
                            if val > 0.0 {
                                y_flags[cy] = true;
                            }
                        }
                    }
                }
            } else {
                for cz in 0..cells_z {
                    let wz = base_z + (cz * cell_w) as i32;
                    for cx in 0..cells_x {
                        let wx = base_x + (cx * cell_w) as i32;
                        for cy in 0..cells_y {
                            let wy = min_y + (cy * cell_h) as i32;
                            let val = inner_opt.unwrap_or(primary).compute_cached_clamped(
                                FunctionContext::new(wx, wy, wz),
                                &self.noises,
                                eval_cache,
                                f64::NEG_INFINITY,
                                f64::INFINITY,
                            );
                            let val = if inner_opt.is_some() {
                                inner_c[idx(cx, cy, cz)] = val as f32;
                                f64::from(primary.eval_outer_f32(val as f32))
                            } else {
                                val
                            };
                            corners[idx(cx, cy, cz)] = val;
                            if val > 0.0 {
                                y_flags[cy] = true;
                            }
                        }
                    }
                }
            }
            // The second operand counts in every cell with a solid corner of the first one. The
            // loop lowers `corners`, so the signs are taken before it.
            let primary_solid: Vec<bool> = corners.iter().map(|&v| v > 0.0).collect();
            for cz in 0..cells_z {
                let wz = base_z + (cz * cell_w) as i32;
                let z0 = cz.saturating_sub(1);
                let z1 = (cz + 1).min(cells_z - 1);
                for cx in 0..cells_x {
                    let wx = base_x + (cx * cell_w) as i32;
                    let x0 = cx.saturating_sub(1);
                    let x1 = (cx + 1).min(cells_x - 1);
                    for cy in 0..cells_y {
                        let y0 = cy.saturating_sub(1);
                        let y1 = (cy + 1).min(cells_y - 1);
                        let i = idx(cx, cy, cz);
                        // The beardifier can also fill cells without a solid corner.
                        let mut near_pos = primary_solid[i]
                            || beardifier.is_some_and(|b| {
                                let (w, h) = (cell_w as i32, cell_h as i32);
                                let wy = min_y + cy as i32 * h;
                                b.affects_box([wx - w, wy - h, wz - w], [wx + w, wy + h, wz + w])
                            });
                        if !near_pos && !y_flags[y0..=y1].iter().any(|&p| p) {
                            continue;
                        }
                        if !near_pos {
                            'nbr: for ny in y0..=y1 {
                                if !y_flags[ny] {
                                    continue;
                                }
                                for nz in z0..=z1 {
                                    for nx in x0..=x1 {
                                        if primary_solid[idx(nx, ny, nz)] {
                                            near_pos = true;
                                            break 'nbr;
                                        }
                                    }
                                }
                            }
                        }
                        if near_pos {
                            let wy = min_y + (cy * cell_h) as i32;
                            let ctx = FunctionContext::new(wx, wy, wz);
                            let s = if sec_pure {
                                sec_known[i] = true;
                                let mut vals = [0.0f32; 8];
                                let n = sec_nodes.len();
                                if n <= vals.len() {
                                    for (k, (node, values)) in
                                        sec_nodes.iter().zip(&mut sec_inputs).enumerate()
                                    {
                                        let v = node.compute(ctx, &self.noises) as f32;
                                        values[i] = v;
                                        vals[k] = v;
                                    }
                                    f64::from(secondary.eval_outer_multi_f32(&vals[..n], 0))
                                } else {
                                    let mut dyn_vals = Vec::with_capacity(n);
                                    for (node, values) in sec_nodes.iter().zip(&mut sec_inputs) {
                                        let v = node.compute(ctx, &self.noises) as f32;
                                        values[i] = v;
                                        dyn_vals.push(v);
                                    }
                                    f64::from(secondary.eval_outer_multi_f32(&dyn_vals, 0))
                                }
                            } else {
                                let s = secondary.compute(ctx, &self.noises);
                                if min_exact.is_some() {
                                    sec_c[i] = s as f32;
                                }
                                s
                            };
                            if s < corners[i] {
                                corners[i] = s;
                            }
                        }
                    }
                }
            }
        } else {
            for cz in 0..cells_z {
                let wz = base_z + (cz * cell_w) as i32;
                for cx in 0..cells_x {
                    let wx = base_x + (cx * cell_w) as i32;
                    for cy in 0..cells_y {
                        let wy = min_y + (cy * cell_h) as i32;
                        corners[idx(cx, cy, cz)] = exact_inner
                            .unwrap_or(&self.settings.final_density)
                            .compute_cached_clamped(
                                FunctionContext::new(wx, wy, wz),
                                &self.noises,
                                eval_cache,
                                f64::NEG_INFINITY,
                                f64::INFINITY,
                            );
                    }
                }
            }
        }

        drop(corners_timer);
        let _cell_fill_timer = crate::stage::enter(crate::stage::Stage::CellFill);
        let pal = self.settings.palette;
        let sea_level = self.settings.sea_level;
        let dim = self.settings.dimension;
        let top_gen_y = min_y + gen_height - 1;
        let mut max_solid_y = [min_y; 256];
        let total_blocks = (chunk_height as usize) * 256;
        blocks.clear();
        blocks.resize(total_blocks, pal.air);

        // Vanilla's aquifer decides the fluid of every non-solid block (overworld only).
        let mut aquifer = if dim == DimensionKind::Overworld {
            self.settings.aquifer.as_deref().map(move |config| {
                Aquifer::new(
                    config,
                    &self.noises,
                    eval_cache,
                    [base_x, min_y, base_z],
                    [base_x + 15, min_y + gen_height - 1, base_z + 15],
                )
            })
        } else {
            None
        };
        let aquifer_skip_y = aquifer
            .as_ref()
            .map_or(i32::MIN, |a| a.skip_sampling_above_y);
        // The lowest cell without real densities has to lie where open cells are skipped.
        let first_open = min_y + (known_levels as i32 - 1) * cell_h as i32;
        if known_levels < cells_y
            && first_open <= aquifer_skip_y
            && let Some(inner) = min_exact.and_then(|(primary, _)| primary.sole_interpolated())
        {
            let mut cache = take_eval_cache(self.cache_count);
            for cz in 0..cells_z {
                for cx in 0..cells_x {
                    let wx = base_x + (cx * cell_w) as i32;
                    let wz = base_z + (cz * cell_w) as i32;
                    let column = self.corner_column(inner, wx, wz, cells_y, cells_y, &mut cache);
                    for cy in known_levels..cells_y {
                        inner_c[idx(cx, cy, cz)] = column[cy];
                        corners[idx(cx, cy, cz)] =
                            min_exact.map_or(0.0, |(p, _)| f64::from(p.eval_outer_f32(column[cy])));
                    }
                }
            }
        }
        let material_bedrock = self.settings.material.is_some();
        // The bedrock floor (and the nether's roof) are `vertical_gradient` surface rules.
        let bedrock_floor = (!material_bedrock && dim != DimensionKind::End).then(|| {
            GradientRandom::new(
                self.seed,
                dim == DimensionKind::Nether,
                "minecraft:bedrock_floor",
            )
        });
        let bedrock_roof = (!material_bedrock && dim == DimensionKind::Nether)
            .then(|| GradientRandom::new(self.seed, true, "minecraft:bedrock_roof"));
        let is_bedrock = |wx: i32, wy: i32, wz: i32| -> bool {
            if material_bedrock {
                return false;
            }
            if wy < min_y + 5
                && bedrock_floor
                    .as_ref()
                    .is_some_and(|r| r.test(wx, wy, wz, min_y, min_y + 5))
            {
                return true;
            }
            wy >= top_gen_y - 5
                && bedrock_roof
                    .as_ref()
                    .is_some_and(|r| !r.test(wx, wy, wz, top_gen_y - 5, top_gen_y))
        };

        // Trilinearly interpolate within each cell and place base blocks (heightmaps updated once at end).
        let mut cell_dens = [0.0f32; 512];
        let mut cell_sec = [0.0f32; 512];
        let mut cell_nodes = [[0.0f32; 512]; 8];
        for cy in 0..(cells_y - 1) {
            let cell_wy_base = min_y + (cy * cell_h) as i32;
            let cell_wy_end = cell_wy_base + cell_h as i32;
            for cz in 0..(cells_z - 1) {
                for cx in 0..(cells_x - 1) {
                    let c000 = corners[idx(cx, cy, cz)];
                    let c100 = corners[idx(cx + 1, cy, cz)];
                    let c010 = corners[idx(cx, cy + 1, cz)];
                    let c110 = corners[idx(cx + 1, cy + 1, cz)];
                    let c001 = corners[idx(cx, cy, cz + 1)];
                    let c101 = corners[idx(cx + 1, cy, cz + 1)];
                    let c011 = corners[idx(cx, cy + 1, cz + 1)];
                    let c111 = corners[idx(cx + 1, cy + 1, cz + 1)];

                    // The beardifier is added per block, so its cells cannot use the corner shortcuts.
                    let near_beard = beardifier.is_some_and(|b| {
                        b.affects_box(
                            [
                                base_x + (cx * cell_w) as i32,
                                cell_wy_base,
                                base_z + (cz * cell_w) as i32,
                            ],
                            [
                                base_x + ((cx + 1) * cell_w) as i32,
                                cell_wy_end,
                                base_z + ((cz + 1) * cell_w) as i32,
                            ],
                        )
                    });
                    let near_beard_cover = near_beard
                        && beardifier.is_some_and(|b| {
                            b.covers_box(
                                [
                                    base_x + (cx * cell_w) as i32,
                                    cell_wy_base,
                                    base_z + (cz * cell_w) as i32,
                                ],
                                [
                                    base_x + ((cx + 1) * cell_w) as i32,
                                    cell_wy_end,
                                    base_z + ((cz + 1) * cell_w) as i32,
                                ],
                            )
                        });
                    let cell_corners = |a: &[f32]| {
                        [
                            a[idx(cx, cy, cz)],
                            a[idx(cx + 1, cy, cz)],
                            a[idx(cx, cy + 1, cz)],
                            a[idx(cx + 1, cy + 1, cz)],
                            a[idx(cx, cy, cz + 1)],
                            a[idx(cx + 1, cy, cz + 1)],
                            a[idx(cx, cy + 1, cz + 1)],
                            a[idx(cx + 1, cy + 1, cz + 1)],
                        ]
                    };
                    // Fast skip: if all 8 corners are <= 0 above sea level (and in End or Overworld), the cell is air.
                    // With a second operand the first one alone must be open at every corner: corners
                    // opened by different operands say nothing about the blocks between them.
                    let all_non_pos = !near_beard_cover
                        && c000 <= 0.0
                        && c100 <= 0.0
                        && c010 <= 0.0
                        && c110 <= 0.0
                        && c001 <= 0.0
                        && c101 <= 0.0
                        && c011 <= 0.0
                        && c111 <= 0.0
                        && (min_exact.is_none()
                            || cell_corners(&inner_c).iter().all(|&v| v <= 0.0));
                    if all_non_pos
                        && ((dim != DimensionKind::Nether
                            && cell_wy_base >= sea_level
                            && cell_wy_base > aquifer_skip_y)
                            || (dim == DimensionKind::Nether
                                && cell_wy_base > sea_level
                                && cell_wy_end <= top_gen_y))
                    {
                        continue;
                    }
                    // Fast fill: all-water cell below sea level in Overworld without trilinear math.
                    if dim == DimensionKind::Overworld
                        && all_non_pos
                        && cell_wy_base > min_y
                        && cell_wy_end <= sea_level
                        && cell_wy_base > aquifer_skip_y
                    {
                        for dy in 0..cell_h {
                            let y_off = ((cell_wy_base + dy as i32 - min_y) as usize) * 256;
                            for dz in 0..cell_w {
                                let row = y_off + (cz * cell_w + dz) * 16 + cx * cell_w;
                                blocks[row..row + cell_w].fill(pal.water);
                            }
                        }
                        continue;
                    }
                    // Fast fill: all-solid underground/interior cell with uniform material.
                    let all_pos = !near_beard
                        && c000 > 0.0
                        && c100 > 0.0
                        && c010 > 0.0
                        && c110 > 0.0
                        && c001 > 0.0
                        && c101 > 0.0
                        && c011 > 0.0
                        && c111 > 0.0
                        && (!sec_pure
                            || (noodle_secondary
                                && !noodle_may_open_cell(std::array::from_fn(|i| {
                                    cell_corners(&sec_inputs[i])
                                }))));
                    if all_pos {
                        let solid_state = match dim {
                            DimensionKind::Overworld
                                if cell_wy_base > min_y && cell_wy_end <= 0 =>
                            {
                                Some(pal.deepslate)
                            }
                            DimensionKind::Overworld
                                if cell_wy_base > min_y && cell_wy_base >= 0 =>
                            {
                                Some(pal.stone)
                            }
                            DimensionKind::Nether
                                if cell_wy_base > min_y && cell_wy_end <= top_gen_y =>
                            {
                                Some(pal.netherrack)
                            }
                            DimensionKind::End => Some(pal.end_stone),
                            _ => None,
                        };
                        if let Some(fill_state) = solid_state {
                            for dy in 0..cell_h {
                                let y_off = ((cell_wy_base + dy as i32 - min_y) as usize) * 256;
                                for dz in 0..cell_w {
                                    let row = y_off + (cz * cell_w + dz) * 16 + cx * cell_w;
                                    blocks[row..row + cell_w].fill(fill_state);
                                }
                            }
                            if dim == DimensionKind::Overworld {
                                let top_y = cell_wy_end - 1;
                                for dz in 0..cell_w {
                                    let lz = cz * cell_w + dz;
                                    for dx in 0..cell_w {
                                        let col = lz * 16 + cx * cell_w + dx;
                                        if top_y > max_solid_y[col] {
                                            max_solid_y[col] = top_y;
                                        }
                                    }
                                }
                            }
                            continue;
                        }
                    }

                    // Vanilla's float cell interpolation (`InterpolatedFunction.fillCell`): lerp along z,
                    // then x, then step the remaining y gradient with `value += valueStep`.
                    let fill = |out: &mut [f32; 512], v: [f32; 8]| {
                        let lerp = |a: f32, p0: f32, p1: f32| p0 + a * (p1 - p0);
                        let inv_xz = 1.0f32 / cell_w as f32;
                        let inv_y = 1.0f32 / cell_h as f32;
                        let [v000, v100, v010, v110, v001, v101, v011, v111] = v;
                        let y_stride = cell_w * cell_w;
                        debug_assert!(cell_h * y_stride <= 512);
                        let out_ptr = out.as_mut_ptr();
                        for dz in 0..cell_w {
                            let az = dz as f32 * inv_xz;
                            let v00 = lerp(az, v000, v001);
                            let v01 = lerp(az, v010, v011);
                            let v10 = lerp(az, v100, v101);
                            let v11 = lerp(az, v110, v111);
                            for dx in 0..cell_w {
                                let ax = dx as f32 * inv_xz;
                                let v_0 = lerp(ax, v00, v10);
                                let v_1 = lerp(ax, v01, v11);
                                let step = (v_1 - v_0) * inv_y;
                                let mut value = v_0;
                                let mut at = dz * cell_w + dx;
                                for _ in 0..cell_h {
                                    // SAFETY: `cell_h * cell_w * cell_w <= 512`, the slice length.
                                    unsafe { *out_ptr.add(at) = value };
                                    at += y_stride;
                                    value += step;
                                }
                            }
                        }
                    };
                    if fast_outer {
                        // Overworld fast path: one shared interpolation loop fills the primary
                        // density cell and the four noodle-cave node cells together.
                        let g = |dx: usize, dy: usize, dz: usize, a: &[f32]| {
                            a[idx(cx + dx, cy + dy, cz + dz)]
                        };
                        let pick = |a: &[f32]| {
                            [
                                g(0, 0, 0, a),
                                g(1, 0, 0, a),
                                g(0, 1, 0, a),
                                g(1, 1, 0, a),
                                g(0, 0, 1, a),
                                g(1, 0, 1, a),
                                g(0, 1, 1, a),
                                g(1, 1, 1, a),
                            ]
                        };
                        // SAFETY: `fast_outer` requires `sec_pure` with exactly four inputs.
                        let sec = |i: usize| unsafe { sec_inputs.get_unchecked(i) };
                        let corners_many = [
                            pick(&inner_c),
                            pick(sec(0)),
                            pick(sec(1)),
                            pick(sec(2)),
                            pick(sec(3)),
                        ];
                        let dsts = [
                            cell_dens.as_mut_ptr(),
                            cell_nodes[0].as_mut_ptr(),
                            cell_nodes[1].as_mut_ptr(),
                            cell_nodes[2].as_mut_ptr(),
                            cell_nodes[3].as_mut_ptr(),
                        ];
                        if (cell_w, cell_h) == (4, 8) {
                            #[cfg(target_arch = "x86_64")]
                            // SAFETY: fast_outer requires runtime AVX2 support.
                            unsafe {
                                fill_4x4x8(&mut cell_dens, corners_many[0]);
                                for (dst, c) in cell_nodes.iter_mut().zip(&corners_many[1..]) {
                                    fill_4x4x8(dst, *c);
                                }
                            }
                        } else {
                            // SAFETY: each destination has 512 floats and cell_volume <= 512.
                            unsafe {
                                fill_many_5(dsts, corners_many, cell_w, cell_h);
                            }
                        }
                        #[cfg(target_arch = "x86_64")]
                        // SAFETY: AVX2 was detected above and `primary_fast` is set.
                        unsafe {
                            transform_cell_outer_avx2(
                                primary_fast.unwrap(),
                                &mut cell_dens[..cell_volume],
                                &cell_nodes,
                            );
                        }
                    } else if min_exact.is_some() {
                        let g = |dx: usize, dy: usize, dz: usize, a: &[f32]| {
                            a[idx(cx + dx, cy + dy, cz + dz)]
                        };
                        let pick = |a: &[f32]| {
                            [
                                g(0, 0, 0, a),
                                g(1, 0, 0, a),
                                g(0, 1, 0, a),
                                g(1, 1, 0, a),
                                g(0, 0, 1, a),
                                g(1, 0, 1, a),
                                g(0, 1, 1, a),
                                g(1, 1, 1, a),
                            ]
                        };
                        fill(&mut cell_dens, pick(&inner_c));
                        if sec_pure {
                            for (cell, values) in cell_nodes.iter_mut().zip(&sec_inputs) {
                                fill(cell, pick(values));
                            }
                        } else {
                            fill(&mut cell_sec, pick(&sec_c));
                        }
                    } else {
                        fill(
                            &mut cell_dens,
                            [
                                c000 as f32,
                                c100 as f32,
                                c010 as f32,
                                c110 as f32,
                                c001 as f32,
                                c101 as f32,
                                c011 as f32,
                                c111 as f32,
                            ],
                        );
                    }
                    let x_base = base_x + (cx * cell_w) as i32;
                    let z_base = base_z + (cz * cell_w) as i32;
                    let sec_open = sec_pure
                        && (0..8).any(|c| {
                            !sec_known[idx(cx + (c & 1), cy + (c >> 1 & 1), cz + (c >> 2))]
                        });
                    // In the common case every density is final. Only non-solid
                    // blocks need aquifer work, in the original Y/Z/X order.
                    if fast_outer
                        && (cell_w, cell_h) == (4, 8)
                        && material_bedrock
                        && !near_beard_cover
                        && !sec_open
                        && let Some(aq) = aquifer.as_mut()
                    {
                        for dy in 0..8 {
                            let wy = cell_wy_base + dy as i32;
                            let solid = if wy < 0 { pal.deepslate } else { pal.stone };
                            for dz in 0..4 {
                                let col = (cz * 4 + dz) * 16 + cx * 4;
                                let start = (cy * 8 + dy) * 256 + col;
                                let row = &mut blocks[start..start + 4];
                                let d = (dy * 4 + dz) * 4;
                                for dx in 0..4 {
                                    let v = cell_dens[d + dx];
                                    let state = if v > 0.0 {
                                        solid
                                    } else {
                                        let fluid = if wy > aquifer_skip_y {
                                            Some(aq.global_fluid_at(wy))
                                        } else {
                                            aq.compute_substance(
                                                x_base + dx as i32,
                                                wy,
                                                z_base + dz as i32,
                                                f64::from(v),
                                            )
                                        };
                                        match fluid {
                                            None => solid,
                                            Some(Fluid::Water) => pal.water,
                                            Some(Fluid::Lava) => pal.lava,
                                            Some(Fluid::Air) => pal.air,
                                        }
                                    };
                                    row[dx] = state;
                                    if state != pal.air && state != pal.water {
                                        max_solid_y[col + dx] = wy;
                                    }
                                }
                            }
                        }
                        continue;
                    }
                    let mut sec_missing = sec_open;
                    for dy in 0..cell_h {
                        let wy = cell_wy_base + dy as i32;
                        let y_off = ((wy - min_y) as usize) * 256;
                        for dz in 0..cell_w {
                            let lz = cz * cell_w + dz;
                            let z_off = y_off + lz * 16;
                            let wz = z_base + dz as i32;
                            for dx in 0..cell_w {
                                let lx = cx * cell_w + dx;
                                let wx = x_base + dx as i32;
                                let cell = (dy * cell_w + dz) * cell_w + dx;
                                // SAFETY: `cell < cell_w * cell_w * cell_h <= 512`.
                                let interpolated = unsafe { *cell_dens.get_unchecked(cell) };
                                let density = if fast_outer {
                                    f64::from(interpolated)
                                } else if let Some((primary, secondary)) = min_exact {
                                    let i = cell;
                                    let other = if sec_pure {
                                        if let Some(prog) = &sec_prog {
                                            prog.eval_cells(&cell_nodes, i)
                                        } else {
                                            let mut vals = [0.0f32; 8];
                                            for k in 0..sec_nodes.len() {
                                                vals[k] = cell_nodes[k][i];
                                            }
                                            secondary.eval_outer_multi_f32(&vals, 0)
                                        }
                                    } else {
                                        cell_sec[i]
                                    };
                                    let p = match primary_fast {
                                        Some(fast) => fast.eval(interpolated),
                                        None => primary.eval_outer_f32(interpolated),
                                    };
                                    f64::from(p.min(other))
                                } else if exact_inner.is_some() {
                                    f64::from(
                                        self.settings.final_density.eval_outer_f32(interpolated),
                                    )
                                } else {
                                    f64::from(interpolated)
                                };

                                let density = match beardifier {
                                    Some(b) if near_beard_cover => {
                                        f64::from(density as f32 + b.sample(wx, wy, wz))
                                    }
                                    _ => density,
                                };
                                let state = match dim {
                                    DimensionKind::Overworld => {
                                        let is_bedrock = density > 0.0 && is_bedrock(wx, wy, wz);
                                        if is_bedrock {
                                            pal.bedrock
                                        } else if density > 0.0 {
                                            if wy < 0 { pal.deepslate } else { pal.stone }
                                        } else if let Some(aq) = aquifer.as_mut() {
                                            let substance = if wy > aquifer_skip_y {
                                                Some(aq.global_fluid_at(wy))
                                            } else {
                                                aq.compute_substance(wx, wy, wz, density)
                                            };
                                            // The first operand opened the whole cell, so the
                                            // second one was left out. It counts where the
                                            // barrier between two fluids closes the block.
                                            let substance = if substance.is_none() && sec_open {
                                                if sec_missing {
                                                    sec_missing = false;
                                                    for c in 0..8 {
                                                        let (x, y, z) = (
                                                            cx + (c & 1),
                                                            cy + (c >> 1 & 1),
                                                            cz + (c >> 2),
                                                        );
                                                        let i = idx(x, y, z);
                                                        if std::mem::replace(
                                                            &mut sec_known[i],
                                                            true,
                                                        ) {
                                                            continue;
                                                        }
                                                        let ctx = FunctionContext::new(
                                                            base_x + (x * cell_w) as i32,
                                                            min_y + (y * cell_h) as i32,
                                                            base_z + (z * cell_w) as i32,
                                                        );
                                                        for (node, values) in
                                                            sec_nodes.iter().zip(&mut sec_inputs)
                                                        {
                                                            values[i] = node
                                                                .compute(ctx, &self.noises)
                                                                as f32;
                                                        }
                                                    }
                                                    for (cell, values) in
                                                        cell_nodes.iter_mut().zip(&sec_inputs)
                                                    {
                                                        fill(cell, cell_corners(values));
                                                    }
                                                }
                                                let mut vals = [0.0f32; 8];
                                                for (val, nodes) in vals.iter_mut().zip(&cell_nodes)
                                                {
                                                    *val = nodes[cell];
                                                }
                                                let other =
                                                    min_exact.map_or(0.0, |(_, secondary)| {
                                                        f64::from(
                                                            secondary
                                                                .eval_outer_multi_f32(&vals, 0),
                                                        )
                                                    });
                                                if other < density {
                                                    aq.compute_substance(wx, wy, wz, other)
                                                } else {
                                                    None
                                                }
                                            } else {
                                                substance
                                            };
                                            match substance {
                                                None if wy < 0 => pal.deepslate,
                                                None => pal.stone,
                                                Some(Fluid::Water) => pal.water,
                                                Some(Fluid::Lava) => pal.lava,
                                                Some(Fluid::Air) => pal.air,
                                            }
                                        } else if wy < sea_level {
                                            pal.water
                                        } else {
                                            pal.air
                                        }
                                    }
                                    DimensionKind::Nether => {
                                        if density > 0.0
                                            && is_bedrock(
                                                base_x + lx as i32,
                                                wy,
                                                base_z + lz as i32,
                                            )
                                        {
                                            pal.bedrock
                                        } else if density > 0.0 {
                                            pal.netherrack
                                        } else if wy < sea_level.min(-54) {
                                            self.settings.deep_lava
                                        } else if wy < sea_level {
                                            pal.lava
                                        } else {
                                            pal.air
                                        }
                                    }
                                    DimensionKind::End => {
                                        if density > 0.0 {
                                            pal.end_stone
                                        } else {
                                            pal.air
                                        }
                                    }
                                };

                                if state != pal.air {
                                    blocks[z_off + lx] = state;
                                    if dim == DimensionKind::Overworld && state != pal.water {
                                        let col = lz * 16 + lx;
                                        if wy > max_solid_y[col] {
                                            max_solid_y[col] = wy;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        GEN_CORNERS.with(|cell| {
            let mut slot = cell.borrow_mut();
            if corners.capacity() > slot.capacity() {
                *slot = corners;
            }
        });
        GEN_INNER_C.with(|cell| {
            let mut slot = cell.borrow_mut();
            if inner_c.capacity() > slot.capacity() {
                *slot = inner_c;
            }
        });
        GEN_SEC_C.with(|cell| {
            let mut slot = cell.borrow_mut();
            if sec_c.capacity() > slot.capacity() {
                *slot = sec_c;
            }
        });
        GEN_SEC_INPUTS.with(|cell| {
            let mut slot = cell.borrow_mut();
            if sec_inputs.capacity() >= slot.capacity() {
                *slot = sec_inputs;
            }
        });

        // Underground noise caves below solid terrain must stay air (or deep lava at y <= -55),
        // never flooded to sea level like open ocean/river basins. Iterate in [y][z][x] memory
        // order so each Y-slice is a contiguous 256-entry L1-cache scan.
        if dim == DimensionKind::Overworld && self.settings.aquifer.is_none() {
            let lava_or_air = |wy: i32| {
                if wy <= -55 && pal.lava != 0 {
                    pal.lava
                } else {
                    pal.air
                }
            };
            let cap_hi = sea_level.min(min_y + chunk_height);
            for wy in (min_y + 1)..cap_hi {
                let row_off = ((wy - min_y) as usize) * 256;
                let row = &mut blocks[row_off..row_off + 256];
                let replacement = lava_or_air(wy);
                for (cell, &top_y) in row.iter_mut().zip(max_solid_y.iter()) {
                    if *cell == pal.water && wy < top_y {
                        *cell = replacement;
                    }
                }
            }
        }

        (max_solid_y, aquifer, aquifer_skip_y)
    }

    /// [`Self::fill_biomes_in_order`] for the chunk at `chunk`.
    fn ordered_biomes(
        &self,
        chunk: (i32, i32),
        sections: usize,
        cache: &mut EvalCache,
    ) -> Vec<[u32; 64]> {
        let base = (chunk.0 * 16, chunk.1 * 16);
        let columns = std::array::from_fn(|i| {
            let (x, z) = (base.0 + (i as i32 & 3) * 4, base.1 + (i as i32 >> 2) * 4);
            self.settings.climate.sample_2d_channels_cached(
                FunctionContext::new(x, self.settings.sea_level + 4, z),
                &self.noises,
                cache,
            )
        });
        let mut biomes = vec![[0u32; 64]; sections];
        self.fill_biomes_in_order(base, &columns, cache, &mut biomes);
        biomes
    }

    /// The biome a chunk stores at a block whose climate is as close to a second biome.
    #[cold]
    fn stored_tied_biome(&self, wx: i32, wy: i32, wz: i32, cache: &mut EvalCache) -> u32 {
        type Tied = ((u64, i32, i32), Vec<[u32; 64]>);
        const KEPT: usize = 16;
        thread_local! {
            static CHUNKS: std::cell::RefCell<std::collections::VecDeque<Tied>> =
                const { std::cell::RefCell::new(std::collections::VecDeque::new()) };
        }
        let key = (self.column_cache_id, wx >> 4, wz >> 4);
        // The chunks of the Nether are taller than its terrain.
        let sections = (self.settings.height as usize / 16).max(16);
        let y = (wy - self.settings.min_y).clamp(0, sections as i32 * 16 - 1) as usize >> 2;
        let cell = ((y & 3) * 4 + (wz as usize >> 2 & 3)) * 4 + (wx as usize >> 2 & 3);
        CHUNKS.with_borrow_mut(|chunks| {
            if let Some((_, biomes)) = chunks.iter().find(|(at, _)| *at == key) {
                return biomes[y >> 2][cell];
            }
            let biomes = self.ordered_biomes((key.1, key.2), sections, cache);
            let biome = biomes[y >> 2][cell];
            if chunks.len() == KEPT {
                chunks.pop_front();
            }
            chunks.push_back((key, biomes));
            biome
        })
    }

    /// The biomes of a chunk, looked up in the order of `LevelChunkSection.fillBiomesFromNoise`,
    /// each search starting from the last result: that decides between equally close biomes.
    fn fill_biomes_in_order(
        &self,
        (base_x, base_z): (i32, i32),
        base_2ds: &[[f32; 6]; 16],
        cache: &mut EvalCache,
        sections: &mut [[u32; 64]],
    ) {
        let mut last = None;
        for (sy, biomes) in sections.iter_mut().enumerate() {
            for (bx, by, bz) in (0..64).map(|i| (i >> 4, (i >> 2) & 3, i & 3)) {
                let target = self.settings.climate.sample_depth_with_2d(
                    FunctionContext::new(
                        base_x + bx * 4,
                        self.settings.min_y + (sy as i32 * 4 + by) * 4,
                        base_z + bz * 4,
                    ),
                    &self.noises,
                    cache,
                    base_2ds[(bz * 4 + bx) as usize],
                );
                let source = &self.settings.biome_source;
                if let Some(biome) = source.find_biome_after(target, &mut last) {
                    biomes[((by * 4 + bz) * 4 + bx) as usize] = biome;
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_chunk_surface_and_biomes(
        &self,
        chunk_x: i32,
        chunk_z: i32,
        base_x: i32,
        base_z: i32,
        min_y: i32,
        chunk_height: i32,
        gen_height: i32,
        pal: TerrainPalette,
        sea_level: i32,
        dim: DimensionKind,
        carve: bool,
        max_solid_y: &[i32; 256],
        aquifer: &mut Option<Aquifer<'_>>,
        aquifer_skip_y: i32,
        blocks: &mut [u16],
        mut chunk: Chunk,
    ) -> (Chunk, usize, Vec<CarvedFluid>) {
        let _ = (sea_level, max_solid_y);
        let top_gen_y = min_y + gen_height - 1;
        let mut surface_cache = take_eval_cache(self.cache_count);
        if let Some(aquifer) = aquifer {
            aquifer.swap_cache(&mut surface_cache);
        }
        let biomes_timer = crate::stage::enter(crate::stage::Stage::Biomes);
        // Populate 4x4x4 biome cells (fast 2D path when climate does not depend on Y) and
        // capture 4x4 surface biome ids for biome-aware surface material placement.
        let sections = (chunk_height as usize) / 16;
        let climate_varies_y = self.settings.climate.depends_on_y();
        let mut surface_biomes_4x4 = [0u32; 16];
        let mut chunk_columns: Option<[Option<[f32; 6]>; 16]> = None;
        let mut section_biomes: Vec<[u32; 64]> = Vec::new();
        section_biomes.clear();
        section_biomes.resize(sections, [0u32; 64]);

        if !climate_varies_y {
            let mut xs = [0i32; 16];
            let mut zs = [0i32; 16];
            for bz in 0..4 {
                for bx in 0..4 {
                    let i = bz * 4 + bx;
                    xs[i] = base_x + (bx * 4) as i32;
                    zs[i] = base_z + (bz * 4) as i32;
                }
            }
            let targets = self.settings.climate.sample_batch_2d_cached_16(
                &xs,
                min_y + 64,
                &zs,
                &self.noises,
                &mut surface_cache,
                true,
            );
            let mut surf_sec = [0u32; 64];
            for i in 0..16 {
                let biome_id = self.biome_from_sample(xs[i], zs[i], targets[i]);
                surface_biomes_4x4[i] = biome_id;
                let bz = i >> 2;
                let bx = i & 3;
                for by in 0..4 {
                    surf_sec[(by * 4 + bz) * 4 + bx] = biome_id;
                }
            }
            section_biomes.fill(surf_sec);
            if self.settings.end_biomes.is_none()
                && targets
                    .iter()
                    .any(|&target| self.settings.biome_source.on_surface_edge(target))
            {
                self.fill_biomes_in_order(
                    (base_x, base_z),
                    &targets,
                    &mut surface_cache,
                    &mut section_biomes,
                );
            }
        } else if !self.settings.climate.horizontal_channels_depend_on_y() {
            let mut xs = [0i32; 16];
            let mut zs = [0i32; 16];
            for bz in 0..4 {
                for bx in 0..4 {
                    let i = bz * 4 + bx;
                    xs[i] = base_x + (bx * 4) as i32;
                    zs[i] = base_z + (bz * 4) as i32;
                }
            }
            let base_2ds = self.settings.climate.sample_batch_2d_cached_16(
                &xs,
                sea_level + 4,
                &zs,
                &self.noises,
                &mut surface_cache,
                false,
            );
            let mut sampled_columns: [Option<[f32; 6]>; 16] = [None; 16];
            let mut ties = false;
            for bx in 0..4 {
                let wx = base_x + (bx * 4) as i32;
                for bz in 0..4 {
                    let wz = base_z + (bz * 4) as i32;
                    let base_2d = base_2ds[bz * 4 + bx];
                    let col_zero = if self.settings.end_biomes.is_none() {
                        self.settings
                            .biome_source
                            .find_zero_depth_column_biome(base_2d)
                    } else {
                        None
                    };
                    if self.settings.end_biomes.is_none() {
                        sampled_columns[bz * 4 + bx] = Some(base_2d);
                        base_column_store(self.column_cache_id, wx >> 2, wz >> 2, base_2d);
                    }
                    let surf_target = self.settings.climate.sample_depth_with_2d(
                        FunctionContext::new(wx, sea_level + 4, wz),
                        &self.noises,
                        &mut surface_cache,
                        base_2d,
                    );
                    let surf_biome = if let Some((zero_biome, zero_dist_sq)) = col_zero {
                        self.settings
                            .biome_source
                            .find_biome_with_column_zero_depth(
                                surf_target,
                                zero_biome,
                                zero_dist_sq,
                            )
                    } else {
                        self.biome_from_sample(wx, wz, surf_target)
                    };
                    surface_biomes_4x4[bz * 4 + bx] = surf_biome;
                    // The overworld's depth only falls with height, so the surface biome holds from
                    // the first cell without any depth upwards. Under a mountain that is well above
                    // the sea level: cave biomes reach up there too.
                    let mut above_ground = None;
                    ties |=
                        col_zero.is_some() && self.settings.biome_source.on_surface_edge(base_2d);
                    for (sy, sy_biomes) in section_biomes.iter_mut().enumerate() {
                        let wy = min_y + (sy * 16) as i32;
                        for by in 0..4 {
                            if let Some(surface) = above_ground {
                                sy_biomes[(by * 4 + bz) * 4 + bx] = surface;
                                continue;
                            }
                            let target = self.settings.climate.sample_depth_with_2d(
                                FunctionContext::new(wx, wy + (by * 4) as i32, wz),
                                &self.noises,
                                &mut surface_cache,
                                base_2d,
                            );
                            if dim == DimensionKind::Overworld && target[4] <= 0.0 {
                                above_ground = col_zero.map(|(zero_biome, _)| zero_biome);
                            }
                            let biome_id = if let Some((zero_biome, zero_dist_sq)) = col_zero {
                                ties |= self.settings.biome_source.may_tie(
                                    target,
                                    zero_biome,
                                    zero_dist_sq,
                                );
                                self.settings
                                    .biome_source
                                    .find_biome_with_column_zero_depth(
                                        target,
                                        zero_biome,
                                        zero_dist_sq,
                                    )
                            } else {
                                self.biome_from_sample(wx, wz, target)
                            };
                            sy_biomes[(by * 4 + bz) * 4 + bx] = biome_id;
                        }
                    }
                }
            }
            if ties {
                // Two biomes are equally close somewhere: repeat the lookups in the order of
                // `LevelChunkSection.fillBiomesFromNoise`, each starting from the last result.
                self.fill_biomes_in_order(
                    (base_x, base_z),
                    &base_2ds,
                    &mut surface_cache,
                    &mut section_biomes,
                );
            }
            if self.settings.end_biomes.is_none() {
                chunk_columns = Some(sampled_columns);
            }
        } else {
            for bz in 0..4 {
                let wz = base_z + (bz * 4) as i32;
                for bx in 0..4 {
                    let wx = base_x + (bx * 4) as i32;
                    let surf_target = self.settings.climate.sample_cached(
                        FunctionContext::new(wx, sea_level + 4, wz),
                        &self.noises,
                        &mut surface_cache,
                    );
                    surface_biomes_4x4[bz * 4 + bx] = self.biome_from_sample(wx, wz, surf_target);
                    for (sy, sy_biomes) in section_biomes.iter_mut().enumerate() {
                        let wy = min_y + (sy * 16) as i32;
                        for by in 0..4 {
                            let target = self.settings.climate.sample_cached(
                                FunctionContext::new(wx, wy + (by * 4) as i32, wz),
                                &self.noises,
                                &mut surface_cache,
                            );
                            let biome_id = self.biome_from_sample(wx, wz, target);
                            sy_biomes[(by * 4 + bz) * 4 + bx] = biome_id;
                        }
                    }
                }
            }
        }
        for sy in 0..section_biomes.len() {
            if sy > 0 && section_biomes[sy] == section_biomes[sy - 1] {
                let prev = chunk.sections()[sy - 1].biomes().clone();
                chunk.sections_mut()[sy].set_biomes_container(prev);
            } else {
                let _ = chunk.sections_mut()[sy].set_biomes_u32(&section_biomes[sy]);
            }
        }
        drop(biomes_timer);

        // Biome-aware top-down surface pass starting from each column's highest solid block.
        let sb = &self.settings.surface_biomes;
        let has_material = self.settings.material.is_some();
        if has_material {
            // The material rules replace the approximate passes below.
        } else if dim == DimensionKind::Overworld {
            let mut surface_materials_4x4 = [(pal.grass_block, pal.dirt, false); 16];
            for (i, &biome) in surface_biomes_4x4.iter().enumerate() {
                surface_materials_4x4[i] = if sb.badlands.contains(&biome) {
                    (
                        if pal.red_sand != 0 {
                            pal.red_sand
                        } else {
                            pal.sand
                        },
                        if pal.terracotta != 0 {
                            pal.terracotta
                        } else {
                            pal.dirt
                        },
                        true,
                    )
                } else if sb.sandy.contains(&biome) {
                    (pal.sand, pal.sand, false)
                } else if sb.snowy.contains(&biome) && pal.snow_block != 0 {
                    (pal.snow_block, pal.dirt, false)
                } else if sb.podzol.contains(&biome) && pal.podzol != 0 {
                    (pal.podzol, pal.dirt, false)
                } else if sb.mycelium.contains(&biome) && pal.mycelium != 0 {
                    (pal.mycelium, pal.dirt, false)
                } else {
                    (pal.grass_block, pal.dirt, false)
                };
            }
            for lz in 0..16 {
                for lx in 0..16 {
                    let top_y = max_solid_y[lz * 16 + lx];
                    if top_y <= min_y {
                        continue;
                    }
                    let (biome_top, biome_sub, is_badlands) =
                        surface_materials_4x4[(lz >> 2) * 4 + (lx >> 2)];

                    let mut depth_below_air = 0i32;
                    let col_off = lz * 16 + lx;
                    let mut in_air = top_y == min_y + gen_height - 1
                        || blocks[((top_y + 1 - min_y) as usize) * 256 + col_off] == pal.air;
                    for wy in (min_y + 1..=top_y).rev() {
                        let block_idx = ((wy - min_y) as usize) * 256 + col_off;
                        let current = blocks[block_idx];
                        if current == pal.air {
                            in_air = true;
                            depth_below_air = 0;
                        } else if current == pal.stone || current == pal.deepslate {
                            if in_air {
                                let top_block = if wy < sea_level {
                                    if is_badlands && pal.red_sand != 0 {
                                        pal.red_sand
                                    } else if wy <= sea_level - 4 {
                                        biome_sub
                                    } else {
                                        pal.sand
                                    }
                                } else if wy == sea_level && biome_top == pal.sand {
                                    pal.sand
                                } else if wy >= 120 {
                                    if biome_top == pal.snow_block {
                                        pal.snow_block
                                    } else {
                                        pal.stone
                                    }
                                } else {
                                    biome_top
                                };
                                blocks[block_idx] = top_block;
                                in_air = false;
                                depth_below_air = 1;
                            } else if depth_below_air < 4 && wy < 120 {
                                blocks[block_idx] = biome_sub;
                                depth_below_air += 1;
                            }
                        } else if current == pal.water {
                            in_air = false;
                        }
                    }
                }
            }
        } else if dim == DimensionKind::Nether && sb.has_nether() {
            let mut nether_top_4x4 = [0u16; 16];
            for (i, &biome) in surface_biomes_4x4.iter().enumerate() {
                nether_top_4x4[i] = if sb.crimson.contains(&biome) && pal.crimson_nylium != 0 {
                    pal.crimson_nylium
                } else if sb.warped.contains(&biome) && pal.warped_nylium != 0 {
                    pal.warped_nylium
                } else if sb.soul_sand.contains(&biome) && pal.soul_sand != 0 {
                    pal.soul_sand
                } else if sb.basalt.contains(&biome) && pal.basalt != 0 {
                    pal.basalt
                } else {
                    0
                };
            }
            for lz in 0..16 {
                for lx in 0..16 {
                    let top_block = nether_top_4x4[(lz >> 2) * 4 + (lx >> 2)];
                    if top_block == 0 {
                        continue;
                    }
                    let col_off = lz * 16 + lx;
                    for wy in (min_y + 1..top_gen_y - 1).rev() {
                        let block_idx = ((wy - min_y) as usize) * 256 + col_off;
                        let current = blocks[block_idx];
                        if current == pal.netherrack && blocks[block_idx + 256] == pal.air {
                            blocks[block_idx] = top_block;
                        }
                    }
                }
            }
        }

        // `MaterialSystem.buildSurface`: bedrock, surface layers and cave bands; it runs before the
        // carvers, exactly like vanilla's status order.
        let min_quart_y = min_y >> 2;
        let max_quart_y = ((min_y + chunk_height) >> 2) - 1;
        let quart_height = (max_quart_y - min_quart_y + 1).max(0) as usize;
        thread_local! {
            static BIOMES_GRID_POOL: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(Vec::new()) };
        }
        let mut biomes_grid = BIOMES_GRID_POOL.with(|cell| std::mem::take(&mut *cell.borrow_mut()));
        biomes_grid.clear();
        biomes_grid.resize(quart_height * 36, u32::MAX);
        let min_quart_x = (base_x - 2) >> 2;
        let min_quart_z = (base_z - 2) >> 2;
        // The chunk's own cells are the ones just stored.
        for (sy, biomes) in section_biomes.iter().enumerate() {
            for (i, &biome) in biomes.iter().enumerate() {
                let (bx, bz, by) = (i & 3, (i >> 2) & 3, i >> 4);
                biomes_grid[((sy * 4 + by) * 6 + bz + 1) * 6 + bx + 1] = biome;
            }
        }
        let mut columns_grid: [Option<SurfaceColumn>; 36] = [None; 36];
        if let Some(sampled) = chunk_columns {
            for bz in 0..4usize {
                for bx in 0..4usize {
                    if let Some(base_2d) = sampled[bz * 4 + bx] {
                        columns_grid[(bz + 1) * 6 + (bx + 1)] = Some(SurfaceColumn::Base(base_2d));
                    }
                }
            }
            // The chunk's own 4x4 climate columns are reused above. Every other column of the
            // 6x6 surface grid either hits the base-column cache (pure 2D noise values shared
            // by neighbouring chunks) or is pre-warmed in a batched SIMD pass. The biome R-tree
            // lookup stays lazy in `GenSurfaceEnv::noise_biome`, so its search order is the
            // same as the unbatched path.
            let cache_id = self.column_cache_id;
            let mut miss_qx = [0i32; 20];
            let mut miss_qz = [0i32; 20];
            let mut miss_at = [0usize; 20];
            let mut misses = 0usize;
            for dz in 0..6usize {
                for dx in 0..6usize {
                    if (1..=4).contains(&dx) && (1..=4).contains(&dz) {
                        continue;
                    }
                    let idx = dz * 6 + dx;
                    if columns_grid[idx].is_some() {
                        continue;
                    }
                    let qx = min_quart_x + dx as i32;
                    let qz = min_quart_z + dz as i32;
                    if let Some(base_2d) = base_column_lookup(cache_id, qx, qz) {
                        columns_grid[idx] = Some(SurfaceColumn::Base(base_2d));
                    } else {
                        miss_qx[misses] = qx;
                        miss_qz[misses] = qz;
                        miss_at[misses] = idx;
                        misses += 1;
                    }
                }
            }
            let y2d = self.settings.sea_level + 4;
            let mut pos = 0usize;
            while misses - pos >= 8 {
                let take = ((misses - pos).min(16) / 8) * 8;
                let mut xs = [0i32; 16];
                let mut zs = [0i32; 16];
                for j in 0..take {
                    xs[j] = miss_qx[pos + j] << 2;
                    zs[j] = miss_qz[pos + j] << 2;
                }
                let mut bases = [[0.0f32; 6]; 16];
                self.settings.climate.sample_batch_2d_cached_n(
                    &xs[..take],
                    y2d,
                    &zs[..take],
                    &self.noises,
                    &mut surface_cache,
                    false,
                    &mut bases[..take],
                );
                for j in 0..take {
                    let base_2d = bases[j];
                    columns_grid[miss_at[pos + j]] = Some(SurfaceColumn::Base(base_2d));
                    base_column_store(cache_id, miss_qx[pos + j], miss_qz[pos + j], base_2d);
                }
                pos += take;
            }
        }
        let vein_count = self.settings.ore_veins.len();
        let mut surface_env = GenSurfaceEnv {
            generator: self,
            cache: &mut surface_cache,
            biomes_grid,
            columns_grid,
            edges_grid: [None; 36],
            biomes_extra: std::collections::HashMap::new(),
            columns_extra: std::collections::HashMap::new(),
            tied_neighbors: Vec::new(),
            base_x,
            base_z,
            min_quart_x,
            min_quart_z,
            corners: None,
            min_quart_y,
            max_quart_y,
            veins: Default::default(),
            vein_gates: (0..vein_count).map(|_| None).collect(),
            vein_density_tables: vec![None; vein_count],
        };
        let material = self.settings.material.as_deref();
        let surface_timer = crate::stage::enter(crate::stage::Stage::SurfaceRules);
        let surface_heights = material.map(|material| {
            material.build_surface(
                &mut surface_env,
                &mut crate::material::ChunkColumns {
                    blocks: &mut blocks[..],
                    chunk_x,
                    chunk_z,
                    min_y,
                    height: chunk_height,
                    min_gen_y: min_y,
                    gen_depth: gen_height,
                },
            )
        });

        drop(surface_timer);
        let _carver_timer = crate::stage::enter(crate::stage::Stage::Carvers);
        // Carvers cut caves, rooms and ravines into the finished terrain; the aquifer (or the
        // dimension's global fluid) decides what fills each carved block.
        let mut carved_fluids: Vec<([usize; 2], i32, CarvedFluid)> = Vec::new();
        if carve && !self.settings.carvers.is_empty() {
            let mask = crate::carver::carve_chunk(
                &self.carver_cache,
                &self.settings.carvers,
                self.seed,
                chunk_x,
                chunk_z,
                min_y,
                gen_height,
            );
            if !mask.is_empty() {
                for lz in 0..16usize {
                    for lx in 0..16usize {
                        let (wx, wz) = (base_x + lx as i32, base_z + lz as i32);
                        // `NoiseBasedChunkGenerator.applyCarvingMask`: carving through grass
                        // re-grasses the dirt below.
                        let mut has_grass = false;
                        let mut run_top = mask.max_y();
                        let mut below_last = run_top;
                        for wy in mask.carved_down(lx, lz) {
                            if wy != below_last {
                                // `CarvingMask.visit` treats every run of carved blocks alone.
                                has_grass = false;
                                run_top = wy;
                            }
                            below_last = wy - 1;
                            let index = ((wy - min_y) as usize) * 256 + lz * 16 + lx;
                            if blocks[index] == pal.bedrock {
                                continue;
                            }
                            if blocks[index] == pal.grass_block || blocks[index] == pal.mycelium {
                                has_grass = true;
                            }
                            let carved_air = pal.air;
                            let state = match aquifer.as_mut() {
                                Some(aq) => {
                                    let substance = if wy > aquifer_skip_y {
                                        Some(aq.global_fluid_at(wy))
                                    } else {
                                        aq.compute_substance(wx, wy, wz, 0.0)
                                    };
                                    substance.map(|fluid| match fluid {
                                        Fluid::Water => pal.water,
                                        Fluid::Lava => pal.lava,
                                        Fluid::Air => carved_air,
                                    })
                                }
                                None if dim == DimensionKind::Nether && wy < sea_level.min(-54) => {
                                    Some(self.settings.deep_lava)
                                }
                                None if dim == DimensionKind::Nether && wy < sea_level => {
                                    Some(pal.lava)
                                }
                                None => Some(carved_air),
                            };
                            let Some(state) = state else {
                                continue;
                            };
                            let is_fluid = |state| state == pal.water || state == pal.lava;
                            if is_fluid(state) {
                                let carved = CarvedFluid {
                                    index: index as u32,
                                    filled_before: is_fluid(blocks[index]),
                                };
                                carved_fluids.push(([lx, lz], run_top, carved));
                            }
                            blocks[index] = state;
                            if has_grass
                                && wy > min_y
                                && blocks[index - 256] == pal.dirt
                                && let (Some(material), Some(heights)) =
                                    (material, &surface_heights)
                            {
                                let top = material.top_material(
                                    &mut surface_env,
                                    &crate::material::ChunkColumns {
                                        blocks: &mut [],
                                        chunk_x,
                                        chunk_z,
                                        min_y,
                                        height: chunk_height,
                                        min_gen_y: min_y,
                                        gen_depth: gen_height,
                                    },
                                    heights,
                                    lx,
                                    lz,
                                    wy - 1,
                                    state == pal.water || state == pal.lava,
                                );
                                if let Some(top) = top {
                                    blocks[index - 256] = top;
                                }
                            }
                        }
                    }
                }
            }
        }
        let returned_grid = surface_env.biomes_grid;
        BIOMES_GRID_POOL.with(|cell| {
            *cell.borrow_mut() = returned_grid;
        });

        let active_sections = if dim == DimensionKind::Overworld {
            let max_y = max_solid_y
                .iter()
                .copied()
                .max()
                .unwrap_or(min_y)
                .max(sea_level);
            let terrain = (((max_y - min_y) as usize) / 16 + 1).min(sections);
            // Badlands pillars and icebergs grow out of the terrain in the surface pass.
            blocks[terrain * 4096..]
                .as_chunks::<4096>()
                .0
                .iter()
                .rposition(|section| section.iter().any(|&state| state != pal.air))
                .map_or(terrain, |above| terrain + above + 1)
        } else {
            ((gen_height as usize).div_ceil(16)).min(sections)
        };

        // `CarvingMask.visit`: one column of a row of `x` after another, the runs from the lowest,
        // each from its top.
        carved_fluids.sort_by_key(|&(column, run_top, _)| (column, run_top));
        let carved_fluids = carved_fluids.into_iter().map(|(.., carved)| carved);
        (chunk, active_sections, carved_fluids.collect())
    }
}

/// [PATCH NOTE: AVX2-TRILINEAR-4LANE] Evaluates `[z0, z0+d_x, z0+2*d_x, z0+3*d_x] > 0.0` in
/// one runtime-dispatched AVX2 `__m256d` compare, returning a 4-bit solid mask for `cell_w == 4`.
#[inline]
pub fn density_pos_mask_4x(z0: f64, d_x: f64) -> u8 {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        if std::arch::is_x86_feature_detected!("avx2") {
            return unsafe { density_pos_mask_4x_avx2(z0, d_x) };
        }
    }
    let mut mask = 0u8;
    let mut d = z0;
    for lane in 0..4 {
        if d > 0.0 {
            mask |= 1u8 << lane;
        }
        d += d_x;
    }
    mask
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "avx2")]
unsafe fn density_pos_mask_4x_avx2(z0: f64, d_x: f64) -> u8 {
    #[cfg(target_arch = "x86")]
    use std::arch::x86::*;
    #[cfg(target_arch = "x86_64")]
    use std::arch::x86_64::*;

    let base = _mm256_set1_pd(z0);
    let step = _mm256_mul_pd(_mm256_set1_pd(d_x), _mm256_set_pd(3.0, 2.0, 1.0, 0.0));
    let vals = _mm256_add_pd(base, step);
    let zero = _mm256_setzero_pd();
    _mm256_movemask_pd(_mm256_cmp_pd::<_CMP_GT_OQ>(vals, zero)) as u8
}

/// `Mth.outFromOrigin`: `origin` and the numbers `step` apart from it within the bounds, the
/// nearest first and the higher of two before the lower.
fn out_from(origin: i32, low: i32, high: i32, step: i32) -> Vec<i32> {
    let origin = origin.clamp(low, high);
    let mut found = vec![origin];
    for distance in (1..).map(|n| n * step) {
        let (up, down) = (origin + distance, origin - distance);
        if up > high && down < low {
            break;
        }
        found.extend(
            [up, down]
                .into_iter()
                .filter(|at| (low..=high).contains(at)),
        );
    }
    found
}

/// `BlockPos.spiralAround` from the origin, first east and then south: every column within
/// `radius`, ring after ring.
fn spiral(radius: i32) -> impl Iterator<Item = (i32, i32)> {
    let legs = 4 * radius;
    let (mut x, mut z) = (0, 0);
    let walk = (0..=legs).flat_map(move |leg| {
        let steps = leg / 2 + 1;
        // The last leg only closes the ring.
        let steps = if leg == legs { steps - 1 } else { steps };
        std::iter::repeat_n(leg % 4, usize::try_from(steps).unwrap_or(0))
    });
    std::iter::once((0, 0)).chain(walk.map(move |direction| {
        match direction {
            0 => x += 1,
            1 => z += 1,
            2 => x -= 1,
            _ => z -= 1,
        }
        (x, z)
    }))
}

#[cfg(test)]
mod tests {
    #[cfg(target_arch = "x86_64")]
    #[test]
    fn two_row_interpolation_matches_general_cells() {
        if !std::arch::is_x86_feature_detected!("avx2") {
            return;
        }
        let mut seed = 12345u32;
        for _ in 0..100 {
            let inputs: [[f32; 8]; 5] = std::array::from_fn(|_| {
                std::array::from_fn(|_| {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    (seed as i32) as f32 / 1234567.0
                })
            });
            let mut expected = [[0.0; 512]; 5];
            // SAFETY: five distinct 512-float buffers, cell volume 128.
            unsafe {
                super::fill_many_5(expected.each_mut().map(|a| a.as_mut_ptr()), inputs, 4, 8);
            }
            for (c, reference) in inputs.into_iter().zip(expected) {
                let mut actual = [0.0; 512];
                // SAFETY: AVX2 detected above.
                unsafe {
                    super::fill_4x4x8(&mut actual, c);
                }
                assert_eq!(reference.map(f32::to_bits), actual.map(f32::to_bits));
            }
        }
    }

    #[test]
    fn biomes_are_searched_in_the_order_vanilla_searches() {
        assert_eq!(
            super::out_from(100, -63, 320, 64),
            [100, 164, 36, 228, -28, 292]
        );
        assert_eq!(super::out_from(500, 0, 100, 64), [100, 36]);
        let ring: Vec<_> = super::spiral(1).collect();
        assert_eq!(
            ring,
            [
                (0, 0),
                (1, 0),
                (1, 1),
                (0, 1),
                (-1, 1),
                (-1, 0),
                (-1, -1),
                (0, -1),
                (1, -1)
            ]
        );
        assert_eq!(super::spiral(2).count(), 25);
        assert_eq!(super::spiral(0).count(), 1);
    }

    use super::*;

    /// Regression: a cell with eight solid corners was filled with stone even when a noodle cave
    /// ran between the corners, which cut the tunnels into pieces.
    #[test]
    fn a_noodle_between_solid_corners_keeps_its_cell_open() {
        let solid = [[0.5; 8], [-0.07; 8], [0.1; 8], [0.1; 8]];
        assert!(!noodle_may_open_cell(solid));
        let mut crossing = solid;
        for i in 0..4 {
            crossing[2][i * 2] = -0.1;
            crossing[3][i * 2 + 1] = -0.1;
        }
        assert!(noodle_may_open_cell(crossing));
        crossing[0] = [-0.5; 8];
        assert!(!noodle_may_open_cell(crossing), "the gate is closed");

        // Whenever the shortcut is taken, no point of the cell is open.
        let mut state = 7u64;
        let mut next = || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 40) as f32 / (1u64 << 24) as f32
        };
        let mut closed = 0;
        for _ in 0..4000 {
            let shift = [
                next() - 0.5,
                -0.1,
                (next() - 0.5) * 0.6,
                (next() - 0.5) * 0.6,
            ];
            let nodes: [[f32; 8]; 4] =
                shift.map(|shift| std::array::from_fn(|_| shift + (next() - 0.5) * 0.1));
            if noodle_may_open_cell(nodes) {
                continue;
            }
            closed += 1;
            for _ in 0..40 {
                let (x, y, z) = (next(), next(), next());
                let at = nodes.map(|v| {
                    let mix = |t: f32, a: f32, b: f32| a + t * (b - a);
                    let edge = |i: usize| mix(x, v[i], v[i + 1]);
                    mix(z, mix(y, edge(0), edge(2)), mix(y, edge(4), edge(6)))
                });
                let open = at[0] >= 0.0 && at[1] + at[2].abs().max(at[3].abs()) * 1.5 <= 0.0;
                assert!(!open, "{nodes:?} is open at {x} {y} {z}");
            }
        }
        assert!(closed > 1000, "the shortcut still applies: {closed}");
    }
    use crate::biome::{Parameter, ParameterPoint};

    use ferrite_world::BlockFlags;

    struct TestBlockInfo;
    impl BlockInfo for TestBlockInfo {
        fn flags(&self, state: u32) -> BlockFlags {
            BlockFlags {
                air: state == 0,
                fluid: state == 4,
                motion_blocking: state != 0 && state != 4,
                leaves: false,
            }
        }
    }

    fn test_palette() -> TerrainPalette {
        TerrainPalette {
            air: 0,
            stone: 1,
            deepslate: 2,
            bedrock: 3,
            water: 4,
            grass_block: 5,
            dirt: 6,
            sand: 7,
            netherrack: 8,
            lava: 9,
            end_stone: 10,
            ..TerrainPalette::default()
        }
    }

    #[test]
    fn biome_ids_above_63_survive_in_generated_chunks() {
        // Regression: the chunk was built with 6 biome bits, so ids >= 64 failed to store and
        // every cell fell back to biome 0.
        let biomes = MultiNoiseBiomeSource::new(vec![(
            ParameterPoint {
                temperature: Parameter::span(-1.0, 1.0),
                humidity: Parameter::span(-1.0, 1.0),
                continentalness: Parameter::span(-1.0, 1.0),
                erosion: Parameter::span(-1.0, 1.0),
                depth: Parameter::span(-1.0, 1.0),
                weirdness: Parameter::span(-1.0, 1.0),
                offset: 0.0,
            },
            66,
        )]);
        let generator = NoiseChunkGenerator::overworld(12345, test_palette(), biomes);
        let chunk = generator.generate_chunk(0, 0, &TestBlockInfo);
        assert_eq!(chunk.sections()[9].biomes().get(10), Some(66));
    }

    #[test]
    fn generates_non_empty_overworld_chunk() {
        let palette = test_palette();
        let biomes = MultiNoiseBiomeSource::new(vec![(
            ParameterPoint {
                temperature: Parameter::span(-1.0, 1.0),
                humidity: Parameter::span(-1.0, 1.0),
                continentalness: Parameter::span(-1.0, 1.0),
                erosion: Parameter::span(-1.0, 1.0),
                depth: Parameter::span(-1.0, 1.0),
                weirdness: Parameter::span(-1.0, 1.0),
                offset: 0.0,
            },
            1,
        )]);
        let generator = NoiseChunkGenerator::overworld(12345, palette, biomes);
        let chunk = generator.generate_chunk(0, 0, &TestBlockInfo);
        assert_eq!(chunk.block(0, -64, 0), Some(palette.bedrock as u32));
    }

    #[test]
    fn generates_nether_and_end_dimensions() {
        let palette = test_palette();
        let biomes = MultiNoiseBiomeSource::new(vec![(
            ParameterPoint {
                temperature: Parameter::span(-1.0, 1.0),
                humidity: Parameter::span(-1.0, 1.0),
                continentalness: Parameter::span(-1.0, 1.0),
                erosion: Parameter::span(-1.0, 1.0),
                depth: Parameter::span(-1.0, 1.0),
                weirdness: Parameter::span(-1.0, 1.0),
                offset: 0.0,
            },
            1,
        )]);
        let nether = NoiseChunkGenerator::nether(42, palette, biomes);
        let n_chunk = nether.generate_chunk(0, 0, &TestBlockInfo);
        assert_eq!(n_chunk.sections().len(), 16);
        assert_eq!(n_chunk.block(0, 0, 0), Some(palette.bedrock as u32));
        assert_eq!(n_chunk.block(0, 127, 0), Some(palette.bedrock as u32));

        let end = NoiseChunkGenerator::end(
            42,
            palette,
            EndBiomeSource {
                the_end: 10,
                highlands: 11,
                midlands: 12,
                islands: 13,
                barrens: 14,
            },
        );
        let e_chunk = end.generate_chunk(0, 0, &TestBlockInfo);
        assert_eq!(e_chunk.sections().len(), 16);
        assert_eq!(end.biome_id_at(0, 64, 0), 10);
    }

    #[test]
    fn generates_chunks_in_parallel_deterministically() {
        let palette = test_palette();
        let biomes = MultiNoiseBiomeSource::new(vec![(
            ParameterPoint {
                temperature: Parameter::span(-1.0, 1.0),
                humidity: Parameter::span(-1.0, 1.0),
                continentalness: Parameter::span(-1.0, 1.0),
                erosion: Parameter::span(-1.0, 1.0),
                depth: Parameter::span(-1.0, 1.0),
                weirdness: Parameter::span(-1.0, 1.0),
                offset: 0.0,
            },
            1,
        )]);
        let generator = Arc::new(NoiseChunkGenerator::overworld(777, palette, biomes));
        let mut handles = Vec::new();
        for tid in 0..4 {
            let g = Arc::clone(&generator);
            handles.push(std::thread::spawn(move || {
                let c1 = g.generate_chunk(tid, -tid, &TestBlockInfo);
                let c2 = g.generate_chunk(tid, -tid, &TestBlockInfo);
                assert_eq!(c1.block(3, 64, 3), c2.block(3, 64, 3));
                assert_eq!(c1.block(0, -64, 0), Some(palette.bedrock as u32));
            }));
        }
        for h in handles {
            h.join().expect("worker thread panicked");
        }
    }
}
