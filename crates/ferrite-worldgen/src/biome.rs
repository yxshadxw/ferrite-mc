//! Multi-noise biome source in 6D climate parameter space with R-tree acceleration.
//!
//! The tree is built exactly like vanilla's `Climate.RTree` (26.3): leaves of 19 or fewer
//! entries are ordered by the sum of their absolute quantised midpoints, larger nodes are split
//! along the cycling dimension with the smallest parameter-space cost, and the search keeps a
//! thread-local `lastResult` as the first candidate. The build order is observable: an exact
//! distance tie resolves to the first child in that order (or to the cached last result).

use crate::density::{DensityFunction, EvalCache, FunctionContext, NoiseMap};

/// `Climate.quantizeCoord`.
#[inline]
pub fn quantize(v: f32) -> i64 {
    (v * 10000.0) as i64
}

#[inline]
fn quantize_target(target: [f32; 6]) -> [i32; 6] {
    target.map(|v| quantize(v) as i32)
}

/// A 1D parameter range `[min, max]` in climate space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Parameter {
    pub min: f32,
    pub max: f32,
}

impl Parameter {
    #[inline]
    pub const fn point(v: f32) -> Self {
        Self { min: v, max: v }
    }

    #[inline]
    pub const fn span(min: f32, max: f32) -> Self {
        Self { min, max }
    }

    /// `Climate.Parameter.distance` on the quantised (`(long)(x * 10000.0F)`) values; `target`
    /// is already quantised.
    #[inline]
    pub fn distance(self, target: i64) -> i64 {
        let above = target - quantize(self.max);
        let below = quantize(self.min) - target;
        if above > 0 { above } else { below.max(0) }
    }

    #[inline]
    pub fn union(self, other: Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }
}

/// 6D climate parameter hypercube for a biome entry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParameterPoint {
    pub temperature: Parameter,
    pub humidity: Parameter,
    pub continentalness: Parameter,
    pub erosion: Parameter,
    pub depth: Parameter,
    pub weirdness: Parameter,
    pub offset: f32,
}

impl ParameterPoint {
    /// Squared Euclidean distance from `target` to this hypercube, including `offset^2`.
    #[inline]
    pub fn fitness(&self, target: [i64; 6]) -> i64 {
        let d0 = self.temperature.distance(target[0]);
        let d1 = self.humidity.distance(target[1]);
        let d2 = self.continentalness.distance(target[2]);
        let d3 = self.erosion.distance(target[3]);
        let d4 = self.depth.distance(target[4]);
        let d5 = self.weirdness.distance(target[5]);
        d0 * d0 + d1 * d1 + d2 * d2 + d3 * d3 + d4 * d4 + d5 * d5 + quantize(self.offset).pow(2)
    }

    #[inline]
    fn as_array(&self) -> [Parameter; 7] {
        [
            self.temperature,
            self.humidity,
            self.continentalness,
            self.erosion,
            self.depth,
            self.weirdness,
            Parameter::point(self.offset),
        ]
    }
}

/// Climate sampler evaluating the 6 climate density functions.
#[derive(Debug, Clone)]
pub struct ClimateSampler {
    pub temperature: DensityFunction,
    pub humidity: DensityFunction,
    pub continentalness: DensityFunction,
    pub erosion: DensityFunction,
    pub depth: DensityFunction,
    pub weirdness: DensityFunction,
}

impl ClimateSampler {
    /// Pre-binds noise pointers on all 6 climate density functions.
    pub fn bind_noises(&mut self, noises: &NoiseMap) {
        self.temperature.bind_noises(noises);
        self.humidity.bind_noises(noises);
        self.continentalness.bind_noises(noises);
        self.erosion.bind_noises(noises);
        self.depth.bind_noises(noises);
        self.weirdness.bind_noises(noises);
    }

    /// Returns `true` if any climate density function depends on `ctx.y`.
    pub fn depends_on_y(&self) -> bool {
        self.temperature.depends_on_y()
            || self.humidity.depends_on_y()
            || self.continentalness.depends_on_y()
            || self.erosion.depends_on_y()
            || self.depth.depends_on_y()
            || self.weirdness.depends_on_y()
    }

    pub fn sample(&self, ctx: FunctionContext, noises: &NoiseMap) -> [f32; 6] {
        [
            self.temperature.compute(ctx, noises) as f32,
            self.humidity.compute(ctx, noises) as f32,
            self.continentalness.compute(ctx, noises) as f32,
            self.erosion.compute(ctx, noises) as f32,
            self.depth.compute(ctx, noises) as f32,
            self.weirdness.compute(ctx, noises) as f32,
        ]
    }

    pub fn sample_cached(
        &self,
        ctx: FunctionContext,
        noises: &NoiseMap,
        cache: &mut EvalCache,
    ) -> [f32; 6] {
        [
            self.temperature.compute_cached(ctx, noises, cache) as f32,
            self.humidity.compute_cached(ctx, noises, cache) as f32,
            self.continentalness.compute_cached(ctx, noises, cache) as f32,
            self.erosion.compute_cached(ctx, noises, cache) as f32,
            self.depth.compute_cached(ctx, noises, cache) as f32,
            self.weirdness.compute_cached(ctx, noises, cache) as f32,
        ]
    }

    /// Evaluates the five 2D climate channels (`temperature`, `humidity`, `continentalness`,
    /// `erosion`, `weirdness`) once per `(x, z)` column so vertical slices only need to update `depth`.
    pub fn sample_2d_channels_cached(
        &self,
        ctx: FunctionContext,
        noises: &NoiseMap,
        cache: &mut EvalCache,
    ) -> [f32; 6] {
        [
            self.temperature.compute_cached(ctx, noises, cache) as f32,
            self.humidity.compute_cached(ctx, noises, cache) as f32,
            self.continentalness.compute_cached(ctx, noises, cache) as f32,
            self.erosion.compute_cached(ctx, noises, cache) as f32,
            0.0,
            self.weirdness.compute_cached(ctx, noises, cache) as f32,
        ]
    }

    /// Evaluates up to 16 `(x, z)` columns at fixed `y` in one batched SIMD pass per channel.
    pub fn sample_batch_2d_cached_16(
        &self,
        xs: &[i32; 16],
        y: i32,
        zs: &[i32; 16],
        noises: &NoiseMap,
        cache: &mut EvalCache,
        include_depth: bool,
    ) -> [[f32; 6]; 16] {
        let mut out = [[0.0f32; 6]; 16];
        self.sample_batch_2d_cached_n(xs, y, zs, noises, cache, include_depth, &mut out);
        out
    }

    /// Evaluates up to 32 `(x, z)` columns at fixed `y` in batched SIMD passes (one per
    /// channel). Bit-identical to calling [`Self::sample_2d_channels_cached`] per column.
    #[allow(clippy::too_many_arguments)]
    pub fn sample_batch_2d_cached_n(
        &self,
        xs: &[i32],
        y: i32,
        zs: &[i32],
        noises: &NoiseMap,
        cache: &mut EvalCache,
        include_depth: bool,
        out: &mut [[f32; 6]],
    ) {
        let len = xs.len();
        debug_assert_eq!(len, zs.len());
        debug_assert_eq!(len, out.len());
        debug_assert!(len <= 32);
        if len == 0 {
            return;
        }
        let mut t = [0.0f64; 32];
        let mut h = [0.0f64; 32];
        let mut c = [0.0f64; 32];
        let mut e = [0.0f64; 32];
        let mut d = [0.0f64; 32];
        let mut w = [0.0f64; 32];
        self.temperature
            .compute_batch_xz(xs, y, zs, noises, cache, &mut t[..len]);
        self.humidity
            .compute_batch_xz(xs, y, zs, noises, cache, &mut h[..len]);
        self.continentalness
            .compute_batch_xz(xs, y, zs, noises, cache, &mut c[..len]);
        self.erosion
            .compute_batch_xz(xs, y, zs, noises, cache, &mut e[..len]);
        if include_depth {
            self.depth
                .compute_batch_xz(xs, y, zs, noises, cache, &mut d[..len]);
        }
        self.weirdness
            .compute_batch_xz(xs, y, zs, noises, cache, &mut w[..len]);
        for i in 0..len {
            out[i] = [
                t[i] as f32,
                h[i] as f32,
                c[i] as f32,
                e[i] as f32,
                d[i] as f32,
                w[i] as f32,
            ];
        }
    }

    /// Evaluates `depth` at `ctx` and combines it with precomputed 2D channels.
    #[inline]
    pub fn sample_depth_with_2d(
        &self,
        ctx: FunctionContext,
        noises: &NoiseMap,
        cache: &mut EvalCache,
        mut base_2d: [f32; 6],
    ) -> [f32; 6] {
        base_2d[4] = self.depth.compute_cached(ctx, noises, cache) as f32;
        base_2d
    }

    /// Returns `true` when any channel other than `depth` depends on `Y`.
    pub fn horizontal_channels_depend_on_y(&self) -> bool {
        self.temperature.depends_on_y()
            || self.humidity.depends_on_y()
            || self.continentalness.depends_on_y()
            || self.erosion.depends_on_y()
            || self.weirdness.depends_on_y()
    }
}

/// Pre-quantised 6D climate bounding box (plus pre-squared 7th `offset` distance term).
/// Storing quantised `i64` bounds avoids 14 `f32 -> i64` conversions on every R-tree node visit.
#[derive(Debug, Clone, Copy)]
struct QBox {
    min: [i32; 6],
    max: [i32; 6],
    offset_dist_sq: i64,
}

impl QBox {
    #[inline]
    fn from_bounds(b: &[Parameter; 7]) -> Self {
        let d6 = b[6].distance(0);
        Self {
            min: [
                quantize(b[0].min) as i32,
                quantize(b[1].min) as i32,
                quantize(b[2].min) as i32,
                quantize(b[3].min) as i32,
                quantize(b[4].min) as i32,
                quantize(b[5].min) as i32,
            ],
            max: [
                quantize(b[0].max) as i32,
                quantize(b[1].max) as i32,
                quantize(b[2].max) as i32,
                quantize(b[3].max) as i32,
                quantize(b[4].max) as i32,
                quantize(b[5].max) as i32,
            ],
            offset_dist_sq: d6 * d6,
        }
    }

    #[inline]
    fn from_point(p: &ParameterPoint) -> Self {
        let off = quantize(p.offset);
        Self {
            min: [
                quantize(p.temperature.min) as i32,
                quantize(p.humidity.min) as i32,
                quantize(p.continentalness.min) as i32,
                quantize(p.erosion.min) as i32,
                quantize(p.depth.min) as i32,
                quantize(p.weirdness.min) as i32,
            ],
            max: [
                quantize(p.temperature.max) as i32,
                quantize(p.humidity.max) as i32,
                quantize(p.continentalness.max) as i32,
                quantize(p.erosion.max) as i32,
                quantize(p.depth.max) as i32,
                quantize(p.weirdness.max) as i32,
            ],
            offset_dist_sq: off * off,
        }
    }

    #[inline(always)]
    fn dist_sq(&self, target: [i32; 6]) -> i64 {
        let d0 = axis_dist(self.min[0], self.max[0], target[0]);
        let d1 = axis_dist(self.min[1], self.max[1], target[1]);
        let d2 = axis_dist(self.min[2], self.max[2], target[2]);
        let d3 = axis_dist(self.min[3], self.max[3], target[3]);
        let d4 = axis_dist(self.min[4], self.max[4], target[4]);
        let d5 = axis_dist(self.min[5], self.max[5], target[5]);
        d0 * d0 + d1 * d1 + d2 * d2 + d3 * d3 + d4 * d4 + d5 * d5 + self.offset_dist_sq
    }

    /// Like [`Self::dist_sq`], but stops as soon as the partial sum reaches `limit`. Returns a
    /// value `>= limit` when the box cannot beat it, otherwise the exact squared distance.
    #[inline(always)]
    fn dist_sq_limited(&self, target: [i32; 6], limit: i64) -> i64 {
        let mut sum = self.offset_dist_sq;
        if sum >= limit {
            return sum;
        }
        let d = axis_dist(self.min[0], self.max[0], target[0]);
        sum += d * d;
        if sum >= limit {
            return sum;
        }
        let d = axis_dist(self.min[1], self.max[1], target[1]);
        sum += d * d;
        if sum >= limit {
            return sum;
        }
        let d = axis_dist(self.min[2], self.max[2], target[2]);
        sum += d * d;
        if sum >= limit {
            return sum;
        }
        let d = axis_dist(self.min[3], self.max[3], target[3]);
        sum += d * d;
        if sum >= limit {
            return sum;
        }
        let d = axis_dist(self.min[5], self.max[5], target[5]);
        sum += d * d;
        if sum >= limit {
            return sum;
        }
        let d = axis_dist(self.min[4], self.max[4], target[4]);
        sum + d * d
    }
}

#[inline(always)]
fn axis_dist(min: i32, max: i32, target: i32) -> i64 {
    i64::from((target - max).max(min - target).max(0))
}

#[derive(Debug, Clone, Copy)]
struct QLeaf {
    qbox: QBox,
    id: u32,
    is_zero_depth: bool,
}

/// Search state: `leaf` is the winning leaf's index in `FlatRTree::leaves` (if a new winner was
/// found in this search), kept small so recursive calls do not copy a whole `QLeaf`.
#[derive(Clone, Copy)]
struct RTreeBest {
    id: u32,
    dist: i64,
    is_zero: bool,
    leaf: Option<u32>,
}

#[derive(Debug, Clone, Copy)]
struct FlatNode {
    bounds: QBox,
    start: u32,
    len: u16,
    is_leaf: bool,
}

/// Contiguous flat R-tree with pre-quantised integer bounds.
#[derive(Debug, Clone)]
struct FlatRTree {
    nodes: Vec<FlatNode>,
    leaves: Vec<QLeaf>,
}

impl FlatRTree {
    fn from_node(root: &RTreeNode) -> Self {
        let mut tree = Self {
            nodes: Vec::new(),
            leaves: Vec::new(),
        };
        tree.flatten(root);
        tree
    }

    fn flatten(&mut self, node: &RTreeNode) -> usize {
        let idx = self.nodes.len();
        self.nodes.push(FlatNode {
            bounds: QBox::from_bounds(node.bounds()),
            start: 0,
            len: 0,
            is_leaf: false,
        });
        match node {
            RTreeNode::Leaf { entries, .. } => {
                let start = self.leaves.len() as u32;
                for &(point, id) in entries {
                    self.leaves.push(QLeaf {
                        qbox: QBox::from_point(&point),
                        id,
                        is_zero_depth: point.depth.min == 0.0 && point.depth.max == 0.0,
                    });
                }
                self.nodes[idx].start = start;
                self.nodes[idx].len = entries.len() as u16;
                self.nodes[idx].is_leaf = true;
            }
            RTreeNode::Branch { children, .. } => {
                // Allocate all direct children contiguously so branch iteration is a flat slice.
                let start = self.nodes.len();
                self.nodes[idx].start = start as u32;
                self.nodes[idx].len = children.len() as u16;
                self.nodes[idx].is_leaf = false;
                for child in children {
                    self.nodes.push(FlatNode {
                        bounds: QBox::from_bounds(child.bounds()),
                        start: 0,
                        len: 0,
                        is_leaf: false,
                    });
                }
                for (i, child) in children.iter().enumerate() {
                    self.populate_existing(start + i, child);
                }
            }
        }
        idx
    }

    fn populate_existing(&mut self, idx: usize, node: &RTreeNode) {
        match node {
            RTreeNode::Leaf { entries, .. } => {
                let start = self.leaves.len() as u32;
                for &(point, id) in entries {
                    self.leaves.push(QLeaf {
                        qbox: QBox::from_point(&point),
                        id,
                        is_zero_depth: point.depth.min == 0.0 && point.depth.max == 0.0,
                    });
                }
                self.nodes[idx].start = start;
                self.nodes[idx].len = entries.len() as u16;
                self.nodes[idx].is_leaf = true;
            }
            RTreeNode::Branch { children, .. } => {
                let start = self.nodes.len();
                self.nodes[idx].start = start as u32;
                self.nodes[idx].len = children.len() as u16;
                self.nodes[idx].is_leaf = false;
                for child in children {
                    self.nodes.push(FlatNode {
                        bounds: QBox::from_bounds(child.bounds()),
                        start: 0,
                        len: 0,
                        is_leaf: false,
                    });
                }
                for (i, child) in children.iter().enumerate() {
                    self.populate_existing(start + i, child);
                }
            }
        }
    }

    /// `Climate.RTree.Node.search`: a node descends only into children strictly closer than the
    /// current best, so an equal-distance tie keeps the earlier leaf (or the seeded `lastResult`).
    #[inline]
    fn search(&self, target: [i32; 6], best: &mut RTreeBest) {
        if self.nodes.is_empty() || best.dist == 0 {
            return;
        }
        if self.nodes[0].bounds.dist_sq_limited(target, best.dist) >= best.dist {
            return;
        }
        self.search_node(0, target, best);
    }

    /// Visits `idx` whose bounds are already known to beat `best.dist`, so pruned children do
    /// not pay a recursive call and stack frame just to fail the same check.
    fn search_node(&self, idx: usize, target: [i32; 6], best: &mut RTreeBest) {
        let node = &self.nodes[idx];
        let start = node.start as usize;
        let end = start + node.len as usize;
        if node.is_leaf {
            for (i, leaf) in self.leaves[start..end].iter().enumerate() {
                let d = leaf.qbox.dist_sq_limited(target, best.dist);
                if d < best.dist {
                    best.id = leaf.id;
                    best.dist = d;
                    best.is_zero = leaf.is_zero_depth;
                    best.leaf = Some((start + i) as u32);
                    if d == 0 {
                        return;
                    }
                }
            }
        } else {
            for child_idx in start..end {
                let child = &self.nodes[child_idx];
                if child.bounds.dist_sq_limited(target, best.dist) >= best.dist {
                    continue;
                }
                self.search_node(child_idx, target, best);
                if best.dist == 0 {
                    return;
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum RTreeNode {
    Leaf {
        bounds: [Parameter; 7],
        entries: Vec<(ParameterPoint, u32)>,
    },
    Branch {
        bounds: [Parameter; 7],
        children: Vec<RTreeNode>,
    },
}

impl RTreeNode {
    fn bounds(&self) -> &[Parameter; 7] {
        match self {
            RTreeNode::Leaf { bounds, .. } => bounds,
            RTreeNode::Branch { bounds, .. } => bounds,
        }
    }
}

fn union_bounds(items: &[[Parameter; 7]]) -> [Parameter; 7] {
    let mut acc = items[0];
    for b in &items[1..] {
        for i in 0..7 {
            acc[i] = acc[i].union(b[i]);
        }
    }
    acc
}

/// `Climate.ParameterList`'s default `maxChildren` (vanilla `Climate.RTree.create`).
const RTREE_MAX_CHILDREN: usize = 19;
/// `Climate.ParameterPoint.parameterSpace().size()`.
const RTREE_DIMS: usize = 7;

/// `Climate.Parameter`'s quantised midpoint, `(min + max) / 2L` (Java truncates toward zero).
#[inline]
fn midpoint(p: Parameter) -> i64 {
    (quantize(p.min) + quantize(p.max)) / 2
}

/// `Climate.RTree.cost`: the total span of a node's parameter space.
fn parameter_space_cost(bounds: &[Parameter; 7]) -> i64 {
    bounds
        .iter()
        .map(|p| (quantize(p.max) - quantize(p.min)).abs())
        .sum()
}

/// `Climate.RTree.sort`: order nodes by `dim`, then the remaining dimensions cyclically.
/// `abs` selects the variant that compares `abs(midpoint)`, used for the final bucket order.
fn sort_cyclic(nodes: &mut [RTreeNode], dims: usize, dim: usize, abs: bool) {
    nodes.sort_by(|a, b| {
        for i in 0..dims {
            let d = (dim + i) % dims;
            let ka = midpoint(a.bounds()[d]);
            let kb = midpoint(b.bounds()[d]);
            let (ka, kb) = if abs { (ka.abs(), kb.abs()) } else { (ka, kb) };
            match ka.cmp(&kb) {
                std::cmp::Ordering::Equal => {}
                ord => return ord,
            }
        }
        std::cmp::Ordering::Equal
    });
}

/// `Climate.RTree.SubTree`: the union of the children's parameter spaces.
fn subtree(children: Vec<RTreeNode>) -> RTreeNode {
    let boxes: Vec<[Parameter; 7]> = children.iter().map(|child| *child.bounds()).collect();
    RTreeNode::Branch {
        bounds: union_bounds(&boxes),
        children,
    }
}

/// Only the winning split needs owned children. Sort references to the leaves,
/// keeping the quantised keys out of the comparator.
struct BuildLeaf {
    point: ParameterPoint,
    id: u32,
    keys: [i64; RTREE_DIMS],
}

fn build_node(nodes: &mut [&BuildLeaf]) -> RTreeNode {
    if nodes.len() <= RTREE_MAX_CHILDREN {
        nodes.sort_by_key(|leaf| leaf.keys.iter().map(|v| v.abs()).sum::<i64>());
        let mut children: Vec<_> = nodes
            .iter()
            .map(|leaf| RTreeNode::Leaf {
                bounds: leaf.point.as_array(),
                entries: vec![(leaf.point, leaf.id)],
            })
            .collect();
        return if children.len() == 1 {
            children.pop().unwrap()
        } else {
            subtree(children)
        };
    }

    // Start with the last cyclic order. A stable sort by the preceding
    // dimension moves just that key to the front, retaining all tie breaks.
    let last = RTREE_DIMS - 1;
    nodes.sort_by(|a, b| {
        a.keys[last]
            .cmp(&b.keys[last])
            .then_with(|| a.keys.cmp(&b.keys))
    });
    let max = RTREE_MAX_CHILDREN as f64;
    let size = max.powf(((nodes.len() as f64 - 0.01).ln() / max.ln()).floor()) as usize;
    let mut best_cost = i64::MAX;
    let mut best_dim = last;
    let mut best = Vec::with_capacity(nodes.len());
    for dim in (0..RTREE_DIMS).rev() {
        if dim != last {
            nodes.sort_by_key(|leaf| leaf.keys[dim]);
        }
        let cost = nodes
            .chunks(size)
            .map(|bucket| {
                let mut bounds = bucket[0].point.as_array();
                for leaf in &bucket[1..] {
                    for (p, other) in bounds.iter_mut().zip(leaf.point.as_array()) {
                        *p = p.union(other);
                    }
                }
                parameter_space_cost(&bounds)
            })
            .sum::<i64>();
        // The original ascending scan keeps the lowest dimension on a tie.
        if cost <= best_cost {
            best_cost = cost;
            best_dim = dim;
            best.clear();
            best.extend_from_slice(nodes);
        }
    }
    let mut children: Vec<_> = best.chunks_mut(size).map(build_node).collect();
    sort_cyclic(&mut children, RTREE_DIMS, best_dim, true);
    subtree(children)
}

fn build_rtree(entries: Vec<(ParameterPoint, u32)>) -> Option<RTreeNode> {
    if entries.is_empty() {
        return None;
    }
    let leaves: Vec<_> = entries
        .into_iter()
        .map(|(point, id)| BuildLeaf {
            keys: point.as_array().map(midpoint),
            point,
            id,
        })
        .collect();
    Some(build_node(&mut leaves.iter().collect::<Vec<_>>()))
}

/// Horizontal identity of a parameter box (all channels except depth), used to match the
/// depth-1 surface copies against the depth-0 entries when the fast cave query is available.
fn surface_key(bounds: &[Parameter; 7], id: u32) -> ([i32; 5], [i32; 5], i64, u32) {
    let q = QBox::from_bounds(bounds);
    (
        [q.min[0], q.min[1], q.min[2], q.min[3], q.min[5]],
        [q.max[0], q.max[1], q.max[2], q.max[3], q.max[5]],
        q.offset_dist_sq,
        id,
    )
}

/// Nearest-neighbor biome lookup in 6D climate space.
#[derive(Debug, Clone)]
pub struct MultiNoiseBiomeSource {
    pub entries: Vec<(ParameterPoint, u32)>,
    tree: Option<Box<FlatRTree>>,
    zero_depth_tree: Option<Box<FlatRTree>>,
    non_zero_depth_tree: Option<Box<FlatRTree>>,
    zero_depth_invariant: bool,
    /// When every depth-1 non-zero entry is an exact horizontal copy of a depth-0 entry (same
    /// biome, bounds and offset), the vertical column query only has to compare those surface
    /// boxes (whose best distance is the column's `zero_dist + (d - 1)^2`) against the remaining
    /// few non-surface entries (cave biomes) instead of searching the full non-zero R-tree.
    fast_caves: Option<Vec<(QBox, u32)>>,
}

impl MultiNoiseBiomeSource {
    pub fn new(entries: Vec<(ParameterPoint, u32)>) -> Self {
        let zero_depth_invariant = !entries.is_empty()
            && entries
                .iter()
                .all(|(p, _)| (p.depth.min == 0.0 && p.depth.max == 0.0) || p.depth.min > 0.0);
        let (zero_depth_tree, non_zero_depth_tree, fast_caves) = if zero_depth_invariant {
            let zero_entries: Vec<_> = entries
                .iter()
                .copied()
                .filter(|(p, _)| p.depth.min == 0.0 && p.depth.max == 0.0)
                .collect();
            let non_zero_entries: Vec<_> = entries
                .iter()
                .copied()
                .filter(|(p, _)| p.depth.min > 0.0)
                .collect();
            let mut zero_keys: Vec<_> = zero_entries
                .iter()
                .map(|(p, id)| surface_key(&p.as_array(), *id))
                .collect();
            let mut surface_keys = Vec::new();
            let mut caves = Vec::new();
            for (p, id) in &non_zero_entries {
                if p.depth.min == 1.0 && p.depth.max == 1.0 {
                    surface_keys.push(surface_key(&p.as_array(), *id));
                } else {
                    caves.push((QBox::from_point(p), *id));
                }
            }
            zero_keys.sort_unstable();
            surface_keys.sort_unstable();
            let fast = (!zero_keys.is_empty() && zero_keys == surface_keys).then_some(caves);
            (
                build_rtree(zero_entries).map(|n| Box::new(FlatRTree::from_node(&n))),
                if fast.is_some() {
                    None
                } else {
                    build_rtree(non_zero_entries).map(|n| Box::new(FlatRTree::from_node(&n)))
                },
                fast,
            )
        } else {
            (None, None, None)
        };
        let tree = build_rtree(entries.clone()).map(|n| Box::new(FlatRTree::from_node(&n)));
        Self {
            entries,
            tree,
            zero_depth_tree,
            non_zero_depth_tree,
            zero_depth_invariant,
            fast_caves,
        }
    }

    pub fn find_biome(&self, target: [f32; 6]) -> u32 {
        self.find_biome_with_zero_depth_flag(target).0
    }

    /// Evaluates the closest `depth == [0.0, 0.0]` surface biome for a 2D column `base_2d`
    /// (with `base_2d[4] == 0.0`), returning `Some((biome_id, dist_sq_5d))` (in quantised
    /// units) when `zero_depth_invariant` holds.
    ///
    /// Because every `depth == [0.0, 0.0]` biome's 6D squared fitness at any depth `d` is
    /// `dist_sq_5d + d * d`, this single column lookup determines the best surface biome across
    /// all 64 vertical biome cells in the column; vertical queries only need to test the tiny
    /// [`Self::non_zero_depth_tree`] (cave biomes).
    #[inline]
    pub fn find_zero_depth_column_biome(&self, mut base_2d: [f32; 6]) -> Option<(u32, i64)> {
        if !self.zero_depth_invariant {
            return None;
        }
        base_2d[4] = 0.0;
        let tree = self.zero_depth_tree.as_ref()?;
        let q = quantize_target(base_2d);
        let key = std::ptr::from_ref(tree.as_ref()) as usize;
        let mut best = last_rtree_hint(key, q, true);
        tree.search(q, &mut best);
        if let Some(leaf) = best.leaf {
            store_rtree_hint(key, tree.leaves[leaf as usize]);
        }
        Some((best.id, best.dist))
    }

    /// Given the precomputed best `depth == [0.0, 0.0]` surface biome `(zero_biome, zero_dist_sq_5d)`
    /// for a column, returns the winning biome at `target` by checking only the non-zero-depth
    /// entries when `target[4] > 0.0` (see [`Self::fast_caves`] for the column fast path).
    #[inline]
    pub fn find_biome_with_column_zero_depth(
        &self,
        target: [f32; 6],
        zero_biome: u32,
        zero_dist_sq_5d: i64,
    ) -> u32 {
        let q = quantize_target(target);
        let d = i64::from(q[4]);
        if target[4] <= 0.0 {
            return zero_biome;
        }
        if let Some(caves) = &self.fast_caves {
            let mut best_dist = zero_dist_sq_5d + d * d;
            let mut best_id = zero_biome;
            // The depth-1 copies share the zero-depth best horizontal box, so they improve the
            // seed from `d^2` to `(d - 1)^2` when `d > 0.5`, without changing the biome.
            if d > 5000 {
                let dd = d - 10000;
                let surface = zero_dist_sq_5d + dd * dd;
                if surface < best_dist {
                    best_dist = surface;
                }
            }
            for &(ref box_, id) in caves {
                let dist = box_.dist_sq(q);
                if dist < best_dist {
                    best_dist = dist;
                    best_id = id;
                }
            }
            return best_id;
        }
        let Some(cave_tree) = &self.non_zero_depth_tree else {
            return zero_biome;
        };
        let mut best = RTreeBest {
            id: zero_biome,
            dist: zero_dist_sq_5d + d * d,
            is_zero: true,
            leaf: None,
        };
        cave_tree.search(q, &mut best);
        best.id
    }

    /// Whether another entry may be exactly as close as the one a column cell got. Vanilla then
    /// keeps the entry of the lookup before (`Climate.RTree.lastResult`), which the column queries
    /// do not know: such a chunk has to be filled with [`Self::find_biome_after`].
    pub fn may_tie(&self, target: [f32; 6], zero_biome: u32, zero_dist_sq_5d: i64) -> bool {
        let Some(caves) = &self.fast_caves else {
            return false;
        };
        let q = quantize_target(target);
        let d = i64::from(q[4]);
        if d <= 0 {
            return false;
        }
        let surface = zero_dist_sq_5d + (d * d).min((d - 10_000) * (d - 10_000));
        let (mut best, mut tied) = (surface, false);
        let mut best_id = zero_biome;
        for (cave, id) in caves {
            let dist = cave.dist_sq(q);
            if dist < best {
                (best, best_id, tied) = (dist, *id, false);
            } else if dist == best && *id != best_id {
                tied = true;
            }
        }
        tied
    }

    /// Whether the column's climate lies on the edge of the surface entry it got, which the
    /// neighbouring entry shares, or is as close to another entry.
    pub fn on_surface_edge(&self, mut base_2d: [f32; 6]) -> bool {
        let Some(tree) = &self.zero_depth_tree else {
            return false;
        };
        base_2d[4] = 0.0;
        let q = quantize_target(base_2d);
        if self.fast_caves.is_none() {
            // The points of the Nether have no edges: it is halfway between two of them.
            let mut nearest = [i64::MAX; 2];
            for (point, _) in &self.entries {
                let distance = point.fitness(q.map(i64::from));
                if distance < nearest[1] {
                    nearest[1] = distance.max(nearest[0]);
                    nearest[0] = distance.min(nearest[0]);
                }
            }
            return nearest[0] == nearest[1];
        }
        let key = std::ptr::from_ref(tree.as_ref()) as usize;
        let mut best = last_rtree_hint(key, q, true);
        let hint = RTREE_LAST.with(std::cell::Cell::get);
        tree.search(q, &mut best);
        let leaf = match (best.leaf, hint) {
            (Some(leaf), _) => tree.leaves[leaf as usize],
            (None, Some((_, leaf))) => leaf,
            (None, None) => return false,
        };
        [0, 1, 2, 3, 5]
            .into_iter()
            .any(|i| q[i] == leaf.qbox.min[i] || q[i] == leaf.qbox.max[i])
    }

    /// `Climate.RTree.search` with an explicit `lastResult`, which it updates. `None` stands for
    /// the state before the first search.
    pub fn find_biome_after(&self, target: [f32; 6], last: &mut Option<u32>) -> Option<u32> {
        let tree = self.tree.as_ref()?;
        let q = quantize_target(target);
        let hint = last.map(|leaf| tree.leaves[leaf as usize]);
        let mut best = RTreeBest {
            id: hint.map_or(0, |leaf| leaf.id),
            dist: hint.map_or(i64::MAX, |leaf| leaf.qbox.dist_sq(q)),
            is_zero: false,
            leaf: *last,
        };
        tree.search(q, &mut best);
        *last = best.leaf;
        Some(best.id)
    }

    /// Evaluates the winning biome at `target` and returns `(biome_id, holds_for_all_non_positive_depth)`.
    /// When `target[4] == 0.0` and the second element is `true`, any query with the same 5 horizontal
    /// climate channels and `depth <= 0.0` is mathematically guaranteed to return `biome_id`.
    #[inline]
    pub fn find_biome_with_zero_depth_flag(&self, target: [f32; 6]) -> (u32, bool) {
        let q = quantize_target(target);
        if let Some(tree) = &self.tree {
            let key = std::ptr::from_ref(tree.as_ref()) as usize;
            let mut best = last_rtree_hint(key, q, false);
            tree.search(q, &mut best);
            if let Some(leaf) = best.leaf {
                store_rtree_hint(key, tree.leaves[leaf as usize]);
            }
            return (best.id, self.zero_depth_invariant && best.is_zero);
        }
        let mut best_id = 0u32;
        let mut best_dist = i64::MAX;
        let mut best_zero = false;
        let q64 = q.map(i64::from);
        for &(point, biome_id) in &self.entries {
            let d = point.fitness(q64);
            if d < best_dist {
                best_dist = d;
                best_id = biome_id;
                best_zero = point.depth.min == 0.0 && point.depth.max == 0.0;
            }
        }
        (best_id, self.zero_depth_invariant && best_zero)
    }
}

thread_local! {
    /// Vanilla `Climate.RTree.lastResult`: thread-local hint used to seed each nearest-neighbor
    /// search so exact distance ties keep the previous winning leaf.
    static RTREE_LAST: std::cell::Cell<Option<(usize, QLeaf)>> =
        const { std::cell::Cell::new(None) };
}

#[inline]
fn last_rtree_hint(key: usize, target: [i32; 6], default_zero: bool) -> RTreeBest {
    if let Some((k, leaf)) = RTREE_LAST.with(std::cell::Cell::get)
        && k == key
    {
        return RTreeBest {
            id: leaf.id,
            dist: leaf.qbox.dist_sq(target),
            is_zero: leaf.is_zero_depth,
            leaf: None,
        };
    }
    RTreeBest {
        id: 0,
        dist: i64::MAX,
        is_zero: default_zero,
        leaf: None,
    }
}

#[inline]
fn store_rtree_hint(key: usize, leaf: QLeaf) {
    RTREE_LAST.with(|c| c.set(Some((key, leaf))));
}

/// Vanilla End biome selection (`TheEndBiomeSource` thresholds on `erosion` / `end/islands`).
#[derive(Debug, Clone, Copy)]
pub struct EndBiomeSource {
    pub the_end: u32,
    pub highlands: u32,
    pub midlands: u32,
    pub islands: u32,
    pub barrens: u32,
}

impl EndBiomeSource {
    #[inline]
    pub fn find_biome(&self, block_x: i32, block_z: i32, erosion: f32) -> u32 {
        if self.is_central_island(block_x, block_z) {
            self.the_end
        } else if erosion > 0.25 {
            self.highlands
        } else if erosion >= -0.0625 {
            self.midlands
        } else if erosion < -0.21875 {
            self.islands
        } else {
            self.barrens
        }
    }

    /// `TheEndBiomeSource`: chunk coordinates within 64 chunks of the origin are the main island.
    #[inline]
    pub fn is_central_island(&self, block_x: i32, block_z: i32) -> bool {
        let chunk_x = i64::from(block_x >> 4);
        let chunk_z = i64::from(block_z >> 4);
        chunk_x * chunk_x + chunk_z * chunk_z <= 4096
    }

    /// The block position `TheEndBiomeSource` samples the erosion (height) at: the chunk's
    /// `(chunk * 2 + 1) * 8` weird coordinates.
    #[inline]
    pub fn erosion_sample_xz(block_x: i32, block_z: i32) -> (i32, i32) {
        (((block_x >> 4) * 2 + 1) * 8, ((block_z >> 4) * 2 + 1) * 8)
    }
}

/// [PATCH NOTE: AVX2-BIOME-6D] Computes 6D climate squared distance between `target` and
/// parameter range `[min[i], max[i]]` using runtime-dispatched AVX2 `__m256` (8-lane f32).
#[inline]
pub fn climate_dist_sq_6d(target: [f32; 6], mins: [f32; 6], maxs: [f32; 6]) -> f32 {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        if std::arch::is_x86_feature_detected!("avx2") {
            return unsafe { climate_dist_sq_6d_avx2(target, mins, maxs) };
        }
    }
    let mut sum = 0.0f32;
    for i in 0..6 {
        let d = if target[i] < mins[i] {
            mins[i] - target[i]
        } else if target[i] > maxs[i] {
            target[i] - maxs[i]
        } else {
            0.0
        };
        sum += d * d;
    }
    sum
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "avx2")]
unsafe fn climate_dist_sq_6d_avx2(target: [f32; 6], mins: [f32; 6], maxs: [f32; 6]) -> f32 {
    #[cfg(target_arch = "x86")]
    use std::arch::x86::*;
    #[cfg(target_arch = "x86_64")]
    use std::arch::x86_64::*;

    let t = _mm256_set_ps(
        0.0, 0.0, target[5], target[4], target[3], target[2], target[1], target[0],
    );
    let lo = _mm256_set_ps(
        0.0, 0.0, mins[5], mins[4], mins[3], mins[2], mins[1], mins[0],
    );
    let hi = _mm256_set_ps(
        0.0, 0.0, maxs[5], maxs[4], maxs[3], maxs[2], maxs[1], maxs[0],
    );
    let zero = _mm256_setzero_ps();
    let d_lo = _mm256_max_ps(_mm256_sub_ps(lo, t), zero);
    let d_hi = _mm256_max_ps(_mm256_sub_ps(t, hi), zero);
    let d = _mm256_add_ps(d_lo, d_hi);
    let sq = _mm256_mul_ps(d, d);
    let mut out = [0.0f32; 8];
    unsafe { _mm256_storeu_ps(out.as_mut_ptr(), sq) };
    out[0] + out[1] + out[2] + out[3] + out[4] + out[5]
}

#[cfg(test)]
mod tests {
    /// Regression: the end's main island is 64 *chunks* wide (not 64 quarts), and its height noise
    /// is sampled at each chunk's `(chunk * 2 + 1) * 8` weird coordinates.
    #[test]
    fn end_main_island_spans_64_chunks() {
        let end = EndBiomeSource {
            the_end: 1,
            highlands: 2,
            midlands: 3,
            islands: 4,
            barrens: 5,
        };
        assert!(end.is_central_island(1000, 0));
        assert!(!end.is_central_island(1100, 0));
        assert!(end.is_central_island(-1008, 0));
        assert_eq!(end.find_biome(1000, 0, 0.9), 1);
        assert_eq!(end.find_biome(1100, 0, 0.9), 2);
        assert_eq!(end.find_biome(1100, 0, 0.0), 3);
        assert_eq!(end.find_biome(1100, 0, -0.1), 5);
        assert_eq!(end.find_biome(1100, 0, -0.5), 4);
        assert_eq!(EndBiomeSource::erosion_sample_xz(-1, 17), (-8, 24));
    }

    use super::*;

    #[test]
    fn nearest_biome_matches_closest_climate_point() {
        let source = MultiNoiseBiomeSource::new(vec![
            (
                ParameterPoint {
                    temperature: Parameter::span(-1.0, -0.2),
                    humidity: Parameter::span(-1.0, 1.0),
                    continentalness: Parameter::span(-1.0, 1.0),
                    erosion: Parameter::span(-1.0, 1.0),
                    depth: Parameter::point(0.0),
                    weirdness: Parameter::span(-1.0, 1.0),
                    offset: 0.0,
                },
                1,
            ),
            (
                ParameterPoint {
                    temperature: Parameter::span(0.2, 1.0),
                    humidity: Parameter::span(-1.0, 1.0),
                    continentalness: Parameter::span(-1.0, 1.0),
                    erosion: Parameter::span(-1.0, 1.0),
                    depth: Parameter::point(0.0),
                    weirdness: Parameter::span(-1.0, 1.0),
                    offset: 0.0,
                },
                2,
            ),
        ]);
        assert_eq!(source.find_biome([-0.5, 0.0, 0.0, 0.0, 0.0, 0.0]), 1);
        assert_eq!(source.find_biome([0.6, 0.0, 0.0, 0.0, 0.0, 0.0]), 2);
    }

    /// The five 26.3 nether parameter points in report order (`reports/biome_parameters/
    /// minecraft/nether.json`); ids identify nether_wastes, soul_sand_valley, crimson_forest,
    /// warped_forest and basalt_deltas.
    fn nether_parameter_points() -> Vec<(ParameterPoint, u32)> {
        fn point(temperature: f32, humidity: f32, offset: f32) -> ParameterPoint {
            ParameterPoint {
                temperature: Parameter::point(temperature),
                humidity: Parameter::point(humidity),
                continentalness: Parameter::point(0.0),
                erosion: Parameter::point(0.0),
                depth: Parameter::point(0.0),
                weirdness: Parameter::point(0.0),
                offset,
            }
        }
        vec![
            (point(0.0, 0.0, 0.0), 10),
            (point(0.0, -0.5, 0.0), 11),
            (point(0.4, 0.0, 0.0), 12),
            (point(0.0, 0.5, 0.375), 13),
            (point(-0.5, 0.0, 0.175), 14),
        ]
    }

    #[test]
    fn split_order_matches_independent_cyclic_sorts() {
        // Full cyclic comparisons, in ascending axis order as in the original builder.
        fn reference(mut nodes: Vec<RTreeNode>) -> RTreeNode {
            if nodes.len() == 1 {
                return nodes.pop().unwrap();
            }
            if nodes.len() <= RTREE_MAX_CHILDREN {
                nodes.sort_by_key(|n| n.bounds().iter().map(|&p| midpoint(p).abs()).sum::<i64>());
                return subtree(nodes);
            }
            let mut size = 1;
            while size * RTREE_MAX_CHILDREN < nodes.len() {
                size *= RTREE_MAX_CHILDREN;
            }
            let (_, mut buckets, dim) = (0..RTREE_DIMS)
                .map(|d| {
                    sort_cyclic(&mut nodes, RTREE_DIMS, d, false);
                    let buckets: Vec<_> = nodes.chunks(size).map(|c| subtree(c.to_vec())).collect();
                    let cost = buckets
                        .iter()
                        .map(|b| parameter_space_cost(b.bounds()))
                        .sum::<i64>();
                    (cost, buckets, d)
                })
                .min_by_key(|b| b.0)
                .unwrap();
            sort_cyclic(&mut buckets, RTREE_DIMS, dim, true);
            subtree(
                buckets
                    .into_iter()
                    .map(|b| match b {
                        RTreeNode::Branch { children, .. } => reference(children),
                        _ => unreachable!(),
                    })
                    .collect(),
            )
        }

        let points = nether_parameter_points();
        let entries: Vec<_> = (0..763)
            .map(|id| {
                let mut p = points[id % points.len()].0;
                p.weirdness = Parameter::span(-0.3, (id % 13) as f32 / 20.0);
                p.depth = Parameter::point((id % 2) as f32);
                (p, id as u32)
            })
            .collect();
        let expected = reference(
            entries
                .iter()
                .map(|&(p, id)| RTreeNode::Leaf {
                    bounds: p.as_array(),
                    entries: vec![(p, id)],
                })
                .collect(),
        );
        assert_eq!(build_rtree(entries).unwrap(), expected);
    }

    /// Regression: vanilla `Climate.RTree` orders a node of at most 19 entries by the sum of its
    /// absolute quantised midpoints, so a target exactly between two biomes resolves to the
    /// earlier one: wastes (0), crimson (4000), soul (5000), basalt (6750), warped (8750). The
    /// previous insertion-order tree returned `soul_sand_valley` on the crimson/soul tie.
    #[test]
    fn distance_ties_follow_vanillas_rtree_child_order() {
        let source = MultiNoiseBiomeSource::new(nether_parameter_points());
        // Quantised temperature exactly 2000: wastes and crimson_forest are equidistant.
        assert_eq!(source.find_biome([0.2, 0.1, 0.0, 0.0, 0.0, 0.0]), 10);
        // Quantised humidity exactly -2500: wastes and soul_sand_valley are equidistant.
        assert_eq!(source.find_biome([0.1, -0.25, 0.0, 0.0, 0.0, 0.0]), 10);
        // temperature 8000 and humidity -7300 put crimson_forest and soul_sand_valley at the
        // same (smallest) distance; crimson sorts before soul.
        assert_eq!(source.find_biome([0.8, -0.73, 0.0, 0.0, 0.0, 0.0]), 12);
    }

    /// Regression: vanilla `Climate.RTree.search` seeds every query with the thread-local
    /// `lastResult`, so an exact tie keeps the biome the previous query returned.
    #[test]
    fn a_cached_last_result_wins_a_distance_tie() {
        let source = MultiNoiseBiomeSource::new(nether_parameter_points());
        // Deep in soul_sand_valley's humidity band.
        assert_eq!(source.find_biome([0.0, -0.6, 0.0, 0.0, 0.0, 0.0]), 11);
        // The crimson/soul tie now keeps the cached soul_sand_valley instead of crimson_forest.
        assert_eq!(source.find_biome([0.8, -0.73, 0.0, 0.0, 0.0, 0.0]), 11);
    }

    /// Regression: `lastResult` is a field of the RTree instance (26.3 `Climate.RTree`), so the
    /// cached tie winner of one source never leaks into another source built from the same points.
    /// This is why a fresh thread/tree resolves the tie by build order.
    #[test]
    fn a_last_result_hint_is_per_tree_not_global() {
        let warmed = MultiNoiseBiomeSource::new(nether_parameter_points());
        assert_eq!(warmed.find_biome([0.0, -0.6, 0.0, 0.0, 0.0, 0.0]), 11);
        assert_eq!(warmed.find_biome([0.8, -0.73, 0.0, 0.0, 0.0, 0.0]), 11);
        let fresh = MultiNoiseBiomeSource::new(nether_parameter_points());
        assert_eq!(fresh.find_biome([0.8, -0.73, 0.0, 0.0, 0.0, 0.0]), 12);
    }
}
