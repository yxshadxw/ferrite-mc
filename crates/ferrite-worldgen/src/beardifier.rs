//! `Beardifier`: the terrain adaptation around structures (villages, outposts, ancient cities,
//! trial chambers ...), added to the final density of every block near a structure piece.
//!
//! Callers: `chunk_gen::NoiseChunkGenerator::generate_chunk_into_u16_with` (per block, after the
//! interpolated density) and `ferrite-server`'s `rust_gen.rs` (builds one per chunk from the
//! structure starts around it). No other file serves this purpose; `vanilla_loader` maps the
//! `minecraft:beardifier` density node to 0 because this is applied per block outside the router.
//! Data: pieces as `[min_x, min_y, min_z, max_x, max_y, max_z]` boxes plus junction
//! `(x, ground_y, z)` triples in, one `f32` density term out.

use std::sync::OnceLock;

/// `TerrainAdjustment`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerrainAdjustment {
    None,
    Bury,
    BeardThin,
    BeardBox,
    Encapsulate,
}

impl TerrainAdjustment {
    pub fn parse(name: &str) -> Self {
        match name.strip_prefix("minecraft:").unwrap_or(name) {
            "bury" => Self::Bury,
            "beard_thin" => Self::BeardThin,
            "beard_box" => Self::BeardBox,
            "encapsulate" => Self::Encapsulate,
            _ => Self::None,
        }
    }
}

/// `Beardifier.Rigid`.
#[derive(Clone, Copy, Debug)]
pub struct Rigid {
    pub bounds: [i32; 6],
    pub adjustment: TerrainAdjustment,
    pub ground_level_delta: i32,
}

/// One structure piece as the beardifier sees it.
#[derive(Clone, Debug)]
pub struct BeardPiece {
    pub bounds: [i32; 6],
    /// Pool-element pieces are only rigid when their projection is `rigid`; other pieces always.
    pub rigid: bool,
    pub ground_level_delta: i32,
    /// `(source_x, source_ground_y, source_z)` of each `JigsawJunction`.
    pub junctions: Vec<[i32; 3]>,
    /// A pool-element piece (its junctions count even when it is not rigid).
    pub pool_element: bool,
}

const RADIUS: i32 = 12;
const SIZE: usize = 24;

fn kernel() -> &'static [f32] {
    static KERNEL: OnceLock<Vec<f32>> = OnceLock::new();
    KERNEL.get_or_init(|| {
        let mut kernel = vec![0.0f32; SIZE * SIZE * SIZE];
        for zi in 0..SIZE {
            for xi in 0..SIZE {
                for yi in 0..SIZE {
                    let dx = f64::from(xi as i32 - RADIUS);
                    let dy = f64::from(yi as i32 - RADIUS) + 0.5;
                    let dz = f64::from(zi as i32 - RADIUS);
                    let distance_sq = dx * dx + dy * dy + dz * dz;
                    kernel[zi * SIZE * SIZE + xi * SIZE + yi] =
                        std::f64::consts::E.powf(-distance_sq / 16.0) as f32;
                }
            }
        }
        kernel
    })
}

/// `Mth.fastInvSqrt`.
#[inline]
fn fast_inv_sqrt(x: f64) -> f64 {
    let half = 0.5 * x;
    let bits = x.to_bits() as i64;
    let bits = 6_910_469_410_427_058_090_i64.wrapping_sub(bits >> 1);
    let x = f64::from_bits(bits as u64);
    x * (1.5 - half * x * x)
}

#[inline]
fn bury(dx: f32, dy: f32, dz: f32) -> f32 {
    let distance_sq = dx * dx + dy * dy + dz * dz;
    (1.0 - distance_sq.sqrt() / 6.0).max(0.0)
}

#[inline]
fn beard(k: &[f32], dx: i32, dy: i32, dz: i32, y_to_ground: i32) -> f32 {
    let (xi, yi, zi) = (dx + RADIUS, dy + RADIUS, dz + RADIUS);
    if ((xi as u32) < SIZE as u32) & ((yi as u32) < SIZE as u32) & ((zi as u32) < SIZE as u32) {
        beard_unchecked(
            k,
            dx,
            dz,
            y_to_ground,
            xi as usize,
            yi as usize,
            zi as usize,
        )
    } else {
        0.0
    }
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn beard_unchecked(
    k: &[f32],
    dx: i32,
    dz: i32,
    y_to_ground: i32,
    xi: usize,
    yi: usize,
    zi: usize,
) -> f32 {
    let dy_offset = y_to_ground as f32 + 0.5;
    let (fx, fz) = (dx as f32, dz as f32);
    let distance_sq = fx * fx + dy_offset * dy_offset + fz * fz;
    let value = -dy_offset * fast_inv_sqrt(f64::from(distance_sq / 2.0)) as f32 / 2.0;
    let idx = zi * SIZE * SIZE + xi * SIZE + yi;
    // SAFETY: `add_rigid` only calls this with dx/dz/dy in 0..12, so every index is in 0..24.
    value * unsafe { *k.get_unchecked(idx) }
}

/// Exact integer block box where `add_rigid` can return a non-zero term for this piece.
fn rigid_influence(adjustment: TerrainAdjustment, b: [i32; 6], delta: i32) -> Option<[i32; 6]> {
    let ground = b[1] + delta;
    match adjustment {
        TerrainAdjustment::None => None,
        TerrainAdjustment::Bury => Some([
            b[0] - 5,
            ground - 11,
            b[2] - 5,
            b[3] + 5,
            ground + 11,
            b[5] + 5,
        ]),
        TerrainAdjustment::BeardThin => Some([
            b[0] - 11,
            ground - 12,
            b[2] - 11,
            b[3] + 11,
            ground + 11,
            b[5] + 11,
        ]),
        TerrainAdjustment::BeardBox => Some([
            b[0] - 11,
            ground - 11,
            b[2] - 11,
            b[3] + 11,
            b[4] + 11,
            b[5] + 11,
        ]),
        TerrainAdjustment::Encapsulate => Some([
            b[0] - 11,
            b[1] - 11,
            b[2] - 11,
            b[3] + 11,
            b[4] + 11,
            b[5] + 11,
        ]),
    }
}

/// Pieces and junctions whose 12-block X/Z influence reaches one chunk column.
#[derive(Clone, Debug, Default)]
struct ColumnBeard {
    rigids: Vec<u16>,
    junctions: Vec<u16>,
}

/// The density contribution of every structure piece near one chunk.
#[derive(Clone, Debug)]
pub struct Beardifier {
    rigids: Vec<Rigid>,
    junctions: Vec<[i32; 3]>,
    /// Wide legacy box used by `affects_box`/`is_empty` so `near_beard` keeps the same cells.
    affected: Option<[i32; 6]>,
    /// Tight box around the exact influence boxes, safe for `sample` to return 0 early.
    cover: Option<[i32; 6]>,
    kernel: &'static [f32],
    /// Per-column index into `rigids`/`junctions` for the chunk `(chunk_x, chunk_z)` this
    /// beardifier was built for. Empty when there are too few items for bucketing to pay off.
    columns: Vec<ColumnBeard>,
    chunk_x: i32,
    chunk_z: i32,
}

impl Default for Beardifier {
    fn default() -> Self {
        Self {
            rigids: Vec::new(),
            junctions: Vec::new(),
            affected: None,
            cover: None,
            kernel: kernel(),
            columns: Vec::new(),
            chunk_x: 0,
            chunk_z: 0,
        }
    }
}

impl Beardifier {
    /// `Beardifier.forStructuresInChunk`: `starts` are the structures with a terrain adaptation
    /// whose start bounds touch the chunk, each with its adjustment and pieces.
    pub fn for_chunk(
        chunk_x: i32,
        chunk_z: i32,
        starts: &[(TerrainAdjustment, Vec<BeardPiece>)],
    ) -> Self {
        let (min_x, min_z) = (chunk_x * 16, chunk_z * 16);
        let mut rigids = Vec::new();
        let mut rigid_boxes: Vec<[i32; 6]> = Vec::new();
        let mut junctions = Vec::new();
        let mut any: Option<[i32; 6]> = None;
        let mut cover: Option<[i32; 6]> = None;
        let include = |any: &mut Option<[i32; 6]>, b: [i32; 6]| {
            *any = Some(match *any {
                None => b,
                Some(a) => [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[2].min(b[2]),
                    a[3].max(b[3]),
                    a[4].max(b[4]),
                    a[5].max(b[5]),
                ],
            });
        };
        for (adjustment, pieces) in starts {
            for piece in pieces {
                let b = piece.bounds;
                let close = b[0] <= min_x + 15 + RADIUS
                    && b[3] >= min_x - RADIUS
                    && b[2] <= min_z + 15 + RADIUS
                    && b[5] >= min_z - RADIUS;
                if !close {
                    continue;
                }
                let push_rigid = |rigids: &mut Vec<Rigid>,
                                  boxes: &mut Vec<[i32; 6]>,
                                  cover: &mut Option<[i32; 6]>,
                                  delta: i32| {
                    let Some(infl) = rigid_influence(*adjustment, b, delta) else {
                        return;
                    };
                    rigids.push(Rigid {
                        bounds: b,
                        adjustment: *adjustment,
                        ground_level_delta: delta,
                    });
                    boxes.push(infl);
                    include(cover, infl);
                };
                if piece.pool_element {
                    if piece.rigid {
                        push_rigid(
                            &mut rigids,
                            &mut rigid_boxes,
                            &mut cover,
                            piece.ground_level_delta,
                        );
                        // Keep the wide legacy `affected` box: `near_beard` must stay true for
                        // the same cells so the cell shortcuts produce identical blocks.
                        include(&mut any, b);
                    }
                    for j in &piece.junctions {
                        if j[0] > min_x - RADIUS
                            && j[2] > min_z - RADIUS
                            && j[0] < min_x + 15 + RADIUS
                            && j[2] < min_z + 15 + RADIUS
                        {
                            junctions.push(*j);
                            include(&mut any, [j[0], j[1], j[2], j[0], j[1], j[2]]);
                            include(
                                &mut cover,
                                [
                                    j[0] - RADIUS,
                                    j[1] - RADIUS,
                                    j[2] - RADIUS,
                                    j[0] + RADIUS - 1,
                                    j[1] + RADIUS - 1,
                                    j[2] + RADIUS - 1,
                                ],
                            );
                        }
                    }
                } else {
                    push_rigid(&mut rigids, &mut rigid_boxes, &mut cover, 0);
                    include(&mut any, b);
                }
            }
        }
        let affected = any.map(|a| {
            [
                a[0] - 24,
                a[1] - 24,
                a[2] - 24,
                a[3] + 24,
                a[4] + 24,
                a[5] + 24,
            ]
        });
        let mut columns = Vec::new();
        if rigids.len() > 2 || junctions.len() > 4 {
            columns = vec![ColumnBeard::default(); 256];
            for lz in 0..16i32 {
                for lx in 0..16i32 {
                    let x = min_x + lx;
                    let z = min_z + lz;
                    let col = &mut columns[(lz * 16 + lx) as usize];
                    for (i, b) in rigid_boxes.iter().enumerate() {
                        if x >= b[0] && x <= b[3] && z >= b[2] && z <= b[5] {
                            col.rigids.push(i as u16);
                        }
                    }
                    for (i, j) in junctions.iter().enumerate() {
                        if x >= j[0] - RADIUS
                            && x < j[0] + RADIUS
                            && z >= j[2] - RADIUS
                            && z < j[2] + RADIUS
                        {
                            col.junctions.push(i as u16);
                        }
                    }
                }
            }
        }
        Self {
            rigids,
            junctions,
            affected,
            cover,
            kernel: kernel(),
            columns,
            chunk_x,
            chunk_z,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.affected.is_none()
    }

    /// Whether the block box `[x0..=x1] x [y0..=y1] x [z0..=z1]` can receive a non-zero term.
    pub fn affects_box(&self, min: [i32; 3], max: [i32; 3]) -> bool {
        self.affected.is_some_and(|a| {
            min[0] <= a[3]
                && max[0] >= a[0]
                && min[1] <= a[4]
                && max[1] >= a[1]
                && min[2] <= a[5]
                && max[2] >= a[2]
        })
    }

    /// Whether `sample` can be non-zero for some block inside the box. Uses the tight `cover`
    /// box, unlike the legacy `affected` box kept for `affects_box`.
    pub fn covers_box(&self, min: [i32; 3], max: [i32; 3]) -> bool {
        self.cover.is_some_and(|a| {
            min[0] <= a[3]
                && max[0] >= a[0]
                && min[1] <= a[4]
                && max[1] >= a[1]
                && min[2] <= a[5]
                && max[2] >= a[2]
        })
    }

    /// `sampleValue`: the term to add to the final density at a block.
    pub fn sample(&self, x: i32, y: i32, z: i32) -> f32 {
        let Some(a) = self.cover else {
            return 0.0;
        };
        if x < a[0] || x > a[3] || y < a[1] || y > a[4] || z < a[2] || z > a[5] {
            return 0.0;
        }
        let mut noise = 0.0f32;
        let k = self.kernel;
        let lx = x - self.chunk_x * 16;
        let lz = z - self.chunk_z * 16;
        let column = if (lx as u32) < 16 && (lz as u32) < 16 {
            self.columns.get((lz as usize) * 16 + lx as usize)
        } else {
            None
        };
        if let Some(col) = column {
            for &i in &col.rigids {
                // SAFETY: indices were produced from `self.rigids` when the columns were built.
                let rigid = unsafe { self.rigids.get_unchecked(i as usize) };
                add_rigid_col(&mut noise, rigid, k, x, y, z);
            }
            for &i in &col.junctions {
                // SAFETY: indices were produced from `self.junctions` when columns were built.
                let j = unsafe { self.junctions.get_unchecked(i as usize) };
                add_junction_col(&mut noise, j, k, x, y, z);
            }
        } else {
            for rigid in &self.rigids {
                add_rigid(&mut noise, rigid, k, x, y, z);
            }
            for j in &self.junctions {
                add_junction(&mut noise, j, k, x, y, z);
            }
        }
        noise
    }
}

#[inline(always)]
fn add_rigid(noise: &mut f32, rigid: &Rigid, k: &[f32], x: i32, y: i32, z: i32) {
    let b = rigid.bounds;
    let dx = 0.max((b[0] - x).max(x - b[3]));
    let dz = 0.max((b[2] - z).max(z - b[5]));
    let ground_y = b[1] + rigid.ground_level_delta;
    let dy_to_ground = y - ground_y;
    match rigid.adjustment {
        TerrainAdjustment::None => {}
        TerrainAdjustment::Bury => {
            if dx < 6 && dz < 6 && dy_to_ground > -12 && dy_to_ground < 12 {
                *noise += bury(dx as f32, dy_to_ground as f32 / 2.0, dz as f32);
            }
        }
        TerrainAdjustment::BeardThin => {
            if dx < 12 && dz < 12 && (-12..=11).contains(&dy_to_ground) {
                // SAFETY: dx, dz and dy_to_ground are in 0..12 / -12..=11.
                *noise += beard_unchecked(
                    k,
                    dx,
                    dz,
                    dy_to_ground,
                    (dx + RADIUS) as usize,
                    (dy_to_ground + RADIUS) as usize,
                    (dz + RADIUS) as usize,
                ) * 0.8;
            }
        }
        TerrainAdjustment::BeardBox => {
            let dy = 0.max((ground_y - y).max(y - b[4]));
            if dx < 12 && dy < 12 && dz < 12 {
                // SAFETY: dx, dy and dz are in 0..12.
                *noise += beard_unchecked(
                    k,
                    dx,
                    dz,
                    dy_to_ground,
                    (dx + RADIUS) as usize,
                    (dy + RADIUS) as usize,
                    (dz + RADIUS) as usize,
                ) * 0.8;
            }
        }
        TerrainAdjustment::Encapsulate => {
            let dy = 0.max((b[1] - y).max(y - b[4]));
            if dx < 12 && dy < 12 && dz < 12 {
                *noise += bury(dx as f32 / 2.0, dy as f32 / 2.0, dz as f32 / 2.0) * 0.8;
            }
        }
    }
}

#[inline(always)]
fn add_junction(noise: &mut f32, j: &[i32; 3], k: &[f32], x: i32, y: i32, z: i32) {
    let (dx, dy, dz) = (x - j[0], y - j[1], z - j[2]);
    *noise += beard(k, dx, dy, dz, dy) * 0.4;
}

/// Column-bucketed rigid evaluation: the column was built from the adjustment's influence box,
/// so the horizontal offsets are already inside the adjustment's range and only `y` needs a
/// check. Vertical checks run before the horizontal offsets are computed.
#[inline(always)]
fn add_rigid_col(noise: &mut f32, rigid: &Rigid, k: &[f32], x: i32, y: i32, z: i32) {
    let b = rigid.bounds;
    let ground_y = b[1] + rigid.ground_level_delta;
    match rigid.adjustment {
        TerrainAdjustment::None => {}
        TerrainAdjustment::Bury => {
            let dy = y - ground_y;
            if dy > -12 && dy < 12 {
                let dx = 0.max((b[0] - x).max(x - b[3]));
                let dz = 0.max((b[2] - z).max(z - b[5]));
                *noise += bury(dx as f32, dy as f32 / 2.0, dz as f32);
            }
        }
        TerrainAdjustment::BeardThin => {
            let dy = y - ground_y;
            if (-12..=11).contains(&dy) {
                let dx = 0.max((b[0] - x).max(x - b[3]));
                let dz = 0.max((b[2] - z).max(z - b[5]));
                // SAFETY: the column's x/z range keeps dx and dz in 0..12.
                *noise += beard_unchecked(
                    k,
                    dx,
                    dz,
                    dy,
                    (dx + RADIUS) as usize,
                    (dy + RADIUS) as usize,
                    (dz + RADIUS) as usize,
                ) * 0.8;
            }
        }
        TerrainAdjustment::BeardBox => {
            let dy = 0.max((ground_y - y).max(y - b[4]));
            if dy < 12 {
                let dx = 0.max((b[0] - x).max(x - b[3]));
                let dz = 0.max((b[2] - z).max(z - b[5]));
                let dy_to_ground = y - ground_y;
                // SAFETY: the column's x/z range keeps dx and dz in 0..12; `dy < 12` is checked.
                *noise += beard_unchecked(
                    k,
                    dx,
                    dz,
                    dy_to_ground,
                    (dx + RADIUS) as usize,
                    (dy + RADIUS) as usize,
                    (dz + RADIUS) as usize,
                ) * 0.8;
            }
        }
        TerrainAdjustment::Encapsulate => {
            let dy = 0.max((b[1] - y).max(y - b[4]));
            if dy < 12 {
                let dx = 0.max((b[0] - x).max(x - b[3]));
                let dz = 0.max((b[2] - z).max(z - b[5]));
                *noise += bury(dx as f32 / 2.0, dy as f32 / 2.0, dz as f32 / 2.0) * 0.8;
            }
        }
    }
}

/// Column-bucketed junction evaluation: the column only holds junctions whose x/z influence
/// covers this block, so only the y offset needs a bounds check.
#[inline(always)]
fn add_junction_col(noise: &mut f32, j: &[i32; 3], k: &[f32], x: i32, y: i32, z: i32) {
    let dy = y - j[1];
    let yi = dy + RADIUS;
    if (yi as u32) < SIZE as u32 {
        let dx = x - j[0];
        let dz = z - j[2];
        // SAFETY: the column's x/z range and the `yi` check keep all three offsets in 0..24.
        *noise += beard_unchecked(
            k,
            dx,
            dz,
            dy,
            (dx + RADIUS) as usize,
            yi as usize,
            (dz + RADIUS) as usize,
        ) * 0.4;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(bounds: [i32; 6]) -> BeardPiece {
        BeardPiece {
            bounds,
            rigid: true,
            ground_level_delta: 1,
            junctions: Vec::new(),
            pool_element: true,
        }
    }

    #[test]
    fn no_structures_adds_nothing() {
        let beardifier = Beardifier::for_chunk(0, 0, &[]);
        assert!(beardifier.is_empty());
        assert_eq!(beardifier.sample(3, 64, 3), 0.0);
    }

    #[test]
    fn beard_thin_raises_density_below_the_ground_and_lowers_it_above() {
        let beardifier = Beardifier::for_chunk(
            0,
            0,
            &[(
                TerrainAdjustment::BeardThin,
                vec![piece([0, 64, 0, 10, 70, 10])],
            )],
        );
        // groundY = 65: below it the term is positive (fills the terrain), above it negative.
        assert!(beardifier.sample(5, 62, 5) > 0.0);
        assert!(beardifier.sample(5, 68, 5) < 0.0);
        // Far outside the 24-block inflated box nothing is added.
        assert_eq!(beardifier.sample(5, 64, 200), 0.0);
    }

    #[test]
    fn bury_and_encapsulate_fall_off_to_zero_at_six_blocks() {
        for adjustment in [TerrainAdjustment::Bury, TerrainAdjustment::Encapsulate] {
            let beardifier =
                Beardifier::for_chunk(0, 0, &[(adjustment, vec![piece([0, 0, 0, 4, 4, 4])])]);
            assert!(beardifier.sample(2, 2, 2) > 0.0);
            assert_eq!(beardifier.sample(30, 2, 2), 0.0);
        }
    }

    #[test]
    fn influence_boxes_cover_every_nonzero_sample() {
        for adjustment in [
            TerrainAdjustment::Bury,
            TerrainAdjustment::BeardThin,
            TerrainAdjustment::BeardBox,
            TerrainAdjustment::Encapsulate,
        ] {
            for delta in [-6, 0, 5] {
                let mut p = piece([2, 64, 2, 8, 68, 8]);
                p.ground_level_delta = delta;
                p.junctions = vec![[5, 65, 5], [16, 66, 16], [10, 63, 10]];
                let mut p2 = piece([-10, 60, 12, 3, 70, 18]);
                p2.ground_level_delta = -delta;
                p2.junctions = vec![[-4, 62, 15], [-20, 61, 8], [8, 64, 20]];
                let mut p3 = piece([9, 55, -12, 14, 62, -4]);
                p3.ground_level_delta = 2;
                let b = Beardifier::for_chunk(0, 0, &[(adjustment, vec![p, p2, p3])]);
                let k = b.kernel;
                for x in -24..=32 {
                    for y in 20..=110 {
                        for z in -24..=32 {
                            let mut reference = 0.0f32;
                            for rigid in &b.rigids {
                                add_rigid(&mut reference, rigid, k, x, y, z);
                            }
                            for j in &b.junctions {
                                add_junction(&mut reference, j, k, x, y, z);
                            }
                            assert_eq!(
                                b.sample(x, y, z).to_bits(),
                                reference.to_bits(),
                                "{adjustment:?} delta={delta} at {x},{y},{z}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn fast_inv_sqrt_is_close_to_the_exact_value() {
        for x in [0.5f64, 1.0, 2.0, 100.0] {
            assert!((fast_inv_sqrt(x) - 1.0 / x.sqrt()).abs() < 0.01 / x.sqrt());
        }
    }

    #[test]
    fn non_rigid_pool_pieces_only_contribute_their_junctions() {
        let mut p = piece([0, 64, 0, 10, 70, 10]);
        p.rigid = false;
        p.junctions = vec![[5, 64, 5]];
        let beardifier = Beardifier::for_chunk(0, 0, &[(TerrainAdjustment::BeardThin, vec![p])]);
        assert!(!beardifier.is_empty());
        assert!(beardifier.sample(5, 62, 5) > 0.0);
    }
}
