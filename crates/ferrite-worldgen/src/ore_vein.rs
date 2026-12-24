//! Ore veins (`OreVeinRule`): the copper and iron veins of the overworld, sampled from three
//! density functions exactly like vanilla's `DensitySampler` volumes (`float` arithmetic, with the
//! `interpolated` nodes sampled at 4x8x4 cell corners and filled by `InterpolatedFunction`).
//!
//! Callers: `vanilla_loader::load_dimension_generator` compiles [`OreVeinFunctions`] for every
//! `ore_vein` rule of the dimension's `material_rule`; `chunk_gen::GenSurfaceEnv` owns a
//! [`VeinGrids`] per chunk and answers `material::SurfaceEnv::vein_*` through [`sample_block`].
//! Data in: compiled density trees, the chunk origin and the dimension's min y; data out: one
//! `f32` per block and function.

use crate::density::{
    Axis, BinaryOp, DensityFunction, EvalCache, FunctionContext, MappedOp, NoiseMap,
};

/// The three functions of one `ore_vein` rule.
#[derive(Debug, Clone)]
pub struct OreVeinFunctions {
    /// The density function reference of the rule (its identity inside `material_rule`).
    pub name: String,
    pub density: DensityFunction,
    pub richness: DensityFunction,
    pub filler_gap: DensityFunction,
}

/// Cells are 4 blocks wide and 8 tall for every ore vein node.
const CELL_XZ: i32 = 4;
const CELL_Y: i32 = 8;
/// Veins live below this height, so the interpolation buffers stop here.
pub(crate) const VOLUME_TOP: i32 = 64;

/// Canonical identity of a simple interpolated vein-noise input (a single noise, optionally gated
/// by a `y` range choice). Cloned density trees of the same shared noise (`ore_veininess`, ...)
/// get the same key, so one grid serves every vein and purpose in the chunk.
#[derive(Clone, Copy, PartialEq, Eq)]
struct FieldKey {
    noise: usize,
    xz_scale: u64,
    y_scale: u64,
    lo: u64,
    hi: u64,
    fallback: u64,
    from_coordinate: i32,
    to_coordinate: i32,
    from_value: u64,
    to_value: u64,
    gated: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GridKey {
    Field(FieldKey),
    Ptr(usize),
}

fn simple_noise_key(df: &DensityFunction) -> Option<(usize, u64, u64)> {
    match df {
        DensityFunction::Wrapper(inner) | DensityFunction::Cached { input: inner, .. } => {
            simple_noise_key(inner)
        }
        DensityFunction::Noise {
            noise: Some(noise),
            xz_scale,
            y_scale,
            shift_x: None,
            shift_z: None,
            ..
        } => Some((
            std::sync::Arc::as_ptr(noise) as usize,
            xz_scale.to_bits(),
            y_scale.to_bits(),
        )),
        _ => None,
    }
}

fn field_key(df: &DensityFunction) -> Option<FieldKey> {
    match df {
        DensityFunction::Wrapper(inner) | DensityFunction::Cached { input: inner, .. } => {
            field_key(inner)
        }
        DensityFunction::Noise { .. } => {
            let (noise, xz_scale, y_scale) = simple_noise_key(df)?;
            Some(FieldKey {
                noise,
                xz_scale,
                y_scale,
                lo: 0,
                hi: 0,
                fallback: 0,
                from_coordinate: 0,
                to_coordinate: 0,
                from_value: 0,
                to_value: 0,
                gated: false,
            })
        }
        DensityFunction::RangeChoice {
            input,
            min_inclusive,
            max_exclusive,
            when_in_range,
            when_out_of_range,
        } => {
            let DensityFunction::Gradient {
                axis: Axis::Y,
                from_coordinate,
                to_coordinate,
                from_value,
                to_value,
            } = input.as_ref()
            else {
                return None;
            };
            let DensityFunction::Constant(fallback) = when_out_of_range.as_ref() else {
                return None;
            };
            let (noise, xz_scale, y_scale) = simple_noise_key(when_in_range)?;
            Some(FieldKey {
                noise,
                xz_scale,
                y_scale,
                lo: min_inclusive.to_bits(),
                hi: max_exclusive.to_bits(),
                fallback: fallback.to_bits(),
                from_coordinate: *from_coordinate,
                to_coordinate: *to_coordinate,
                from_value: from_value.to_bits(),
                to_value: to_value.to_bits(),
                gated: true,
            })
        }
        _ => None,
    }
}

const FULL_RANGE: (usize, usize) = (0, usize::MAX);

/// The interpolation buffers of one chunk, keyed by the `interpolated` node's input or by the
/// canonical shared-noise field identity.
#[derive(Default)]
pub struct VeinGrids {
    /// A handful of entries (one per interpolated noise of the vein trees): a linear scan beats
    /// hashing the key for every block. The key includes the filled height-cell range.
    grids: Vec<((GridKey, usize, usize), Vec<f32>)>,
    last: Option<((GridKey, usize, usize), usize)>,
}

impl VeinGrids {
    fn grid_index(&mut self, key: (GridKey, usize, usize)) -> Option<usize> {
        if let Some((last_key, at)) = self.last
            && last_key == key
        {
            return Some(at);
        }
        let at = self.grids.iter().position(|(k, _)| *k == key)?;
        self.last = Some((key, at));
        Some(at)
    }
}

fn lerp(a: f32, p0: f32, p1: f32) -> f32 {
    p0 + a * (p1 - p0)
}

/// Samples `input` at the cell corners of the chunk volume and interpolates it to every block
/// (`InterpolatedFunction.Sampler.sampleWithBlockStep` + `fillCell`).
#[inline(never)]
fn build_grid(
    input: &DensityFunction,
    noises: &NoiseMap,
    cache: &mut EvalCache,
    base_x: i32,
    base_z: i32,
    min_y: i32,
    y_cells: Option<(usize, usize)>,
) -> Vec<f32> {
    let cells_xz = (16 / CELL_XZ) as usize;
    let cells_y = ((VOLUME_TOP - min_y) / CELL_Y) as usize;
    let (nx, ny) = (cells_xz + 1, cells_y + 1);
    let mut corners = vec![0.0f32; nx * ny * nx];
    let at = |x: usize, y: usize, z: usize| (z * ny + y) * nx + x;
    // Sample the 5x5 xz corner grid at each height at once: the density tree's noises are
    // then evaluated 8-wide (`compute_batch_xz`) instead of one point at a time.
    let count = nx * nx;
    assert!(count <= 25);
    let mut xs = [0i32; 25];
    let mut zs = [0i32; 25];
    for z in 0..nx {
        for x in 0..nx {
            xs[z * nx + x] = base_x + x as i32 * CELL_XZ;
            zs[z * nx + x] = base_z + z as i32 * CELL_XZ;
        }
    }
    let mut row = [0.0f64; 25];
    let corner_lo = y_cells.map_or(0, |(lo, _)| lo);
    let corner_hi = y_cells.map_or(ny - 1, |(_, hi)| hi);
    for y in corner_lo..=corner_hi {
        let wy = min_y + y as i32 * CELL_Y;
        input.compute_batch_xz(
            &xs[..count],
            wy,
            &zs[..count],
            noises,
            cache,
            &mut row[..count],
        );
        for z in 0..nx {
            for x in 0..nx {
                corners[at(x, y, z)] = row[z * nx + x] as f32;
            }
        }
    }
    let height = (VOLUME_TOP - min_y) as usize;
    let total = height * 256;
    let mut out: Vec<f32> = vec![0.0; total];
    let out_ptr = out.as_mut_ptr();
    let (inv_xz, inv_y) = (1.0f32 / CELL_XZ as f32, 1.0f32 / CELL_Y as f32);
    let (cell_lo, cell_hi) = y_cells.unwrap_or((0, cells_y));
    for cz in 0..cells_xz {
        for cx in 0..cells_xz {
            for cy in cell_lo..cell_hi {
                let v000 = corners[at(cx, cy, cz)];
                let v100 = corners[at(cx + 1, cy, cz)];
                let v001 = corners[at(cx, cy, cz + 1)];
                let v101 = corners[at(cx + 1, cy, cz + 1)];
                let v010 = corners[at(cx, cy + 1, cz)];
                let v110 = corners[at(cx + 1, cy + 1, cz)];
                let v011 = corners[at(cx, cy + 1, cz + 1)];
                let v111 = corners[at(cx + 1, cy + 1, cz + 1)];
                for z in 0..CELL_XZ as usize {
                    let alpha_z = z as f32 * inv_xz;
                    let v00 = lerp(alpha_z, v000, v001);
                    let v01 = lerp(alpha_z, v010, v011);
                    let v10 = lerp(alpha_z, v100, v101);
                    let v11 = lerp(alpha_z, v110, v111);
                    let lz = cz * CELL_XZ as usize + z;
                    for x in 0..CELL_XZ as usize {
                        let alpha_x = x as f32 * inv_xz;
                        let v_0 = lerp(alpha_x, v00, v10);
                        let v_1 = lerp(alpha_x, v01, v11);
                        let step = (v_1 - v_0) * inv_y;
                        let mut value = v_0;
                        let lx = cx * CELL_XZ as usize + x;
                        let base = (lz * 16 + lx) * height + cy * CELL_Y as usize;
                        // SAFETY: `base + CELL_Y <= total`: the loops cover every column
                        // `(lx, lz)` and every height block exactly once.
                        let dest = unsafe { out_ptr.add(base) };
                        for y in 0..CELL_Y as usize {
                            unsafe { *dest.add(y) = value };
                            value += step;
                        }
                    }
                }
            }
        }
    }
    out
}

/// Everything [`sample_block`] needs besides the tree: the chunk and the noise state.
pub struct VeinContext<'a> {
    pub noises: &'a NoiseMap,
    pub cache: &'a mut EvalCache,
    pub base_x: i32,
    pub base_z: i32,
    pub min_y: i32,
}

/// Evaluates a vein function at a block in vanilla's `float` arithmetic.
#[inline(always)]
pub fn sample_block(
    grids: &mut VeinGrids,
    ctx: &mut VeinContext<'_>,
    df: &DensityFunction,
    x: i32,
    y: i32,
    z: i32,
) -> f32 {
    // Peel transparent wrappers without a recursive call: `cache` wraps the toggle and mask
    // grids, which are visited on every block of the open vein heights.
    let mut df = df;
    while let DensityFunction::Wrapper(inner) | DensityFunction::Cached { input: inner, .. } = df {
        df = inner;
    }
    match df {
        DensityFunction::Interpolated(input) => {
            let key = input.as_ref() as *const DensityFunction as usize;
            if y >= VOLUME_TOP || y < ctx.min_y {
                return input.compute_cached(FunctionContext::new(x, y, z), ctx.noises, ctx.cache)
                    as f32;
            }
            let grid_key = match field_key(input) {
                Some(field) => GridKey::Field(field),
                None => GridKey::Ptr(key),
            };
            let fkey = (grid_key, 0, usize::MAX);
            let at = match grids.grid_index(fkey) {
                Some(at) => at,
                None => {
                    let grid = build_grid(
                        input, ctx.noises, ctx.cache, ctx.base_x, ctx.base_z, ctx.min_y, None,
                    );
                    grids.grids.push((fkey, grid));
                    let at = grids.grids.len() - 1;
                    grids.last = Some((fkey, at));
                    at
                }
            };
            let grid = unsafe { &grids.grids.get_unchecked(at).1 };
            let height = (VOLUME_TOP - ctx.min_y) as usize;
            let lx = x - ctx.base_x;
            let lz = z - ctx.base_z;
            debug_assert!((0..16).contains(&lx) && (0..16).contains(&lz));
            let col = lz as usize * 16 + lx as usize;
            let idx = col * height + (y - ctx.min_y) as usize;
            debug_assert!(idx < grid.len());
            // SAFETY: callers sample blocks inside the chunk whose 4x8x4 grid was built.
            unsafe { *grid.get_unchecked(idx) }
        }
        DensityFunction::Constant(c) => *c as f32,
        DensityFunction::Noise {
            noise_id,
            noise,
            xz_scale,
            y_scale,
            shift_x,
            shift_z,
        } if shift_x.is_none() && shift_z.is_none() => {
            let resolved = noise
                .as_deref()
                .or_else(|| ctx.noises.get(noise_id).map(|n| &**n));
            resolved.map_or(0.0, |n| {
                n.get_value(
                    x as f64 * xz_scale + 0.0,
                    y as f64 * y_scale,
                    z as f64 * xz_scale + 0.0,
                ) as f32
            })
        }
        _ => sample_block_slow(grids, ctx, df, x, y, z),
    }
}

#[inline]
fn sample_block_slow(
    grids: &mut VeinGrids,
    ctx: &mut VeinContext<'_>,
    df: &DensityFunction,
    x: i32,
    y: i32,
    z: i32,
) -> f32 {
    match df {
        DensityFunction::Mapped { op, input } => {
            let v = sample_block(grids, ctx, input, x, y, z);
            match op {
                MappedOp::Abs => v.abs(),
                MappedOp::Square => v * v,
                MappedOp::Cube => v * v * v,
                MappedOp::HalfNegative => {
                    if v > 0.0 {
                        v
                    } else {
                        v * 0.5
                    }
                }
                MappedOp::QuarterNegative => {
                    if v > 0.0 {
                        v
                    } else {
                        v * 0.25
                    }
                }
                MappedOp::Squeeze => {
                    let c = v.clamp(-1.0, 1.0);
                    c / 2.0 - c * c * c / 24.0
                }
                MappedOp::Negate => -v,
            }
        }
        DensityFunction::Binary { op, arg1, arg2 } => {
            let a = sample_block(grids, ctx, arg1, x, y, z);
            let b = sample_block(grids, ctx, arg2, x, y, z);
            match op {
                BinaryOp::Add => a + b,
                BinaryOp::Sub => a - b,
                BinaryOp::Mul => a * b,
                BinaryOp::Div => a / b,
                BinaryOp::Min => a.min(b),
                BinaryOp::Max => a.max(b),
            }
        }
        DensityFunction::Clamp { input, min, max } => {
            sample_block(grids, ctx, input, x, y, z).clamp(*min as f32, *max as f32)
        }
        DensityFunction::RangeChoice {
            input,
            min_inclusive,
            max_exclusive,
            when_in_range,
            when_out_of_range,
        } => {
            let v = sample_block(grids, ctx, input, x, y, z);
            if v >= *min_inclusive as f32 && v < *max_exclusive as f32 {
                sample_block(grids, ctx, when_in_range, x, y, z)
            } else {
                sample_block(grids, ctx, when_out_of_range, x, y, z)
            }
        }
        // The wrapper peeled all transparent wrappers and handled Interpolated/Constant before
        // calling this function, and recursive calls go back through the wrapper.
        DensityFunction::Wrapper(_)
        | DensityFunction::Cached { .. }
        | DensityFunction::Interpolated(_)
        | DensityFunction::Constant(_) => unsafe { core::hint::unreachable_unchecked() },
        leaf => leaf.compute_cached(FunctionContext::new(x, y, z), ctx.noises, ctx.cache) as f32,
    }
}

/// `true` when the value of `df` depends on the block height only (no x/z noise anywhere).
fn is_pure_y(df: &DensityFunction) -> bool {
    match df {
        DensityFunction::Constant(_) => true,
        DensityFunction::Gradient { axis, .. } => *axis == crate::density::Axis::Y,
        DensityFunction::Mapped { input, .. }
        | DensityFunction::Clamp { input, .. }
        | DensityFunction::Wrapper(input)
        | DensityFunction::Cached { input, .. } => is_pure_y(input),
        DensityFunction::Binary { arg1, arg2, .. } => is_pure_y(arg1) && is_pure_y(arg2),
        _ => false,
    }
}

/// The heights at which a vein tree can leave its fallback value. Ore vein densities start with a
/// `range_choice` on `y`; outside that range the whole tree is the constant `fallback`, so the
/// per-block tree walk is replaced by one table lookup. Heights are tested with the same `f32`
/// comparison [`sample_block`] makes, so the lookup is exact.
pub struct YGate {
    min_y: i32,
    pass: Vec<u8>,
    fallback: f32,
}

impl YGate {
    /// Builds the gate of `df` for the heights `min_y..=max_y`; `None` when the tree has no
    /// `y`-only top level range choice.
    pub fn build(
        df: &DensityFunction,
        ctx: &mut VeinContext<'_>,
        min_y: i32,
        max_y: i32,
    ) -> Option<Self> {
        let DensityFunction::RangeChoice {
            input,
            min_inclusive,
            max_exclusive,
            when_out_of_range,
            ..
        } = df
        else {
            return None;
        };
        let DensityFunction::Constant(fallback) = when_out_of_range.as_ref() else {
            return None;
        };
        if !is_pure_y(input) {
            return None;
        }
        let mut grids = VeinGrids::default();
        let (x, z) = (ctx.base_x, ctx.base_z);
        let pass = (min_y..=max_y)
            .map(|y| {
                let v = sample_block(&mut grids, ctx, input, x, y, z);
                u8::from(v >= *min_inclusive as f32 && v < *max_exclusive as f32)
            })
            .collect();
        Some(Self {
            min_y,
            pass,
            fallback: *fallback as f32,
        })
    }

    /// Whether `constant_at(y)` is `None` or its fallback can be positive.
    #[inline]
    pub fn may_apply_at(&self, y: i32) -> bool {
        let rel = y.wrapping_sub(self.min_y);
        if rel < 0 {
            return true;
        }
        let at = rel as usize;
        at >= self.pass.len() || unsafe { *self.pass.get_unchecked(at) } != 0 || self.fallback > 0.0
    }

    /// `Some(value)` when the tree evaluates to `value` at height `y` without any noise.
    #[inline]
    pub fn constant_at(&self, y: i32) -> Option<f32> {
        let rel = y.wrapping_sub(self.min_y);
        if rel < 0 {
            return None;
        }
        let at = rel as usize;
        if at < self.pass.len() && unsafe { *self.pass.get_unchecked(at) } == 0 {
            Some(self.fallback)
        } else {
            None
        }
    }
}

/// Peels the transparent wrappers [`sample_block`] looks through.
fn peel(mut df: &DensityFunction) -> &DensityFunction {
    while let DensityFunction::Wrapper(inner) | DensityFunction::Cached { input: inner, .. } = df {
        df = inner;
    }
    df
}

/// The vanilla vein shape `range_choice(y) { range_choice(mask) { .. } else c }` with
/// `mask = range_choice(toggle in [lo, hi)) { m } else ..`: whenever the interpolated `toggle`
/// lies in `[lo, hi)` the mask is the constant `m`, which the outer range rejects, so the density
/// is `value`. Checking the toggle replaces a walk over about ten tree nodes per block.
pub struct ToggleReject<'a> {
    node: &'a DensityFunction,
    lo: f32,
    hi: f32,
    value: f32,
}

impl<'a> ToggleReject<'a> {
    fn find(df: &'a DensityFunction) -> Option<Self> {
        let DensityFunction::RangeChoice { when_in_range, .. } = df else {
            return None;
        };
        let DensityFunction::RangeChoice {
            input: mask,
            min_inclusive: mask_min,
            max_exclusive: mask_max,
            when_out_of_range: rejected,
            ..
        } = when_in_range.as_ref()
        else {
            return None;
        };
        let DensityFunction::Constant(value) = rejected.as_ref() else {
            return None;
        };
        let DensityFunction::RangeChoice {
            input: toggle,
            min_inclusive: lo,
            max_exclusive: hi,
            when_in_range: mask_inside,
            ..
        } = peel(mask)
        else {
            return None;
        };
        let DensityFunction::Constant(inside) = mask_inside.as_ref() else {
            return None;
        };
        let inside = *inside as f32;
        if inside >= *mask_min as f32 && inside < *mask_max as f32 {
            return None;
        }
        let node = peel(toggle);
        if !matches!(node, DensityFunction::Interpolated(_)) {
            return None;
        }
        Some(Self {
            node,
            lo: *lo as f32,
            hi: *hi as f32,
            value: *value as f32,
        })
    }
}

/// A vein tree of the vanilla shape whose whole per-block density can be evaluated from the
/// three interpolated grids (toggle and the two mask noise fields) without a tree walk.
struct FusedVein<'a> {
    grid_inputs: [&'a DensityFunction; 4],
    grid_keys: [usize; 4],
    grid_slots: std::cell::Cell<[usize; 4]>,
    toggle_lo: f32,
    toggle_hi: f32,
    toggle_inside: f32,
    mask_base: f32,
    mask_lo: f32,
    mask_hi: f32,
    mask_out: f32,
    negate: bool,
    toggle_offset: f32,
    y_hi: f32,
    y_lo: f32,
    clamp_min: f32,
    clamp_max: f32,
    scale: f32,
    offset: f32,
    expr_lo: f32,
    expr_hi: f32,
    expr_ok: f32,
    expr_out: f32,
    outer_lo: f32,
    outer_hi: f32,
}

fn df_const(df: &DensityFunction) -> Option<f32> {
    match peel(df) {
        DensityFunction::Constant(c) => Some(*c as f32),
        _ => None,
    }
}

fn df_binary(df: &DensityFunction) -> Option<(BinaryOp, &DensityFunction, &DensityFunction)> {
    match peel(df) {
        DensityFunction::Binary { op, arg1, arg2 } => Some((*op, arg1, arg2)),
        _ => None,
    }
}

fn df_abs(df: &DensityFunction) -> Option<&DensityFunction> {
    match peel(df) {
        DensityFunction::Mapped {
            op: MappedOp::Abs,
            input,
        } => Some(input),
        _ => None,
    }
}

fn df_interpolated(df: &DensityFunction) -> Option<&DensityFunction> {
    match peel(df) {
        node @ DensityFunction::Interpolated(_) => Some(node),
        _ => None,
    }
}

fn interp_input(node: &DensityFunction) -> Option<&DensityFunction> {
    let mut df = node;
    while let DensityFunction::Wrapper(inner) | DensityFunction::Cached { input: inner, .. } = df {
        df = inner;
    }
    match df {
        DensityFunction::Interpolated(input) => Some(input.as_ref()),
        _ => None,
    }
}

#[inline]
fn ensure_grid(
    grids: &mut VeinGrids,
    ctx: &mut VeinContext<'_>,
    input: &DensityFunction,
    key: usize,
    y_cells: Option<(usize, usize)>,
) -> usize {
    // Recognised single-noise fields are always built over the full volume and shared across
    // veins and purposes (toggle, mask, richness all sample the same chunk grid).
    let (grid_key, y_cells) = match field_key(input) {
        Some(field) => (GridKey::Field(field), None),
        None => (GridKey::Ptr(key), y_cells),
    };
    let range = y_cells.unwrap_or(FULL_RANGE);
    let full_key = (grid_key, range.0, range.1);
    if let Some(at) = grids.grid_index(full_key) {
        return at;
    }
    let grid = build_grid(
        input, ctx.noises, ctx.cache, ctx.base_x, ctx.base_z, ctx.min_y, y_cells,
    );
    grids.grids.push((full_key, grid));
    let at = grids.grids.len() - 1;
    grids.last = Some((full_key, at));
    at
}

fn df_y_gradient(df: &DensityFunction) -> bool {
    matches!(
        peel(df),
        DensityFunction::Gradient {
            axis: crate::density::Axis::Y,
            ..
        }
    )
}

impl<'a> FusedVein<'a> {
    fn find(df: &'a DensityFunction) -> Option<Self> {
        let DensityFunction::RangeChoice {
            min_inclusive: outer_lo,
            max_exclusive: outer_hi,
            when_in_range,
            when_out_of_range,
            ..
        } = peel(df)
        else {
            return None;
        };
        let mask_out = df_const(when_out_of_range)?;
        let DensityFunction::RangeChoice {
            input: mask,
            min_inclusive: mask_min,
            max_exclusive: mask_max,
            when_in_range: expr,
            when_out_of_range: expr_out_node,
        } = peel(when_in_range)
        else {
            return None;
        };
        let expr_out = df_const(expr_out_node)?;
        let mask = peel(mask);
        let DensityFunction::RangeChoice {
            input: toggle,
            min_inclusive: toggle_lo,
            max_exclusive: toggle_hi,
            when_in_range: toggle_inside,
            when_out_of_range: mask_expr,
        } = mask
        else {
            return None;
        };
        let toggle_mask = df_interpolated(toggle)?;
        let toggle_inside = df_const(toggle_inside)?;
        let (BinaryOp::Sub, mask_base_node, mask_max_node) = df_binary(mask_expr)? else {
            return None;
        };
        let mask_base = df_const(mask_base_node)?;
        let (BinaryOp::Max, abs_a, abs_b) = df_binary(mask_max_node)? else {
            return None;
        };
        let mask_a = df_interpolated(df_abs(abs_a)?)?;
        let mask_b = df_interpolated(df_abs(abs_b)?)?;
        let DensityFunction::RangeChoice {
            input: expr_input,
            min_inclusive: expr_lo,
            max_exclusive: expr_hi,
            when_in_range: expr_ok,
            when_out_of_range: expr_out2,
        } = peel(expr)
        else {
            return None;
        };
        let expr_ok = df_const(expr_ok)?;
        if df_const(expr_out2)? != expr_out {
            return None;
        }
        // `(signed_toggle - toggle_offset) + ((clamp(min(y_hi - y, y - y_lo), ..) * scale) + offset)`
        let (BinaryOp::Add, left, right) = df_binary(expr_input)? else {
            return None;
        };
        let (BinaryOp::Sub, toggle_term, toggle_offset_node) = df_binary(left)? else {
            return None;
        };
        let (negate, toggle_term) = match peel(toggle_term) {
            DensityFunction::Mapped {
                op: MappedOp::Negate,
                input,
            } => (true, input.as_ref()),
            node => (false, node),
        };
        let toggle_expr = df_interpolated(toggle_term)?;
        let toggle_offset = df_const(toggle_offset_node)?;
        let (BinaryOp::Add, mul_node, offset_node) = df_binary(right)? else {
            return None;
        };
        let offset = df_const(offset_node)?;
        let (BinaryOp::Mul, clamp_node, scale_node) = df_binary(mul_node)? else {
            return None;
        };
        let scale = df_const(scale_node)?;
        let DensityFunction::Clamp {
            input: min_node,
            min: clamp_min,
            max: clamp_max,
        } = peel(clamp_node)
        else {
            return None;
        };
        let (BinaryOp::Min, hi_node, lo_node) = df_binary(min_node)? else {
            return None;
        };
        let (BinaryOp::Sub, y_hi_node, y_node1) = df_binary(hi_node)? else {
            return None;
        };
        let (BinaryOp::Sub, y_node2, y_lo_node) = df_binary(lo_node)? else {
            return None;
        };
        if !df_y_gradient(y_node1) || !df_y_gradient(y_node2) {
            return None;
        }
        let toggle_input = interp_input(toggle_mask)?;
        let mask_a_input = interp_input(mask_a)?;
        let mask_b_input = interp_input(mask_b)?;
        let toggle_expr_input = interp_input(toggle_expr)?;
        Some(Self {
            grid_inputs: [toggle_input, mask_a_input, mask_b_input, toggle_expr_input],
            grid_keys: [
                toggle_input as *const DensityFunction as usize,
                mask_a_input as *const DensityFunction as usize,
                mask_b_input as *const DensityFunction as usize,
                toggle_expr_input as *const DensityFunction as usize,
            ],
            grid_slots: std::cell::Cell::new([usize::MAX; 4]),
            toggle_lo: *toggle_lo as f32,
            toggle_hi: *toggle_hi as f32,
            toggle_inside,
            mask_base,
            mask_lo: *mask_min as f32,
            mask_hi: *mask_max as f32,
            mask_out,
            negate,
            toggle_offset,
            y_hi: df_const(y_hi_node)?,
            y_lo: df_const(y_lo_node)?,
            clamp_min: *clamp_min as f32,
            clamp_max: *clamp_max as f32,
            scale,
            offset,
            expr_lo: *expr_lo as f32,
            expr_hi: *expr_hi as f32,
            expr_ok,
            expr_out,
            outer_lo: *outer_lo as f32,
            outer_hi: *outer_hi as f32,
        })
    }

    /// Height-cell range whose cells can contain a height accepted by the outer y range.
    /// Returns `(first_cell, end_cell_exclusive)`; cells are `CELL_Y` blocks tall starting at
    /// `min_y`.
    fn y_cells(&self, min_y: i32) -> Option<(usize, usize)> {
        let mut lo = self.outer_lo.ceil() as i64;
        if (lo as f32) < self.outer_lo {
            lo += 1;
        }
        let mut hi = self.outer_hi.ceil() as i64;
        if (hi as f32) < self.outer_hi {
            hi += 1;
        }
        lo = lo.max(min_y as i64).min(VOLUME_TOP as i64);
        hi = hi.min(VOLUME_TOP as i64).max(min_y as i64);
        if lo >= hi {
            return None;
        }
        let cell_lo = ((lo - min_y as i64) as usize) / CELL_Y as usize;
        let cell_hi = (((hi - 1) - min_y as i64) as usize) / CELL_Y as usize;
        let cell_hi_excl = cell_hi + 1;
        let total_cells = ((VOLUME_TOP - min_y) as usize) / CELL_Y as usize;
        let lo = cell_lo.min(total_cells);
        let hi = cell_hi_excl.min(total_cells);
        (lo < hi).then_some((lo, hi))
    }

    #[inline]
    fn slots(&self, grids: &mut VeinGrids, ctx: &mut VeinContext<'_>) -> [usize; 4] {
        let mut slots = self.grid_slots.get();
        if slots[0] == usize::MAX
            || slots[1] == usize::MAX
            || slots[2] == usize::MAX
            || slots[3] == usize::MAX
        {
            let y_cells = self.y_cells(ctx.min_y);
            #[allow(clippy::needless_range_loop)]
            for i in 0..4 {
                slots[i] = ensure_grid(grids, ctx, self.grid_inputs[i], self.grid_keys[i], y_cells);
            }
            self.grid_slots.set(slots);
        }
        slots
    }

    #[inline]
    fn eval(
        &self,
        grids: &mut VeinGrids,
        ctx: &mut VeinContext<'_>,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<f32> {
        if y < ctx.min_y || y >= VOLUME_TOP {
            return None;
        }
        let height = (VOLUME_TOP - ctx.min_y) as usize;
        let lx = x - ctx.base_x;
        let lz = z - ctx.base_z;
        if !(0..16).contains(&lx) || !(0..16).contains(&lz) {
            return None;
        }
        let slots = self.slots(grids, ctx);
        let idx = (lz as usize * 16 + lx as usize) * height + (y - ctx.min_y) as usize;
        // SAFETY: `slots` index grids built for this chunk volume, and `lx/lz/y` stay in the
        // 16x16x(min_y..VOLUME_TOP) volume the grids cover.
        let g0 = unsafe { grids.grids.get_unchecked(slots[0]).1.as_ptr() };
        let g1 = unsafe { grids.grids.get_unchecked(slots[1]).1.as_ptr() };
        let g2 = unsafe { grids.grids.get_unchecked(slots[2]).1.as_ptr() };
        let g3 = unsafe { grids.grids.get_unchecked(slots[3]).1.as_ptr() };
        let grid_at = |p: *const f32| unsafe { *p.add(idx) };
        let t_mask = grid_at(g0);
        let mask = if t_mask >= self.toggle_lo && t_mask < self.toggle_hi {
            self.toggle_inside
        } else {
            let a = grid_at(g1).abs();
            let b = grid_at(g2).abs();
            self.mask_base - a.max(b)
        };
        if !(mask >= self.mask_lo && mask < self.mask_hi) {
            return Some(self.mask_out);
        }
        let t_expr = grid_at(g3);
        let yf = y as f32;
        let y_term = (self.y_hi - yf).min(yf - self.y_lo);
        let clamp = y_term.clamp(self.clamp_min, self.clamp_max);
        let signed = if self.negate { -t_expr } else { t_expr };
        let v = (signed - self.toggle_offset) + (clamp * self.scale + self.offset);
        Some(if v >= self.expr_lo && v < self.expr_hi {
            self.expr_ok
        } else {
            self.expr_out
        })
    }

    /// Evaluates this fused tree over the whole chunk volume into a dense per-block table.
    /// AVX2 path keeps the scalar operation order and rounding (no FMA).
    fn build_density_table(&self, grids: &mut VeinGrids, ctx: &mut VeinContext<'_>) -> Vec<f32> {
        let min_y = ctx.min_y;
        let height = (VOLUME_TOP - min_y) as usize;
        let Some((cell_lo, cell_hi)) = self.y_cells(min_y) else {
            return vec![self.expr_out; 256 * height];
        };
        let slots = self.slots(grids, ctx);
        let mut out = vec![0.0f32; 256 * height];
        let rel_lo = cell_lo * CELL_Y as usize;
        let rel_hi = cell_hi * CELL_Y as usize;
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 support checked above; grid tables hold 256 * height values.
            unsafe {
                self.fill_density_table_avx2(grids, &slots, min_y, rel_lo, rel_hi, &mut out);
            }
            return out;
        }
        for col in 0..256usize {
            let base = col * height;
            for rel in rel_lo..rel_hi {
                let idx = base + rel;
                let g = |slot: usize| unsafe {
                    *grids.grids.get_unchecked(slots[slot]).1.get_unchecked(idx)
                };
                let t_mask = g(0);
                let mask = if t_mask >= self.toggle_lo && t_mask < self.toggle_hi {
                    self.toggle_inside
                } else {
                    self.mask_base - g(1).abs().max(g(2).abs())
                };
                out[idx] = if !(mask >= self.mask_lo && mask < self.mask_hi) {
                    self.mask_out
                } else {
                    let yf = (min_y + rel as i32) as f32;
                    let y_term = (self.y_hi - yf).min(yf - self.y_lo);
                    let clamp = y_term.clamp(self.clamp_min, self.clamp_max);
                    let signed = if self.negate { -g(3) } else { g(3) };
                    let v = (signed - self.toggle_offset) + (clamp * self.scale + self.offset);
                    if v >= self.expr_lo && v < self.expr_hi {
                        self.expr_ok
                    } else {
                        self.expr_out
                    }
                };
            }
        }
        out
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    unsafe fn fill_density_table_avx2(
        &self,
        grids: &VeinGrids,
        slots: &[usize; 4],
        min_y: i32,
        rel_lo: usize,
        rel_hi: usize,
        out: &mut [f32],
    ) {
        use core::arch::x86_64::*;
        unsafe {
            let height = (VOLUME_TOP - min_y) as usize;
            let g0 = grids.grids.get_unchecked(slots[0]).1.as_ptr();
            let g1 = grids.grids.get_unchecked(slots[1]).1.as_ptr();
            let g2 = grids.grids.get_unchecked(slots[2]).1.as_ptr();
            let g3 = grids.grids.get_unchecked(slots[3]).1.as_ptr();
            let toggle_lo = _mm256_set1_ps(self.toggle_lo);
            let toggle_hi = _mm256_set1_ps(self.toggle_hi);
            let toggle_inside = _mm256_set1_ps(self.toggle_inside);
            let mask_base = _mm256_set1_ps(self.mask_base);
            let mask_lo = _mm256_set1_ps(self.mask_lo);
            let mask_hi = _mm256_set1_ps(self.mask_hi);
            let mask_out = _mm256_set1_ps(self.mask_out);
            let sign_mask = _mm256_set1_ps(-0.0f32);
            let neg_flip = if self.negate {
                _mm256_set1_ps(-0.0f32)
            } else {
                _mm256_setzero_ps()
            };
            let y_hi = _mm256_set1_ps(self.y_hi);
            let y_lo = _mm256_set1_ps(self.y_lo);
            let clamp_min = _mm256_set1_ps(self.clamp_min);
            let clamp_max = _mm256_set1_ps(self.clamp_max);
            let scale = _mm256_set1_ps(self.scale);
            let offset = _mm256_set1_ps(self.offset);
            let toggle_offset = _mm256_set1_ps(self.toggle_offset);
            let expr_lo = _mm256_set1_ps(self.expr_lo);
            let expr_hi = _mm256_set1_ps(self.expr_hi);
            let expr_ok = _mm256_set1_ps(self.expr_ok);
            let expr_out = _mm256_set1_ps(self.expr_out);
            let lanes = _mm256_setr_ps(0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0);
            let out_ptr = out.as_mut_ptr();
            for col in 0..256usize {
                let base = col * height;
                let mut rel = rel_lo;
                while rel + 8 <= rel_hi {
                    let idx = base + rel;
                    let t_mask = _mm256_loadu_ps(g0.add(idx));
                    let a = _mm256_andnot_ps(sign_mask, _mm256_loadu_ps(g1.add(idx)));
                    let b = _mm256_andnot_ps(sign_mask, _mm256_loadu_ps(g2.add(idx)));
                    let toggle_in = _mm256_and_ps(
                        _mm256_cmp_ps::<_CMP_GE_OQ>(t_mask, toggle_lo),
                        _mm256_cmp_ps::<_CMP_LT_OQ>(t_mask, toggle_hi),
                    );
                    let mask_expr = _mm256_sub_ps(mask_base, _mm256_max_ps(a, b));
                    let mask = _mm256_blendv_ps(mask_expr, toggle_inside, toggle_in);
                    let mask_ok = _mm256_and_ps(
                        _mm256_cmp_ps::<_CMP_GE_OQ>(mask, mask_lo),
                        _mm256_cmp_ps::<_CMP_LT_OQ>(mask, mask_hi),
                    );
                    let t_expr = _mm256_loadu_ps(g3.add(idx));
                    let signed = _mm256_xor_ps(t_expr, neg_flip);
                    let yf = _mm256_add_ps(_mm256_set1_ps((min_y + rel as i32) as f32), lanes);
                    let y_term = _mm256_min_ps(_mm256_sub_ps(y_hi, yf), _mm256_sub_ps(yf, y_lo));
                    let clamp = _mm256_min_ps(_mm256_max_ps(y_term, clamp_min), clamp_max);
                    let v = _mm256_add_ps(
                        _mm256_sub_ps(signed, toggle_offset),
                        _mm256_add_ps(_mm256_mul_ps(clamp, scale), offset),
                    );
                    let expr_ok_mask = _mm256_and_ps(
                        _mm256_cmp_ps::<_CMP_GE_OQ>(v, expr_lo),
                        _mm256_cmp_ps::<_CMP_LT_OQ>(v, expr_hi),
                    );
                    let expr = _mm256_blendv_ps(expr_out, expr_ok, expr_ok_mask);
                    let res = _mm256_blendv_ps(mask_out, expr, mask_ok);
                    _mm256_storeu_ps(out_ptr.add(idx), res);
                    rel += 8;
                }
                while rel < rel_hi {
                    let idx = base + rel;
                    let t_mask = *g0.add(idx);
                    let mask = if t_mask >= self.toggle_lo && t_mask < self.toggle_hi {
                        self.toggle_inside
                    } else {
                        let a = (*g1.add(idx)).abs();
                        let b = (*g2.add(idx)).abs();
                        self.mask_base - a.max(b)
                    };
                    *out_ptr.add(idx) = if !(mask >= self.mask_lo && mask < self.mask_hi) {
                        self.mask_out
                    } else {
                        let yf = (min_y + rel as i32) as f32;
                        let y_term = (self.y_hi - yf).min(yf - self.y_lo);
                        let clamp = y_term.clamp(self.clamp_min, self.clamp_max);
                        let t_expr = *g3.add(idx);
                        let signed = if self.negate { -t_expr } else { t_expr };
                        let v = (signed - self.toggle_offset) + (clamp * self.scale + self.offset);
                        if v >= self.expr_lo && v < self.expr_hi {
                            self.expr_ok
                        } else {
                            self.expr_out
                        }
                    };
                    rel += 1;
                }
            }
        }
    }
}

/// Everything that lets a vein density skip its tree walk.
pub struct VeinFast<'a> {
    pub y: YGate,
    toggle: Option<ToggleReject<'a>>,
    fused: Option<FusedVein<'a>>,
}

impl<'a> VeinFast<'a> {
    pub fn build(
        df: &'a DensityFunction,
        ctx: &mut VeinContext<'_>,
        min_y: i32,
        max_y: i32,
    ) -> Option<Self> {
        let y = YGate::build(df, ctx, min_y, max_y)?;
        Some(Self {
            y,
            toggle: ToggleReject::find(df),
            fused: FusedVein::find(df),
        })
    }

    /// The fallback value of the outer y range is not positive (the common overworld case).
    #[inline]
    pub fn y_fallback_nonpos(&self) -> bool {
        self.y.fallback <= 0.0
    }

    /// Dense per-block density table for this chunk volume, when the tree is fused.
    pub(crate) fn fused_density_table(
        &self,
        grids: &mut VeinGrids,
        ctx: &mut VeinContext<'_>,
    ) -> Option<Vec<f32>> {
        self.fused
            .as_ref()
            .map(|fused| fused.build_density_table(grids, ctx))
    }

    /// The density at `(x, y, z)` when it is decided without walking the tree.
    #[inline]
    pub fn quick(
        &self,
        grids: &mut VeinGrids,
        ctx: &mut VeinContext<'_>,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<f32> {
        let rel = y.wrapping_sub(self.y.min_y);
        if rel < 0 {
            return None;
        }
        let at = rel as usize;
        if at >= self.y.pass.len() {
            return None;
        }
        if unsafe { *self.y.pass.get_unchecked(at) } == 0 {
            return Some(self.y.fallback);
        }
        if let Some(fused) = &self.fused {
            return fused.eval(grids, ctx, x, y, z);
        }
        let toggle = self.toggle.as_ref()?;
        let t = sample_block(grids, ctx, toggle.node, x, y, z);
        (t >= toggle.lo && t < toggle.hi).then_some(toggle.value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn y_gradient_leaf_returns_the_block_height() {
        let y = DensityFunction::Gradient {
            axis: crate::density::Axis::Y,
            from_coordinate: -4064,
            to_coordinate: 4062,
            from_value: -4064.0,
            to_value: 4062.0,
        };
        let noises = NoiseMap::new();
        let mut cache = EvalCache::new(0);
        let mut ctx = VeinContext {
            noises: &noises,
            cache: &mut cache,
            base_x: 0,
            base_z: 0,
            min_y: -64,
        };
        let mut grids = VeinGrids::default();
        assert_eq!(sample_block(&mut grids, &mut ctx, &y, 3, 37, 5), 37.0);
        assert_eq!(sample_block(&mut grids, &mut ctx, &y, 3, -61, 5), -61.0);
    }

    #[test]
    fn range_choice_selects_by_the_float_input() {
        let tree = DensityFunction::RangeChoice {
            input: Box::new(DensityFunction::Constant(0.25)),
            min_inclusive: 0.0,
            max_exclusive: 0.5,
            when_in_range: Box::new(DensityFunction::Constant(0.7)),
            when_out_of_range: Box::new(DensityFunction::Constant(-1.0)),
        };
        let noises = NoiseMap::new();
        let mut cache = EvalCache::new(0);
        let mut ctx = VeinContext {
            noises: &noises,
            cache: &mut cache,
            base_x: 0,
            base_z: 0,
            min_y: -64,
        };
        assert_eq!(
            sample_block(&mut VeinGrids::default(), &mut ctx, &tree, 0, 0, 0),
            0.7
        );
    }

    #[test]
    fn an_interpolated_constant_stays_constant_inside_the_volume() {
        let tree = DensityFunction::Interpolated(Box::new(DensityFunction::Constant(0.5)));
        let noises = NoiseMap::new();
        let mut cache = EvalCache::new(0);
        let mut ctx = VeinContext {
            noises: &noises,
            cache: &mut cache,
            base_x: 32,
            base_z: -16,
            min_y: -64,
        };
        let mut grids = VeinGrids::default();
        for (x, y, z) in [(32, -64, -16), (47, 63, -1), (40, 0, -9)] {
            assert_eq!(sample_block(&mut grids, &mut ctx, &tree, x, y, z), 0.5);
        }
    }

    fn copper_like_tree() -> DensityFunction {
        // range_choice(y in [0, 50)) -> range_choice(noise-free x/z-free inner) else -1
        let y = || {
            Box::new(DensityFunction::Gradient {
                axis: crate::density::Axis::Y,
                from_coordinate: -4064,
                to_coordinate: 4062,
                from_value: -4064.0,
                to_value: 4062.0,
            })
        };
        DensityFunction::RangeChoice {
            input: y(),
            min_inclusive: 0.0,
            max_exclusive: 50.0,
            when_in_range: Box::new(DensityFunction::Constant(0.7)),
            when_out_of_range: Box::new(DensityFunction::Constant(-1.0)),
        }
    }

    #[test]
    fn y_gate_matches_the_full_tree_walk_at_every_height() {
        let tree = copper_like_tree();
        let noises = NoiseMap::new();
        let mut cache = EvalCache::new(0);
        let mut ctx = VeinContext {
            noises: &noises,
            cache: &mut cache,
            base_x: 32,
            base_z: -16,
            min_y: -64,
        };
        let gate = YGate::build(&tree, &mut ctx, -64, 319).expect("y-only range choice");
        let mut constant = 0;
        for y in -80..340 {
            let full = sample_block(&mut VeinGrids::default(), &mut ctx, &tree, 40, y, -9);
            match gate.constant_at(y) {
                Some(v) => {
                    constant += 1;
                    assert_eq!(v, full, "gated value at y={y}");
                }
                None => assert!((0..50).contains(&y) || !(-64..320).contains(&y), "y={y}"),
            }
        }
        assert_eq!(constant, 384 - 50);
    }

    #[test]
    fn y_gate_refuses_trees_that_read_horizontal_noise() {
        let noises = NoiseMap::new();
        let mut cache = EvalCache::new(0);
        let mut ctx = VeinContext {
            noises: &noises,
            cache: &mut cache,
            base_x: 0,
            base_z: 0,
            min_y: -64,
        };
        let x_input = DensityFunction::RangeChoice {
            input: Box::new(DensityFunction::Gradient {
                axis: crate::density::Axis::X,
                from_coordinate: 0,
                to_coordinate: 10,
                from_value: 0.0,
                to_value: 10.0,
            }),
            min_inclusive: 0.0,
            max_exclusive: 5.0,
            when_in_range: Box::new(DensityFunction::Constant(1.0)),
            when_out_of_range: Box::new(DensityFunction::Constant(-1.0)),
        };
        assert!(YGate::build(&x_input, &mut ctx, -64, 63).is_none());
        assert!(YGate::build(&DensityFunction::Constant(1.0), &mut ctx, -64, 63).is_none());
    }

    #[test]
    fn grids_are_built_once_per_interpolated_node() {
        let a = DensityFunction::Interpolated(Box::new(DensityFunction::Constant(0.25)));
        let b = DensityFunction::Interpolated(Box::new(DensityFunction::Constant(0.75)));
        let noises = NoiseMap::new();
        let mut cache = EvalCache::new(0);
        let mut ctx = VeinContext {
            noises: &noises,
            cache: &mut cache,
            base_x: 0,
            base_z: 0,
            min_y: -64,
        };
        let mut grids = VeinGrids::default();
        for _ in 0..3 {
            assert_eq!(sample_block(&mut grids, &mut ctx, &a, 1, 2, 3), 0.25);
            assert_eq!(sample_block(&mut grids, &mut ctx, &b, 4, 5, 6), 0.75);
        }
        assert_eq!(grids.grids.len(), 2);
    }

    /// `range_choice(y) { range_choice(mask) { 0.7 } else -1 } else -1` with
    /// `mask = range_choice(toggle in [-0.4, 0.4)) { -1 } else 0.5` and `toggle` an interpolated
    /// gradient along x, the exact shape of the vanilla copper and iron densities.
    fn vein_like_tree() -> DensityFunction {
        let y = || {
            Box::new(DensityFunction::Gradient {
                axis: crate::density::Axis::Y,
                from_coordinate: -4064,
                to_coordinate: 4062,
                from_value: -4064.0,
                to_value: 4062.0,
            })
        };
        let toggle = DensityFunction::Cached {
            id: 0,
            is_2d: false,
            input: Box::new(DensityFunction::Interpolated(Box::new(
                DensityFunction::Gradient {
                    axis: crate::density::Axis::X,
                    from_coordinate: 0,
                    to_coordinate: 32,
                    from_value: -1.0,
                    to_value: 1.0,
                },
            ))),
        };
        let mask = DensityFunction::Cached {
            id: 1,
            is_2d: false,
            input: Box::new(DensityFunction::RangeChoice {
                input: Box::new(toggle),
                min_inclusive: -0.4,
                max_exclusive: 0.4,
                when_in_range: Box::new(DensityFunction::Constant(-1.0)),
                when_out_of_range: Box::new(DensityFunction::Constant(0.5)),
            }),
        };
        DensityFunction::RangeChoice {
            input: y(),
            min_inclusive: 0.0,
            max_exclusive: 50.0,
            when_in_range: Box::new(DensityFunction::RangeChoice {
                input: Box::new(mask),
                min_inclusive: 0.0,
                max_exclusive: 1_000_000.0,
                when_in_range: Box::new(DensityFunction::Constant(0.7)),
                when_out_of_range: Box::new(DensityFunction::Constant(-1.0)),
            }),
            when_out_of_range: Box::new(DensityFunction::Constant(-1.0)),
        }
    }

    #[test]
    fn quick_density_matches_the_full_tree_for_every_block() {
        let tree = vein_like_tree();
        let noises = NoiseMap::new();
        let mut cache = EvalCache::new(2);
        let mut ctx = VeinContext {
            noises: &noises,
            cache: &mut cache,
            base_x: 0,
            base_z: 0,
            min_y: -64,
        };
        let fast = VeinFast::build(&tree, &mut ctx, -64, 319).expect("vein shape");
        assert!(fast.toggle.is_some(), "the toggle shortcut applies");
        let (mut grids_fast, mut grids_full) = (VeinGrids::default(), VeinGrids::default());
        let (mut quick, mut walked) = (0, 0);
        for y in -64..320 {
            for z in 0..16 {
                for x in 0..16 {
                    let full = sample_block(&mut grids_full, &mut ctx, &tree, x, y, z);
                    match fast.quick(&mut grids_fast, &mut ctx, x, y, z) {
                        Some(v) => {
                            quick += 1;
                            assert_eq!(v, full, "({x}, {y}, {z})");
                        }
                        None => {
                            walked += 1;
                            // Only a positive density can need the full evaluation.
                            assert!(
                                (0..50).contains(&y) && full == 0.7,
                                "({x}, {y}, {z}) {full}"
                            );
                        }
                    }
                }
            }
        }
        assert!(quick > walked, "most blocks are decided by the shortcuts");
        assert!(
            walked > 0,
            "veins with a toggle outside the band still evaluate"
        );
    }

    #[test]
    fn the_toggle_shortcut_needs_the_vanilla_shape() {
        // An inner mask value the outer range accepts would make `value` wrong: no shortcut.
        let mut tree = vein_like_tree();
        if let DensityFunction::RangeChoice { when_in_range, .. } = &mut tree
            && let DensityFunction::RangeChoice { min_inclusive, .. } = when_in_range.as_mut()
        {
            *min_inclusive = -2.0;
        }
        assert!(ToggleReject::find(&tree).is_none());
        assert!(ToggleReject::find(&DensityFunction::Constant(1.0)).is_none());
    }
}
