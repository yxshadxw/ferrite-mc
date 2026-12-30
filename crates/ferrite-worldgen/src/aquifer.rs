//! Port of vanilla 26.3 `Aquifer.NoiseBasedAquifer`: decides which non-solid blocks of the
//! terrain are water, lava or air, and where the barrier noise keeps rock between fluids.

use std::collections::HashMap;

use crate::density::{DensityFunction, EvalCache, FunctionContext, NoiseMap};
use crate::random::PositionalRandomFactory;

/// `DimensionType.WAY_BELOW_MIN_Y`.
pub const WAY_BELOW_MIN_Y: i32 = -32512;

const SURFACE_SAMPLING_OFFSETS_IN_CHUNKS: [[i32; 2]; 13] = [
    [0, 0],
    [-2, -1],
    [-1, -1],
    [0, -1],
    [1, -1],
    [-3, 0],
    [-2, 0],
    [-1, 0],
    [1, 0],
    [-2, 1],
    [-1, 1],
    [0, 1],
    [1, 1],
];

/// The `aquifers` block of a noise settings file plus the aquifer's positional random.
#[derive(Debug, Clone)]
pub struct AquiferConfig {
    pub barrier: DensityFunction,
    pub fluid_level_floodedness: DensityFunction,
    pub fluid_level_spread: DensityFunction,
    pub lava: DensityFunction,
    pub exclusion: DensityFunction,
    pub surface_level: DensityFunction,
    pub random: PositionalRandomFactory,
    pub sea_level: i32,
    /// Distinguishes configs (worlds) in the shared surface-level cache.
    pub id: u64,
}

/// How many surface levels a thread keeps, enough for the chunks around the ones it works on.
const SURFACE_LEVELS_LEN: usize = 1 << 15;

static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

thread_local! {
    /// Preliminary surface levels by `(config id, quantized x, quantized z)`; they only depend on
    /// the world, so neighbouring chunks generated on the same thread share them.
    static SURFACE_LEVELS: std::cell::RefCell<HashMap<(u64, i32, i32), i32>> =
        std::cell::RefCell::new(HashMap::new());
}

impl AquiferConfig {
    /// A fresh cache id for a new config.
    pub fn next_id() -> u64 {
        NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    }
}

impl AquiferConfig {
    /// Binds the noise instances of every density function.
    pub fn bind_noises(&mut self, noises: &NoiseMap) {
        for function in [
            &mut self.barrier,
            &mut self.fluid_level_floodedness,
            &mut self.fluid_level_spread,
            &mut self.lava,
            &mut self.exclusion,
            &mut self.surface_level,
        ] {
            function.bind_noises(noises);
        }
    }
}

/// What a non-solid block turns into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fluid {
    Air,
    Water,
    Lava,
}

/// `computeSubstance`'s result: `None` means solid rock (the default block).
pub type Substance = Option<Fluid>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Status {
    level: i32,
    fluid: Fluid,
}

impl Status {
    fn at(self, y: i32) -> Fluid {
        if y < self.level {
            self.fluid
        } else {
            Fluid::Air
        }
    }
}

#[inline]
fn similarity(distance_sqr1: i32, distance_sqr2: i32) -> f64 {
    1.0 - f64::from(distance_sqr2 - distance_sqr1) / 25.0
}

#[inline]
fn grid_x(block: i32) -> i32 {
    block >> 4
}
#[inline]
fn from_grid_x(grid: i32, offset: i32) -> i32 {
    (grid << 4) + offset
}
#[inline]
fn grid_y(block: i32) -> i32 {
    block.div_euclid(12)
}
#[inline]
fn from_grid_y(grid: i32, offset: i32) -> i32 {
    grid * 12 + offset
}

#[inline]
fn lerp(alpha: f64, p0: f64, p1: f64) -> f64 {
    p0 + alpha * (p1 - p0)
}

#[inline]
fn inverse_lerp(value: f64, min: f64, max: f64) -> f64 {
    (value - min) / (max - min)
}

#[derive(Clone, Copy)]
enum Which {
    Barrier,
    Floodedness,
    Spread,
    Lava,
    Exclusion,
    Surface,
}

/// Cached candidate set of one anchor (see [`Aquifer::ensure_candidates`]).
#[derive(Clone, Copy)]
struct AnchorCache {
    valid: bool,
    anchor: [i32; 3],
    idx: [usize; 12],
    x: [i32; 12],
    y: [i32; 12],
    z: [i32; 12],
}

impl AnchorCache {
    const EMPTY: Self = Self {
        valid: false,
        anchor: [0; 3],
        idx: [0; 12],
        x: [0; 12],
        y: [0; 12],
        z: [0; 12],
    };
}

/// A per-chunk aquifer instance (vanilla builds one `NoiseChunk` aquifer per chunk volume).
pub struct Aquifer<'a> {
    config: &'a AquiferConfig,
    noises: &'a NoiseMap,
    cache: &'a mut EvalCache,
    sea: Status,
    deep_lava: Status,
    /// Above this y every non-solid block takes the global fluid.
    pub skip_sampling_above_y: i32,
    min_grid_x: i32,
    min_grid_y: i32,
    min_grid_z: i32,
    grid_size_x: i32,
    grid_size_z: i32,
    status_cache: Vec<Option<Status>>,
    location_cache: Vec<Option<[i32; 3]>>,
    /// The anchor triple whose 12 candidate cells were last resolved, and the (cell cache slot,
    /// location) of each. Adjacent blocks share an anchor, so this turns the 12-slot location
    /// scan of `computeSubstance` into a single array compare for most blocks.
    last_valid: bool,
    last_anchor: [i32; 3],
    last_cand_idx: [usize; 12],
    last_cand_x: [i32; 12],
    last_cand_y: [i32; 12],
    last_cand_z: [i32; 12],
    /// Small fully-associative cache of recent anchors: the block loop revisits the same anchors
    /// in and around cell boundaries, so a hit avoids the 12-slot location scan.
    anchor_cache: [AnchorCache; 4],
    anchor_next: usize,
    use_avx2: bool,
}

#[derive(Default)]
struct AquiferPool {
    status: Vec<Vec<Option<Status>>>,
    location: Vec<Vec<Option<[i32; 3]>>>,
}

thread_local! {
    static AQUIFER_SCRATCH: std::cell::RefCell<AquiferPool> =
        const { std::cell::RefCell::new(AquiferPool { status: Vec::new(), location: Vec::new() }) };
}

impl Drop for Aquifer<'_> {
    fn drop(&mut self) {
        let s = std::mem::take(&mut self.status_cache);
        let l = std::mem::take(&mut self.location_cache);
        AQUIFER_SCRATCH.with(|cell| {
            let mut pool = cell.borrow_mut();
            if pool.status.len() < 4 {
                pool.status.push(s);
            }
            if pool.location.len() < 4 {
                pool.location.push(l);
            }
        });
    }
}

impl<'a> Aquifer<'a> {
    /// Pass the terrain's populated climate slots on to the surface phase.
    /// Carving can still evaluate the aquifer using the fresh cache.
    pub(crate) fn swap_cache(&mut self, fresh: &mut EvalCache) {
        std::mem::swap(self.cache, fresh);
    }

    /// Creates the aquifer for the block volume `min..=max` (all inclusive).
    pub fn new(
        config: &'a AquiferConfig,
        noises: &'a NoiseMap,
        cache: &'a mut EvalCache,
        min: [i32; 3],
        max: [i32; 3],
    ) -> Self {
        let min_grid_x = grid_x(min[0] - 5);
        let max_grid_x = grid_x(max[0] - 5) + 1;
        let grid_size_x = max_grid_x - min_grid_x + 1;
        let min_grid_y = grid_y(min[1] + 1) - 1;
        let max_grid_y = grid_y(max[1] + 1) + 1;
        let grid_size_y = max_grid_y - min_grid_y + 1;
        let min_grid_z = grid_x(min[2] - 5);
        let max_grid_z = grid_x(max[2] - 5) + 1;
        let grid_size_z = max_grid_z - min_grid_z + 1;
        let total = (grid_size_x * grid_size_y * grid_size_z) as usize;
        let mut aquifer = Self {
            config,
            noises,
            cache,
            sea: Status {
                level: config.sea_level,
                fluid: Fluid::Water,
            },
            deep_lava: Status {
                level: -54,
                fluid: Fluid::Lava,
            },
            skip_sampling_above_y: 0,
            min_grid_x,
            min_grid_y,
            min_grid_z,
            grid_size_x,
            grid_size_z,
            status_cache: AQUIFER_SCRATCH.with(|cell| {
                let mut pool = cell.borrow_mut();
                let mut v = pool.status.pop().unwrap_or_default();
                v.clear();
                v.resize(total, None);
                v
            }),
            location_cache: AQUIFER_SCRATCH.with(|cell| {
                let mut pool = cell.borrow_mut();
                let mut v = pool.location.pop().unwrap_or_default();
                v.clear();
                v.resize(total, None);
                v
            }),
            last_valid: false,
            last_anchor: [i32::MIN; 3],
            last_cand_idx: [0; 12],
            last_cand_x: [0; 12],
            last_cand_y: [0; 12],
            last_cand_z: [0; 12],
            anchor_cache: [AnchorCache::EMPTY; 4],
            anchor_next: 0,
            #[cfg(target_arch = "x86_64")]
            use_avx2: std::arch::is_x86_feature_detected!("avx2"),
            #[cfg(not(target_arch = "x86_64"))]
            use_avx2: false,
        };
        let max_surface = aquifer.max_surface_level(
            from_grid_x(min_grid_x, 0),
            from_grid_x(min_grid_z, 0),
            from_grid_x(max_grid_x, 9),
            from_grid_x(max_grid_z, 9),
        );
        let skip_grid_y = grid_y(max_surface + 8 + 12) + 1;
        aquifer.skip_sampling_above_y = from_grid_y(skip_grid_y, 11) - 1;
        aquifer
    }

    /// The global fluid at a height (`NoiseBasedChunkGenerator.createFluidPicker`).
    fn global_fluid(&self, y: i32) -> Status {
        if y < (-54).min(self.config.sea_level) {
            self.deep_lava
        } else {
            self.sea
        }
    }

    /// The global fluid block at `y`, for blocks above [`Self::skip_sampling_above_y`].
    pub fn global_fluid_at(&self, y: i32) -> Fluid {
        self.global_fluid(y).at(y)
    }

    fn sample(&mut self, which: Which, x: i32, y: i32, z: i32) -> f64 {
        let function = match which {
            Which::Barrier => &self.config.barrier,
            Which::Floodedness => &self.config.fluid_level_floodedness,
            Which::Spread => &self.config.fluid_level_spread,
            Which::Lava => &self.config.lava,
            Which::Exclusion => &self.config.exclusion,
            Which::Surface => &self.config.surface_level,
        };
        function.compute_cached_clamped(
            FunctionContext::new(x, y, z),
            self.noises,
            self.cache,
            f64::NEG_INFINITY,
            f64::INFINITY,
        )
    }

    fn surface_level(&mut self, block_x: i32, block_z: i32) -> i32 {
        let qx = (block_x >> 2) << 2;
        let qz = (block_z >> 2) << 2;
        let key = (self.config.id, qx, qz);
        if let Some(level) = SURFACE_LEVELS.with(|c| c.borrow().get(&key).copied()) {
            return level;
        }
        let level = self.sample(Which::Surface, qx, 0, qz).floor() as i32;
        SURFACE_LEVELS.with(|c| {
            let mut map = c.borrow_mut();
            if map.len() >= SURFACE_LEVELS_LEN {
                map.clear();
            }
            map.insert(key, level);
        });
        level
    }

    fn max_surface_level(&mut self, min_x: i32, min_z: i32, max_x: i32, max_z: i32) -> i32 {
        let mut max_y = i32::MIN;
        for qz in (min_z >> 2)..=(max_z >> 2) {
            for qx in (min_x >> 2)..=(max_x >> 2) {
                let level = self.surface_level(qx << 2, qz << 2);
                max_y = max_y.max(level);
            }
        }
        max_y
    }

    fn index(&self, gx: i32, gy: i32, gz: i32) -> usize {
        let x = gx - self.min_grid_x;
        let y = gy - self.min_grid_y;
        let z = gz - self.min_grid_z;
        ((y * self.grid_size_z + z) * self.grid_size_x + x) as usize
    }

    fn remember_last_anchor(&mut self) {
        if !self.last_valid
            || self
                .anchor_cache
                .iter()
                .any(|e| e.valid && e.anchor == self.last_anchor)
        {
            return;
        }
        let slot = self.anchor_next & 3;
        self.anchor_cache[slot] = AnchorCache {
            valid: true,
            anchor: self.last_anchor,
            idx: self.last_cand_idx,
            x: self.last_cand_x,
            y: self.last_cand_y,
            z: self.last_cand_z,
        };
        self.anchor_next = self.anchor_next.wrapping_add(1);
    }

    /// Populates `last_cand_*` for `anchor` if it differs from `last_anchor`.
    #[inline]
    fn ensure_candidates(&mut self, anchor: [i32; 3]) {
        if anchor == self.last_anchor && self.last_valid {
            return;
        }
        let hit = self
            .anchor_cache
            .iter()
            .position(|e| e.valid && e.anchor == anchor);
        if let Some(slot) = hit {
            let entry = self.anchor_cache[slot];
            self.remember_last_anchor();
            self.last_valid = true;
            self.last_anchor = anchor;
            self.last_cand_idx = entry.idx;
            self.last_cand_x = entry.x;
            self.last_cand_y = entry.y;
            self.last_cand_z = entry.z;
            return;
        }
        self.remember_last_anchor();
        let mut slot = 0usize;
        for x1 in 0..=1 {
            for y1 in -1..=1 {
                for z1 in 0..=1 {
                    let (gx, gy, gz) = (anchor[0] + x1, anchor[1] + y1, anchor[2] + z1);
                    let index = self.index(gx, gy, gz);
                    let location = match self.location_cache[index] {
                        Some(location) => location,
                        None => {
                            let mut random = self.config.random.at(gx, gy, gz);
                            let location = [
                                from_grid_x(gx, random.next_i32_bound(10)),
                                from_grid_y(gy, random.next_i32_bound(9)),
                                from_grid_x(gz, random.next_i32_bound(10)),
                            ];
                            self.location_cache[index] = Some(location);
                            location
                        }
                    };
                    self.last_cand_idx[slot] = index;
                    self.last_cand_x[slot] = location[0];
                    self.last_cand_y[slot] = location[1];
                    self.last_cand_z[slot] = location[2];
                    slot += 1;
                }
            }
        }
        self.last_valid = true;
        self.last_anchor = anchor;
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    #[inline]
    unsafe fn dists_12_avx2(
        cx: &[i32; 12],
        cy: &[i32; 12],
        cz: &[i32; 12],
        x: i32,
        y: i32,
        z: i32,
    ) -> [i32; 12] {
        use core::arch::x86_64::*;
        let mut out = [0i32; 12];
        let vx = _mm256_set1_epi32(x);
        let vy = _mm256_set1_epi32(y);
        let vz = _mm256_set1_epi32(z);
        let dx0 = _mm256_sub_epi32(unsafe { _mm256_loadu_si256(cx.as_ptr().cast()) }, vx);
        let dy0 = _mm256_sub_epi32(unsafe { _mm256_loadu_si256(cy.as_ptr().cast()) }, vy);
        let dz0 = _mm256_sub_epi32(unsafe { _mm256_loadu_si256(cz.as_ptr().cast()) }, vz);
        let d0 = _mm256_add_epi32(
            _mm256_add_epi32(_mm256_mullo_epi32(dx0, dx0), _mm256_mullo_epi32(dy0, dy0)),
            _mm256_mullo_epi32(dz0, dz0),
        );
        unsafe { _mm256_storeu_si256(out.as_mut_ptr().cast(), d0) };

        let vx4 = _mm_set1_epi32(x);
        let vy4 = _mm_set1_epi32(y);
        let vz4 = _mm_set1_epi32(z);
        let dx1 = _mm_sub_epi32(unsafe { _mm_loadu_si128(cx.as_ptr().add(8).cast()) }, vx4);
        let dy1 = _mm_sub_epi32(unsafe { _mm_loadu_si128(cy.as_ptr().add(8).cast()) }, vy4);
        let dz1 = _mm_sub_epi32(unsafe { _mm_loadu_si128(cz.as_ptr().add(8).cast()) }, vz4);
        let d1 = _mm_add_epi32(
            _mm_add_epi32(_mm_mullo_epi32(dx1, dx1), _mm_mullo_epi32(dy1, dy1)),
            _mm_mullo_epi32(dz1, dz1),
        );
        unsafe { _mm_storeu_si128(out.as_mut_ptr().add(8).cast(), d1) };
        out
    }

    fn top3_scalar(dists: &[i32; 12], cand_idx: &[usize; 12]) -> ([i32; 3], [usize; 3]) {
        let mut distance = [i32::MAX; 3];
        let mut closest = [0usize; 3];
        for i in 0..12 {
            let d = dists[i];
            if d > distance[2] {
                continue;
            }
            let idx = cand_idx[i];
            if d <= distance[0] {
                distance[2] = distance[1];
                closest[2] = closest[1];
                distance[1] = distance[0];
                closest[1] = closest[0];
                distance[0] = d;
                closest[0] = idx;
            } else if d <= distance[1] {
                distance[2] = distance[1];
                closest[2] = closest[1];
                distance[1] = d;
                closest[1] = idx;
            } else {
                distance[2] = d;
                closest[2] = idx;
            }
        }
        (distance, closest)
    }

    /// `K` smallest `(distance, late-first)` keys of the 12 candidates, AVX2.
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    unsafe fn top_k_avx2<const K: usize>(
        dists: &[i32; 12],
        cand_idx: &[usize; 12],
    ) -> ([i32; K], [usize; K]) {
        use core::arch::x86_64::*;
        unsafe {
            let tie0 = _mm256_setr_epi32(11, 10, 9, 8, 7, 6, 5, 4);
            let tie1 = _mm256_setr_epi32(3, 2, 1, 0, 0, 0, 0, 0);
            let maxv = _mm256_set1_epi32(i32::MAX);
            let d0 = _mm256_slli_epi32(_mm256_loadu_si256(dists.as_ptr().cast()), 4);
            let mut k0 = _mm256_or_si256(d0, tie0);
            let low4 = _mm_loadu_si128(dists.as_ptr().add(8).cast());
            let d1 = _mm256_slli_epi32(_mm256_castsi128_si256(low4), 4);
            let mut k1 = _mm256_or_si256(d1, tie1);
            k1 = _mm256_blend_epi32::<0xF0>(k1, maxv);
            let mut distance = [0i32; K];
            let mut closest = [0usize; K];
            for slot in 0..K {
                let m01 = _mm256_min_epi32(k0, k1);
                let m01 = _mm256_min_epi32(m01, _mm256_permute2x128_si256::<0x01>(m01, m01));
                let m01 = _mm256_min_epi32(m01, _mm256_shuffle_epi32::<0x4E>(m01));
                let m01 = _mm256_min_epi32(m01, _mm256_shuffle_epi32::<0xB1>(m01));
                let m = _mm_cvtsi128_si32(_mm256_castsi256_si128(m01));
                distance[slot] = m >> 4;
                closest[slot] = *cand_idx.get_unchecked(11 - (m & 15) as usize);
                let vm = _mm256_set1_epi32(m);
                let eq0 = _mm256_cmpeq_epi32(k0, vm);
                let eq1 = _mm256_cmpeq_epi32(k1, vm);
                k0 = _mm256_blendv_epi8(k0, maxv, eq0);
                k1 = _mm256_blendv_epi8(k1, maxv, eq1);
            }
            (distance, closest)
        }
    }

    /// `computeSubstance` for a block with the (float) final density `density`.
    pub fn compute_substance(&mut self, x: i32, y: i32, z: i32, density: f64) -> Substance {
        if density > 0.0 {
            return None;
        }
        let global = self.global_fluid(y);
        if y > self.skip_sampling_above_y {
            return Some(global.at(y));
        }
        if global.at(y) == Fluid::Lava {
            return Some(Fluid::Lava);
        }
        let x_anchor = grid_x(x - 5);
        let y_anchor = grid_y(y + 1);
        let z_anchor = grid_x(z - 5);
        self.ensure_candidates([x_anchor, y_anchor, z_anchor]);
        let dists: [i32; 12] = {
            #[cfg(target_arch = "x86_64")]
            if self.use_avx2 {
                // SAFETY: AVX2 support verified in `Aquifer::new`.
                unsafe {
                    Self::dists_12_avx2(
                        &self.last_cand_x,
                        &self.last_cand_y,
                        &self.last_cand_z,
                        x,
                        y,
                        z,
                    )
                }
            } else {
                let mut d = [0i32; 12];
                for i in 0..12 {
                    let dx = self.last_cand_x[i] - x;
                    let dy = self.last_cand_y[i] - y;
                    let dz = self.last_cand_z[i] - z;
                    d[i] = dx * dx + dy * dy + dz * dz;
                }
                d
            }
            #[cfg(not(target_arch = "x86_64"))]
            {
                let mut d = [0i32; 12];
                for i in 0..12 {
                    let dx = self.last_cand_x[i] - x;
                    let dy = self.last_cand_y[i] - y;
                    let dz = self.last_cand_z[i] - z;
                    d[i] = dx * dx + dy * dy + dz * dz;
                }
                d
            }
        };
        let (d2, c2) = {
            #[cfg(target_arch = "x86_64")]
            if self.use_avx2 {
                // SAFETY: AVX2 support was verified in `Aquifer::new`.
                let (d, c) = unsafe { Self::top_k_avx2::<2>(&dists, &self.last_cand_idx) };
                (d, c)
            } else {
                let (d, c) = Self::top3_scalar(&dists, &self.last_cand_idx);
                ([d[0], d[1]], [c[0], c[1]])
            }
            #[cfg(not(target_arch = "x86_64"))]
            {
                let (d, c) = Self::top3_scalar(&dists, &self.last_cand_idx);
                ([d[0], d[1]], [c[0], c[1]])
            }
        };

        let status1 = self.status(c2[0]);
        let fluid = status1.at(y);
        // `similarity(d1, d2) <= 0.0` is exactly `d2 - d1 >= 25` for sorted integer distances.
        if d2[1] - d2[0] >= 25 {
            return Some(fluid);
        }
        if fluid == Fluid::Water && self.global_fluid(y - 1).at(y - 1) == Fluid::Lava {
            return Some(fluid);
        }
        let similarity12 = similarity(d2[0], d2[1]);
        let mut barrier_noise = f64::NAN;
        let status2 = self.status(c2[1]);
        let barrier12 = similarity12 * self.pressure(x, y, z, &mut barrier_noise, status1, status2);
        if density + barrier12 > 0.0 {
            return None;
        }
        let (distance, closest) = {
            #[cfg(target_arch = "x86_64")]
            if self.use_avx2 {
                // SAFETY: AVX2 support was verified in `Aquifer::new`.
                unsafe { Self::top_k_avx2::<3>(&dists, &self.last_cand_idx) }
            } else {
                Self::top3_scalar(&dists, &self.last_cand_idx)
            }
            #[cfg(not(target_arch = "x86_64"))]
            {
                Self::top3_scalar(&dists, &self.last_cand_idx)
            }
        };
        if distance[2] - distance[0] < 25 {
            let similarity13 = similarity(distance[0], distance[2]);
            let status3 = self.status(closest[2]);
            let barrier13 = similarity12
                * similarity13
                * self.pressure(x, y, z, &mut barrier_noise, status1, status3);
            if density + barrier13 > 0.0 {
                return None;
            }
        }
        if distance[2] - distance[1] < 25 {
            let similarity23 = similarity(distance[1], distance[2]);
            let status3 = self.status(closest[2]);
            let barrier23 = similarity12
                * similarity23
                * self.pressure(x, y, z, &mut barrier_noise, status2, status3);
            if density + barrier23 > 0.0 {
                return None;
            }
        }
        Some(fluid)
    }

    /// `shouldScheduleFluidUpdate` after `computeSubstance` put a fluid at a position: whether that
    /// fluid is near the border to another fluid level, and has to flow once its chunk is complete.
    pub fn schedules_fluid(&mut self, x: i32, y: i32, z: i32) -> bool {
        /// `FLOWING_UPDATE_SIMULARITY`, as the difference of two squared distances.
        const NEAR: i32 = 12 * 12 - 10 * 10;
        if y > self.skip_sampling_above_y || self.global_fluid(y).at(y) == Fluid::Lava {
            return false;
        }
        self.ensure_candidates([grid_x(x - 5), grid_y(y + 1), grid_x(z - 5)]);
        // The four nearest centres; of two as near, the later one comes first.
        let mut nearest = [(i32::MAX, 0usize); 4];
        for i in 0..12 {
            let [dx, dy, dz] = [
                self.last_cand_x[i] - x,
                self.last_cand_y[i] - y,
                self.last_cand_z[i] - z,
            ];
            let distance = dx * dx + dy * dy + dz * dz;
            if let Some(slot) = nearest.iter().position(|&(other, _)| distance <= other) {
                nearest[slot..].rotate_right(1);
                nearest[slot] = (distance, self.last_cand_idx[i]);
            }
        }
        let status = nearest.map(|(_, index)| self.status(index));
        let differ =
            |a: usize, b: usize| nearest[b].0 - nearest[a].0 <= NEAR && status[a] != status[b];
        if nearest[1].0 - nearest[0].0 >= 25 {
            return differ(0, 1);
        }
        if status[0].at(y) == Fluid::Water && self.global_fluid(y - 1).at(y - 1) == Fluid::Lava {
            return true;
        }
        status[0] != status[1]
            || differ(1, 2)
            || differ(0, 2)
            || nearest[2].0 - nearest[0].0 <= NEAR && differ(0, 3)
    }

    fn pressure(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        barrier_noise: &mut f64,
        status1: Status,
        status2: Status,
    ) -> f64 {
        let type1 = status1.at(y);
        let type2 = status2.at(y);
        if (type1 == Fluid::Lava && type2 == Fluid::Water)
            || (type1 == Fluid::Water && type2 == Fluid::Lava)
        {
            return 2.0;
        }
        let fluid_y_diff = (status1.level - status2.level).abs();
        if fluid_y_diff == 0 {
            return 0.0;
        }
        let average_fluid_y = 0.5 * f64::from(status1.level + status2.level);
        let how_far_above = f64::from(y) + 0.5 - average_fluid_y;
        let base_value = f64::from(fluid_y_diff) / 2.0;
        let distance_from_edge = base_value - how_far_above.abs();
        let gradient = if how_far_above > 0.0 {
            let center = 0.0 + distance_from_edge;
            if center > 0.0 {
                center / 1.5
            } else {
                center / 2.5
            }
        } else {
            let center = 3.0 + distance_from_edge;
            if center > 0.0 {
                center / 3.0
            } else {
                center / 10.0
            }
        };
        let noise_value = if (-2.0..=2.0).contains(&gradient) {
            if barrier_noise.is_nan() {
                *barrier_noise = self.sample(Which::Barrier, x, y, z);
            }
            *barrier_noise
        } else {
            0.0
        };
        2.0 * (noise_value + gradient)
    }

    #[inline(always)]
    fn status(&mut self, index: usize) -> Status {
        // SAFETY: `index` comes from `last_cand_idx`, whose entries index the caches.
        let cached = unsafe { *self.status_cache.get_unchecked(index) };
        if let Some(status) = cached {
            return status;
        }
        self.status_slow(index)
    }

    #[inline(never)]
    fn status_slow(&mut self, index: usize) -> Status {
        // SAFETY: `index` comes from `last_cand_idx`, whose entries index the caches.
        let location = unsafe { *self.location_cache.get_unchecked(index) }
            .expect("aquifer location is cached");
        let status = self.compute_fluid(location[0], location[1], location[2]);
        // SAFETY: same index invariant as above.
        unsafe { *self.status_cache.get_unchecked_mut(index) = Some(status) };
        status
    }

    fn compute_fluid(&mut self, x: i32, y: i32, z: i32) -> Status {
        let global = self.global_fluid(y);
        let mut lowest_preliminary_surface = i32::MAX;
        let top_of_cell = y + 12;
        let bottom_of_cell = y - 12;
        let mut surface_at_center_under_global = false;
        for offset in SURFACE_SAMPLING_OFFSETS_IN_CHUNKS {
            let sample_x = x + offset[0] * 16;
            let sample_z = z + offset[1] * 16;
            let surface_level = self.surface_level(sample_x, sample_z);
            let adjusted = surface_level + 8;
            let start = offset[0] == 0 && offset[1] == 0;
            if start && bottom_of_cell > adjusted {
                return global;
            }
            let top_pokes_above = top_of_cell > adjusted;
            if top_pokes_above || start {
                let global_at_surface = self.global_fluid(adjusted);
                if global_at_surface.at(adjusted) != Fluid::Air {
                    if start {
                        surface_at_center_under_global = true;
                    }
                    if top_pokes_above {
                        return global_at_surface;
                    }
                }
            }
            lowest_preliminary_surface = lowest_preliminary_surface.min(surface_level);
        }
        let fluid_surface_level = self.compute_surface_level(
            x,
            y,
            z,
            global,
            lowest_preliminary_surface,
            surface_at_center_under_global,
        );
        Status {
            level: fluid_surface_level,
            fluid: self.compute_fluid_type(x, y, z, global, fluid_surface_level),
        }
    }

    fn compute_surface_level(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        global: Status,
        lowest_surface_level: i32,
        surface_at_center_under_global: bool,
    ) -> i32 {
        let (partially_flooded, fully_flooded);
        if self.sample(Which::Exclusion, x, y, z) > 0.0 {
            partially_flooded = -1.0;
            fully_flooded = -1.0;
        } else {
            let distance_below_surface = lowest_surface_level + 8 - y;
            let factor = if surface_at_center_under_global {
                let alpha = inverse_lerp(f64::from(distance_below_surface), 0.0, 64.0);
                if alpha < 0.0 {
                    1.0
                } else if alpha > 1.0 {
                    0.0
                } else {
                    lerp(alpha, 1.0, 0.0)
                }
            } else {
                0.0
            };
            let noise = self.sample(Which::Floodedness, x, y, z).clamp(-1.0, 1.0);
            let map = |value: f64, to_min: f64, to_max: f64| {
                lerp(inverse_lerp(value, 1.0, 0.0), to_min, to_max)
            };
            let fully_threshold = map(factor, -0.3, 0.8);
            let partially_threshold = map(factor, -0.8, 0.4);
            partially_flooded = noise - partially_threshold;
            fully_flooded = noise - fully_threshold;
        }
        if fully_flooded > 0.0 {
            global.level
        } else if partially_flooded > 0.0 {
            self.randomized_fluid_surface_level(x, y, z, lowest_surface_level)
        } else {
            WAY_BELOW_MIN_Y
        }
    }

    fn randomized_fluid_surface_level(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        lowest_surface_level: i32,
    ) -> i32 {
        let cell_x = x.div_euclid(16);
        let cell_y = y.div_euclid(40);
        let cell_z = z.div_euclid(16);
        let middle_y = cell_y * 40 + 20;
        // A float product, like the sample itself.
        let spread = f64::from(self.sample(Which::Spread, cell_x, cell_y, cell_z) as f32 * 10.0);
        let quantized = (spread / 3.0).floor() as i32 * 3;
        lowest_surface_level.min(middle_y + quantized)
    }

    fn compute_fluid_type(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        global: Status,
        fluid_surface_level: i32,
    ) -> Fluid {
        let mut fluid = global.fluid;
        if fluid_surface_level <= -10
            && fluid_surface_level != WAY_BELOW_MIN_Y
            && global.fluid != Fluid::Lava
        {
            let lava = self.sample(
                Which::Lava,
                x.div_euclid(64),
                y.div_euclid(40),
                z.div_euclid(64),
            );
            if lava.abs() > 0.3 {
                fluid = Fluid::Lava;
            }
        }
        fluid
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fluid_status_is_air_at_and_above_its_level() {
        let status = Status {
            level: 63,
            fluid: Fluid::Water,
        };
        assert_eq!(status.at(62), Fluid::Water);
        assert_eq!(status.at(63), Fluid::Air);
    }

    #[test]
    fn similarity_is_one_for_equal_distances_and_drops_by_a_25th() {
        assert_eq!(similarity(10, 10), 1.0);
        assert!((similarity(10, 11) - 0.96).abs() < 1e-12);
    }

    #[test]
    fn grid_helpers_floor_negative_coordinates() {
        assert_eq!(grid_y(-1), -1);
        assert_eq!(grid_y(-12), -1);
        assert_eq!(grid_y(-13), -2);
        assert_eq!(grid_x(-1), -1);
        assert_eq!(from_grid_x(-1, 3), -13);
    }
}
