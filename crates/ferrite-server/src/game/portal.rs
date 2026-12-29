//! Nether portals: obsidian frame ignition, `NetherPortalBlock` states, 8:1 coordinate
//! scaling, and searching/creating the destination portal.
//!
//! Frame geometry follows vanilla `PortalShape`: an interior of air (or existing portal
//! blocks) between 2x3 and 21x21, completely surrounded by obsidian. Ignition only reports
//! the blocks to place; the caller applies them through the normal block-change path so
//! every tracking client receives the update.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use super::{Dimension, anvil::AnvilChunkSource, world_border::WorldBorderState};

pub const MIN_WIDTH: i32 = 2;
pub const MIN_HEIGHT: i32 = 3;
pub const MAX_WIDTH: i32 = 21;
pub const MAX_HEIGHT: i32 = 21;
/// Vanilla `PortalForcer.FIND_PORTAL_RADIUS`.
pub const SEARCH_RADIUS: i32 = 128;
/// Vanilla `Entity.getDimensionChangingDelay`: 4 seconds.
pub const WAIT_TICKS: u32 = 80;
/// Vanilla `Player.getDimensionChangingDelay`: how long after a trip, or after stepping out
/// of the portal arrived in, a portal does nothing. Standing in it keeps the wait full.
pub const COOLDOWN_TICKS: u32 = 10;

const PORTAL: &str = "minecraft:nether_portal";
const OBSIDIAN: &str = "minecraft:obsidian";
const END_PORTAL: &str = "minecraft:end_portal";

/// Block access for portal geometry. `set_block` reports whether the write landed (a chunk
/// that is not loaded cannot be edited).
pub trait PortalWorld {
    fn block(&self, x: i32, y: i32, z: i32) -> Option<u16>;
    fn set_block(&self, x: i32, y: i32, z: i32, state: u16) -> bool;
}

impl PortalWorld for AnvilChunkSource {
    fn block(&self, x: i32, y: i32, z: i32) -> Option<u16> {
        AnvilChunkSource::block(self, x, y, z).and_then(|state| u16::try_from(state).ok())
    }
    fn set_block(&self, x: i32, y: i32, z: i32, state: u16) -> bool {
        AnvilChunkSource::set_block(self, x, y, z, u32::from(state)).is_ok()
    }
}

/// Portal plane orientation: `axis=x` fills a plane extending along X.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    X,
    Z,
}

impl Axis {
    fn into_axis(self) -> &'static str {
        match self {
            Self::X => "x",
            Self::Z => "z",
        }
    }
}

pub fn portal_state(axis: Axis) -> Option<u16> {
    ferrite_data::blocks::state_id(PORTAL, &[("axis", axis.into_axis())])
}

pub fn is_portal(state: u16) -> bool {
    ferrite_data::blocks::state(state).is_some_and(|(name, _)| name == PORTAL)
}

pub fn is_end_portal(state: u16) -> bool {
    ferrite_data::blocks::state(state).is_some_and(|(name, _)| name == END_PORTAL)
}

pub fn is_end_gateway(state: u16) -> bool {
    ferrite_data::blocks::state(state).is_some_and(|(name, _)| name == "minecraft:end_gateway")
}

/// How far from the origin a gateway sends a player, along the direction it stands in.
pub const GATEWAY_EXIT_DISTANCE: f64 = 1024.0;

/// Where a gateway at `(x, z)` leads in the horizontal plane: the outer ring in the same direction.
pub fn gateway_exit(x: f64, z: f64) -> [f64; 2] {
    let length = x.hypot(z);
    if length < 1.0 {
        return [GATEWAY_EXIT_DISTANCE, 0.0];
    }
    [
        x / length * GATEWAY_EXIT_DISTANCE,
        z / length * GATEWAY_EXIT_DISTANCE,
    ]
}

/// Where a player arrives in the end: the centre of the obsidian platform.
pub const END_ARRIVAL: [f64; 3] = [100.5, 49.0, 0.5];

/// The chunks the 5x5 arrival platform and the air above it touch (x 98..=102, z -2..=2).
pub const END_PLATFORM_CHUNKS: [(i32, i32); 2] = [(6, -1), (6, 0)];

/// Creates the vanilla arrival platform once every chunk it touches is available.
pub fn create_end_platform(source: &AnvilChunkSource) -> Option<[f64; 3]> {
    if source.dimension() != Dimension::End
        || END_PLATFORM_CHUNKS
            .iter()
            .any(|&(x, z)| source.with_loaded_chunk(x, z, |_| ()).is_none())
    {
        return None;
    }
    let obsidian = ferrite_data::blocks::default_state(OBSIDIAN)?;
    for x in 98..=102 {
        for z in -2..=2 {
            if !PortalWorld::set_block(source, x, 48, z, obsidian) {
                return None;
            }
            for y in 49..=53 {
                if !PortalWorld::set_block(source, x, y, z, 0) {
                    return None;
                }
            }
        }
    }
    Some(END_ARRIVAL)
}

fn is_obsidian(state: u16) -> bool {
    ferrite_data::blocks::state(state).is_some_and(|(name, _)| name == OBSIDIAN)
}

fn is_air(state: u16) -> bool {
    ferrite_data::block_props::get(state).is_air
}

/// `PortalShape.getDistanceUntilEdgeAboveFrame` in one direction.
fn edge(world: &impl PortalWorld, start: [i32; 3], step: [i32; 3], max: i32) -> Option<i32> {
    let mut distance = 0;
    let mut pos = start;
    while distance < max {
        pos = [pos[0] + step[0], pos[1] + step[1], pos[2] + step[2]];
        match world.block(pos[0], pos[1], pos[2]) {
            Some(state) if is_obsidian(state) => return Some(distance),
            Some(state) if is_air(state) || is_portal(state) => distance += 1,
            _ => return None,
        }
    }
    None
}

/// Finds the valid frame around `air` on `axis` and returns the interior bounds
/// `(min, size)` plus the axis.
fn frame(
    world: &impl PortalWorld,
    air: [i32; 3],
    axis: Axis,
) -> Option<([i32; 3], [i32; 3], Axis)> {
    let (dx, dz) = match axis {
        Axis::X => (1, 0),
        Axis::Z => (0, 1),
    };
    // Descend to the bottom of the interior column.
    let mut bottom = air;
    for _ in 0..MAX_HEIGHT {
        let below = [bottom[0], bottom[1] - 1, bottom[2]];
        match world.block(below[0], below[1], below[2]) {
            Some(state) if is_obsidian(state) => break,
            Some(state) if is_air(state) || is_portal(state) => bottom = below,
            _ => return None,
        }
    }
    let below = [bottom[0], bottom[1] - 1, bottom[2]];
    if !world
        .block(below[0], below[1], below[2])
        .is_some_and(is_obsidian)
    {
        return None;
    }
    let left = edge(world, bottom, [-dx, 0, -dz], MAX_WIDTH)?;
    let right = edge(world, bottom, [dx, 0, dz], MAX_WIDTH)?;
    let width = left + right + 1;
    if !(MIN_WIDTH..=MAX_WIDTH).contains(&width) {
        return None;
    }
    let low = [bottom[0] - dx * left, bottom[1], bottom[2] - dz * left];
    let high = edge(world, low, [0, 1, 0], MAX_HEIGHT)?;
    let height = high + 1;
    if !(MIN_HEIGHT..=MAX_HEIGHT).contains(&height) {
        return None;
    }
    let min = [low[0], low[1], low[2]];
    let size = [width, height, 1];
    // Every border block must be obsidian. Border positions follow the portal plane.
    let border = |along: i32, y: i32| {
        if axis == Axis::X {
            (min[0] + dx * along, y, min[2])
        } else {
            (min[0], y, min[2] + dz * along)
        }
    };
    for along in -1..=width {
        for y in [min[1] - 1, min[1] + height] {
            let (x, y, z) = border(along, y);
            if !world.block(x, y, z).is_some_and(is_obsidian) {
                return None;
            }
        }
    }
    for step in 0..height {
        for along in [-1, width] {
            let (x, y, z) = border(along, min[1] + step);
            if !world.block(x, y, z).is_some_and(is_obsidian) {
                return None;
            }
        }
    }
    Some((min, size, axis))
}

/// `PortalShape.isComplete` around the portal block at `pos`: a whole frame, filled with portal.
pub fn is_complete(world: &impl PortalWorld, pos: [i32; 3], axis: &str) -> bool {
    let axis = if axis == "z" { Axis::Z } else { Axis::X };
    let (dx, dz) = match axis {
        Axis::X => (1, 0),
        Axis::Z => (0, 1),
    };
    frame(world, pos, axis).is_some_and(|(min, size, _)| {
        (0..size[0]).all(|along| {
            (0..size[1]).all(|up| {
                world
                    .block(min[0] + dx * along, min[1] + up, min[2] + dz * along)
                    .is_some_and(is_portal)
            })
        })
    })
}

/// Vanilla `PortalShape.findEmptyPortalShape`: recognises the frame next to `air` and
/// returns every interior block that should become a portal block.
pub fn frame_blocks(world: &impl PortalWorld, air: [i32; 3]) -> Option<Vec<([i32; 3], u16)>> {
    for axis in [Axis::X, Axis::Z] {
        let Some((min, size, axis)) = frame(world, air, axis) else {
            continue;
        };
        let state = portal_state(axis)?;
        let (dx, dz) = match axis {
            Axis::X => (1, 0),
            Axis::Z => (0, 1),
        };
        let mut blocks = Vec::new();
        for x in 0..size[0] {
            for y in 0..size[1] {
                blocks.push(([min[0] + dx * x, min[1] + y, min[2] + dz * x], state));
            }
        }
        return Some(blocks);
    }
    None
}

/// `DimensionType.getTeleportationScale`: from the overworld to the nether divides by 8.
pub fn scale(from: Dimension, to: Dimension, pos: [f64; 3]) -> [f64; 3] {
    let factor = from.coordinate_scale() / to.coordinate_scale();
    [pos[0] * factor, pos[1], pos[2] * factor]
}

/// The other side of a nether trip, if the dimension has one.
pub fn counterpart(dimension: Dimension) -> Option<Dimension> {
    match dimension {
        Dimension::Overworld | Dimension::Custom(_) => Some(Dimension::Nether),
        Dimension::Nether => Some(Dimension::Overworld),
        Dimension::End => Some(Dimension::Overworld),
    }
}

/// `PortalForcer.findClosestPortalPosition`: the portal block nearest to `center` inside the
/// square of `radius` and the border, the lower one of equally near ones. Loaded chunks only.
pub fn find_portal(
    source: &AnvilChunkSource,
    center: [i32; 3],
    radius: i32,
    border: &WorldBorderState,
) -> Option<[i32; 3]> {
    let dimension = source.dimension();
    let distance = |p: [i32; 3]| {
        let d = |i: usize| i64::from(p[i] - center[i]).pow(2);
        d(0) + d(1) + d(2)
    };
    let columns = |at: i32| (at - radius).div_euclid(16)..=(at + radius).div_euclid(16);
    let mut best: Option<[i32; 3]> = None;
    for x in columns(center[0]) {
        for z in columns(center[2]) {
            let found = source.with_loaded_chunk(x, z, |chunk| {
                let mut found: Option<[i32; 3]> = None;
                for local_x in 0..16 {
                    for local_z in 0..16 {
                        let (world_x, world_z) = (x * 16 + local_x, z * 16 + local_z);
                        if (world_x - center[0]).abs() > radius
                            || (world_z - center[2]).abs() > radius
                            || !border.holds_block(world_x, world_z)
                        {
                            continue;
                        }
                        for y in dimension.min_y()..dimension.min_y() + dimension.height() {
                            let portal = chunk
                                .block(local_x as u8, y, local_z as u8)
                                .and_then(|state| u16::try_from(state).ok())
                                .is_some_and(is_portal);
                            let at = [world_x, y, world_z];
                            if portal
                                && found.is_none_or(|found| {
                                    (distance(at), y) < (distance(found), found[1])
                                })
                            {
                                found = Some(at);
                            }
                        }
                    }
                }
                found
            });
            if let Some(Some(at)) = found
                && best.is_none_or(|best| (distance(at), at[1]) < (distance(best), best[1]))
            {
                best = Some(at);
            }
        }
    }
    best
}

/// Portals players have used, by world. Vanilla finds portals in unloaded chunks through its
/// point-of-interest index; here these are the ones whose chunks a search waits for.
static KNOWN: Mutex<Vec<(usize, [i32; 3])>> = Mutex::new(Vec::new());

fn known_path(root: &Path) -> PathBuf {
    root.join("data").join("ferrite_portals.json")
}

fn known() -> MutexGuard<'static, Vec<(usize, [i32; 3])>> {
    KNOWN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Records that a portal stands at `pos`, once per portal: blocks next to a recorded one
/// belong to the same frame.
pub fn remember(source: &AnvilChunkSource, pos: [i32; 3]) {
    let world = std::ptr::from_ref(source) as usize;
    let near = |other: [i32; 3]| (0..3).all(|i| (other[i] - pos[i]).abs() < 3);
    let mut known = known();
    if !known.iter().any(|&(of, at)| of == world && near(at)) {
        known.push((world, pos));
    }
}

/// The chunks of recorded portals within `radius` of `center` that still have to load before
/// [`find_portal`] can see them. Records whose portal is gone are dropped.
pub fn unloaded_known(source: &AnvilChunkSource, center: [i32; 3], radius: i32) -> Vec<(i32, i32)> {
    let world = std::ptr::from_ref(source) as usize;
    let mut unloaded = Vec::new();
    known().retain(|&(of, [x, y, z])| {
        if of != world || (x - center[0]).abs() > radius || (z - center[2]).abs() > radius {
            return true;
        }
        match source.with_loaded_chunk(x.div_euclid(16), z.div_euclid(16), |_| ()) {
            Some(()) => PortalWorld::block(source, x, y, z).is_some_and(is_portal),
            None => {
                unloaded.push((x.div_euclid(16), z.div_euclid(16)));
                true
            }
        }
    });
    unloaded
}

/// Reads the portals recorded for the dimension stored at `root`, which `source` serves.
pub fn load_known(root: &Path, source: &AnvilChunkSource) {
    let Ok(bytes) = std::fs::read(known_path(root)) else {
        return;
    };
    match serde_json::from_slice::<Vec<[i32; 3]>>(&bytes) {
        Ok(portals) => portals.into_iter().for_each(|at| remember(source, at)),
        Err(error) => tracing::warn!(%error, "ignoring corrupt portal records"),
    }
}

pub fn save_known(root: &Path, source: &AnvilChunkSource) -> std::io::Result<()> {
    let world = std::ptr::from_ref(source) as usize;
    let portals: Vec<[i32; 3]> = (known().iter())
        .filter(|(of, _)| *of == world)
        .map(|&(_, at)| at)
        .collect();
    if portals.is_empty() {
        return Ok(());
    }
    let path = known_path(root);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, serde_json::to_vec(&portals)?)
}

/// How far `PortalForcer.createPortal` looks around the exit for room.
const CREATE_RADIUS: i32 = 16;

/// The chunks that have to be loaded before a portal can be built around `origin`.
pub fn create_chunks(origin: [i32; 3]) -> impl Iterator<Item = (i32, i32)> {
    let span =
        |at: i32| (at - CREATE_RADIUS - 2).div_euclid(16)..=(at + CREATE_RADIUS + 2).div_euclid(16);
    span(origin[0]).flat_map(move |x| span(origin[2]).map(move |z| (x, z)))
}

/// `BlockPos.spiralAround(center, radius, EAST, SOUTH)`, as horizontal offsets.
fn spiral(radius: i32) -> impl Iterator<Item = [i32; 2]> {
    const DIRECTIONS: [[i32; 2]; 4] = [[1, 0], [0, 1], [-1, 0], [0, -1]];
    let (mut at, mut leg, mut size, mut index) = ([0, 1], -1_i32, 0, 0);
    std::iter::from_fn(move || {
        let [dx, dz] = DIRECTIONS[(leg + 4).rem_euclid(4) as usize];
        at = [at[0] + dx, at[1] + dz];
        if index >= size {
            if leg >= 4 * radius {
                return None;
            }
            leg += 1;
            index = 0;
            size = leg / 2 + 1;
        }
        index += 1;
        Some(at)
    })
}

/// `PortalForcer.createPortal`: builds a portal where there is room for one near `origin`, or
/// on a new obsidian ledge. Returns the lowest corner of its inside, or `None` while the
/// chunks it looks at are not loaded.
pub fn create_portal(
    source: &AnvilChunkSource,
    origin: [i32; 3],
    axis: Axis,
    border: &WorldBorderState,
    may: impl FnOnce(&[([i32; 3], u16)]) -> bool,
) -> Option<[i32; 3]> {
    for (x, z) in create_chunks(origin) {
        source.with_loaded_chunk(x, z, |_| ())?;
    }
    let dimension = source.dimension();
    let min_y = dimension.min_y();
    let logical_height = if dimension.shape() == Dimension::Nether {
        128
    } else {
        dimension.height()
    };
    let max_y = (min_y + dimension.height() - 1).min(min_y + logical_height - 1);
    let (step, side) = match axis {
        Axis::X => ([1, 0], [0, 1]),
        Axis::Z => ([0, 1], [-1, 0]),
    };
    let state = |p: [i32; 3]| {
        source
            .block(p[0], p[1], p[2])
            .and_then(|state| u16::try_from(state).ok())
            .unwrap_or(0)
    };
    let replaceable = |p: [i32; 3]| {
        let state = state(p);
        ferrite_fluid::fluid_state(u32::from(state)).kind == ferrite_fluid::FluidKind::Empty
            && ferrite_data::blocks::state(state).is_some_and(|(name, _)| {
                ferrite_data::tags::contains("block", "minecraft:replaceable", name)
            })
    };
    let offset = |base: [i32; 3], along: i32, up: i32, across: i32| {
        [
            base[0] + step[0] * along + side[0] * across,
            base[1] + up,
            base[2] + step[1] * along + side[1] * across,
        ]
    };
    let hosts_frame = |base: [i32; 3], across: i32| {
        (-1..3).all(|along| {
            (-1..4).all(|up| {
                let at = offset(base, along, up, across);
                if up < 0 {
                    super::neighbors::is_solid(state(at))
                } else {
                    replaceable(at)
                }
            })
        })
    };
    let distance = |p: [i32; 3]| {
        let d = |i: usize| i64::from(p[i] - origin[i]).pow(2);
        d(0) + d(1) + d(2)
    };
    let mut full: Option<[i32; 3]> = None;
    let mut partial: Option<[i32; 3]> = None;
    for [dx, dz] in spiral(CREATE_RADIUS) {
        let (x, z) = (origin[0] + dx, origin[2] + dz);
        if !border.holds_block(x, z) || !border.holds_block(x + step[0], z + step[1]) {
            continue;
        }
        let height = source
            .heightmap_y(x, z, ferrite_world::HeightmapKind::MotionBlocking)
            .map_or(min_y, |top| top + 1)
            .min(max_y);
        let mut y = height;
        while y >= min_y {
            if replaceable([x, y, z]) {
                let first_empty = y;
                while y > min_y && replaceable([x, y - 1, z]) {
                    y -= 1;
                }
                let drop = first_empty - y;
                let at = [x, y, z];
                if y + 4 <= max_y && (drop <= 0 || drop >= 3) && hosts_frame(at, 0) {
                    let nearer =
                        |best: Option<[i32; 3]>| best.is_none_or(|b| distance(at) < distance(b));
                    if hosts_frame(at, -1) && hosts_frame(at, 1) && nearer(full) {
                        full = Some(at);
                    }
                    if full.is_none() && nearer(partial) {
                        partial = Some(at);
                    }
                }
            }
            y -= 1;
        }
    }
    let obsidian = ferrite_data::blocks::default_state(OBSIDIAN)?;
    let portal = portal_state(axis)?;
    let mut blocks = std::collections::BTreeMap::new();
    let base = match full.or(partial) {
        Some(base) => base,
        None => {
            let lowest = (min_y + 1).max(70);
            let highest = max_y - 9;
            if highest < lowest {
                return None;
            }
            let [x, z] = border.clamp(
                f64::from(origin[0] - step[0]),
                f64::from(origin[2] - step[1]),
                0.0,
            );
            let base = [
                x.floor() as i32,
                origin[1].clamp(lowest, highest),
                z.floor() as i32,
            ];
            for across in -1..2 {
                for along in 0..2 {
                    for up in -1..3 {
                        let state = if up < 0 { obsidian } else { 0 };
                        blocks.insert(offset(base, along, up, across), u32::from(state));
                    }
                }
            }
            base
        }
    };
    for along in -1..3 {
        for up in -1..4 {
            let edge = along == -1 || along == 2 || up == -1 || up == 3;
            let state = if edge { obsidian } else { portal };
            blocks.insert(offset(base, along, up, 0), u32::from(state));
        }
    }
    let stands: Vec<_> = blocks
        .iter()
        .filter_map(|(at, state)| Some((*at, u16::try_from(*state).ok()?)))
        .collect();
    if !may(&stands) {
        return None;
    }
    // One batch, so that a concurrent edit or a failed write leaves no half of a frame.
    let changes: Option<Vec<_>> = blocks
        .into_iter()
        .map(|(position @ [x, y, z], state)| Some((position, source.block(x, y, z)?, state)))
        .collect();
    source.compare_set_blocks(&changes?).ok()?;
    Some(base)
}

/// A portal's inside as `BlockUtil.getLargestRectangleAround` finds it from one of its blocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rectangle {
    pub min: [i32; 3],
    pub axis: Axis,
    pub width: i32,
    pub height: i32,
}

/// The inside of the portal `at` belongs to, or `None` when no portal block is there.
pub fn rectangle(world: &impl PortalWorld, at: [i32; 3]) -> Option<Rectangle> {
    let state = world.block(at[0], at[1], at[2]).filter(|&s| is_portal(s))?;
    let axis = if portal_state(Axis::Z) == Some(state) {
        Axis::Z
    } else {
        Axis::X
    };
    let step = match axis {
        Axis::X => [1, 0, 0],
        Axis::Z => [0, 0, 1],
    };
    let count = |from: [i32; 3], direction: [i32; 3], sign: i32| {
        (1..MAX_WIDTH)
            .take_while(|&n| {
                let p: [i32; 3] = std::array::from_fn(|i| from[i] + direction[i] * sign * n);
                world.block(p[0], p[1], p[2]) == Some(state)
            })
            .count() as i32
    };
    let below = count(at, [0, 1, 0], -1);
    let back = count(at, step, -1);
    let min = [
        at[0] - step[0] * back,
        at[1] - below,
        at[2] - step[2] * back,
    ];
    Some(Rectangle {
        min,
        axis,
        width: count(min, step, 1) + 1,
        height: count(min, [0, 1, 0], 1) + 1,
    })
}

const PLAYER_WIDTH: f64 = 0.6;
const PLAYER_HEIGHT: f64 = 1.8;

impl Rectangle {
    /// `PortalShape.getRelativePosition` for a player: how far along and up the inside `pos`
    /// is, each from 0 to 1.
    pub fn relative(&self, pos: [f64; 3]) -> [f64; 2] {
        let along = if self.axis == Axis::X { 0 } else { 2 };
        let ratio = |at: f64, start: f64, room: f64, none: f64| {
            if room > 0.0 {
                ((at - start) / room).clamp(0.0, 1.0)
            } else {
                none
            }
        };
        [
            ratio(
                pos[along],
                f64::from(self.min[along]) + PLAYER_WIDTH / 2.0,
                f64::from(self.width) - PLAYER_WIDTH,
                0.5,
            ),
            ratio(
                pos[1],
                f64::from(self.min[1]),
                f64::from(self.height) - PLAYER_HEIGHT,
                0.0,
            ),
        ]
    }

    /// `NetherPortalBlock.createDimensionTransition`: the same place inside this portal.
    pub fn place(&self, relative: [f64; 2]) -> [f64; 3] {
        let right = PLAYER_WIDTH / 2.0 + (f64::from(self.width) - PLAYER_WIDTH) * relative[0];
        let up = (f64::from(self.height) - PLAYER_HEIGHT) * relative[1];
        let [x, y, z] = self.min.map(f64::from);
        match self.axis {
            Axis::X => [x + right, y + up, z + 0.5],
            Axis::Z => [x + 0.5, y + up, z + right],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Arc;

    struct MapWorld {
        blocks: std::cell::RefCell<HashMap<(i32, i32, i32), u16>>,
    }

    impl Default for MapWorld {
        fn default() -> Self {
            Self {
                blocks: std::cell::RefCell::new(HashMap::new()),
            }
        }
    }

    impl PortalWorld for MapWorld {
        fn block(&self, x: i32, y: i32, z: i32) -> Option<u16> {
            self.blocks.borrow().get(&(x, y, z)).copied().or(Some(0))
        }
        fn set_block(&self, x: i32, y: i32, z: i32, state: u16) -> bool {
            self.blocks.borrow_mut().insert((x, y, z), state);
            true
        }
    }

    fn obsidian() -> u16 {
        ferrite_data::blocks::default_state(OBSIDIAN).expect("obsidian state")
    }

    async fn load_chunk(source: &Arc<AnvilChunkSource>, x: i32, z: i32) {
        for _ in 0..2_000 {
            if let Some(result) = source.get(x, z, 0) {
                result.expect("chunk load");
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        panic!("chunk ({x}, {z}) never loaded");
    }

    #[tokio::test]
    async fn portal_creation_is_atomic_when_a_footprint_chunk_is_unloaded() {
        let stone = ferrite_data::blocks::default_state("minecraft:stone").unwrap();
        let obsidian = obsidian();
        let portal = portal_state(Axis::X).unwrap();

        for x in [15_i32, -17] {
            let source = AnvilChunkSource::new_memory_dimension(None, Dimension::Nether);
            let center_chunk = x.div_euclid(16);
            load_chunk(&source, center_chunk, 0).await;

            let footprint: Vec<_> = (x - 2..=x + 3)
                .flat_map(|x| (64 - 2..=64 + 4).map(move |y| [x, y, 0]))
                .collect();
            let center_footprint: Vec<_> = footprint
                .iter()
                .copied()
                .filter(|[x, _, _]| x.div_euclid(16) == center_chunk)
                .collect();
            for [x, y, z] in &center_footprint {
                source
                    .set_block(*x, *y, *z, u32::from(stone))
                    .expect("seed center chunk");
            }

            let border = WorldBorderState::default();
            assert_eq!(
                create_portal(&source, [x, 64, 0], Axis::X, &border, |_| true),
                None,
                "a missing footprint chunk must defer portal creation"
            );
            for [x, y, z] in &center_footprint {
                assert_eq!(
                    source.block(*x, *y, *z),
                    Some(u32::from(stone)),
                    "failed creation must leave ({x}, {y}, {z}) unchanged"
                );
            }

            let footprint_chunks: std::collections::BTreeSet<_> = footprint
                .iter()
                .map(|[x, _, z]| (x.div_euclid(16), z.div_euclid(16)))
                .collect();
            for (chunk_x, chunk_z) in footprint_chunks
                .into_iter()
                .chain(create_chunks([x, 64, 0]))
            {
                load_chunk(&source, chunk_x, chunk_z).await;
            }

            let [bx, by, bz] = create_portal(&source, [x, 64, 0], Axis::X, &border, |_| true)
                .expect("a portal is built");
            for dx in -1..=2 {
                for dy in -1..=3 {
                    let expected = if dx == -1 || dx == 2 || dy == -1 || dy == 3 {
                        obsidian
                    } else {
                        portal
                    };
                    assert_eq!(
                        source.block(bx + dx, by + dy, bz),
                        Some(u32::from(expected)),
                        "portal block at ({}, {}, 0)",
                        x + dx,
                        64 + dy
                    );
                }
            }
        }
    }

    fn frame_world(width: i32, height: i32) -> MapWorld {
        let world = MapWorld::default();
        for x in -1..=width {
            for y in -1..=height {
                let edge = x == -1 || x == width || y == -1 || y == height;
                if edge {
                    world.set_block(x, y, 0, obsidian());
                }
            }
        }
        world
    }

    #[test]
    fn a_two_by_three_frame_lights() {
        let world = frame_world(2, 3);
        let blocks = frame_blocks(&world, [0, 0, 0]).expect("valid frame");
        assert_eq!(blocks.len(), 6);
        assert!(blocks.iter().all(|(_, state)| is_portal(*state)));
    }

    #[test]
    fn a_wrong_frame_does_not_light() {
        let world = frame_world(2, 3);
        // Punch a hole in the frame.
        world.set_block(2, 1, 0, 0);
        assert!(frame_blocks(&world, [0, 0, 0]).is_none());
        // A too-short frame is rejected too.
        let short = MapWorld::default();
        for x in -1..=2 {
            short.set_block(x, -1, 0, obsidian());
        }
        short.set_block(-1, 0, 0, obsidian());
        short.set_block(2, 0, 0, obsidian());
        short.set_block(-1, 1, 0, obsidian());
        short.set_block(2, 1, 0, obsidian());
        for x in -1..=2 {
            short.set_block(x, 2, 0, obsidian());
        }
        assert!(frame_blocks(&short, [0, 0, 0]).is_none());
    }

    #[test]
    fn nether_coordinates_scale_eight_to_one() {
        assert_eq!(
            scale(
                Dimension::Overworld,
                Dimension::Nether,
                [800.0, 64.0, -160.0]
            ),
            [100.0, 64.0, -20.0]
        );
        assert_eq!(
            scale(
                Dimension::Nether,
                Dimension::Overworld,
                [100.0, 64.0, -20.0]
            ),
            [800.0, 64.0, -160.0]
        );
        assert_eq!(counterpart(Dimension::Overworld), Some(Dimension::Nether));
        assert_eq!(counterpart(Dimension::Nether), Some(Dimension::Overworld));
        assert_eq!(counterpart(Dimension::End), Some(Dimension::Overworld));
    }

    #[tokio::test]
    async fn the_end_platform_is_built_only_once_both_of_its_chunks_are_loaded() {
        let end = AnvilChunkSource::new_memory_dimension(None, Dimension::End);
        assert_eq!(create_end_platform(&end), None, "nothing is loaded yet");
        for (x, z) in END_PLATFORM_CHUNKS {
            loop {
                if let Some(result) = end.get(x, z, 0) {
                    result.unwrap();
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        }
        assert_eq!(create_end_platform(&end), Some(END_ARRIVAL));
        let obsidian = ferrite_data::blocks::default_state(OBSIDIAN).unwrap();
        for (x, z) in [(98, -2), (102, 2), (100, 0), (98, 2), (102, -2)] {
            assert_eq!(end.block(x, 48, z), Some(u32::from(obsidian)), "{x} {z}");
            assert_eq!(end.block(x, 49, z), Some(0), "room to stand at {x} {z}");
        }
        let overworld = AnvilChunkSource::new_memory();
        assert_eq!(
            create_end_platform(&overworld),
            None,
            "only the end gets one"
        );
    }

    #[test]
    fn a_gateway_leads_to_the_outer_ring_in_its_own_direction() {
        assert_eq!(gateway_exit(-96.0, 0.0), [-GATEWAY_EXIT_DISTANCE, 0.0]);
        let [x, z] = gateway_exit(30.0, 40.0);
        assert!(
            (x - 614.4).abs() < 1e-6 && (z - 819.2).abs() < 1e-6,
            "{x} {z}"
        );
        assert_eq!(
            gateway_exit(0.2, 0.1),
            [GATEWAY_EXIT_DISTANCE, 0.0],
            "at the origin"
        );
        let gateway = ferrite_data::blocks::default_state("minecraft:end_gateway").unwrap();
        assert!(is_end_gateway(gateway));
        assert!(!is_end_gateway(
            ferrite_data::blocks::default_state("minecraft:stone").unwrap()
        ));
    }

    #[test]
    fn end_portal_blocks_are_distinct_and_route_back_to_overworld() {
        let portal = ferrite_data::blocks::default_state(END_PORTAL).expect("end portal state");
        assert!(is_end_portal(portal));
        assert!(!is_portal(portal));
        assert_eq!(counterpart(Dimension::End), Some(Dimension::Overworld));
    }

    #[test]
    fn frames_can_be_z_aligned() {
        let world = MapWorld::default();
        for z in -1..=2 {
            for y in -1..=3 {
                let edge = z == -1 || z == 2 || y == -1 || y == 3;
                if edge {
                    world.set_block(0, y, z, obsidian());
                }
            }
        }
        let blocks = frame_blocks(&world, [0, 0, 0]).expect("z frame");
        assert_eq!(blocks.len(), 6);
    }

    #[test]
    fn a_player_comes_out_at_the_same_place_inside_the_other_portal() {
        let world = MapWorld::default();
        let portal = portal_state(Axis::Z).unwrap();
        for z in 3..5 {
            for y in 64..67 {
                world.set_block(1, y, z, portal);
            }
        }
        let found = rectangle(&world, [1, 65, 4]).unwrap();
        assert_eq!(
            found,
            Rectangle {
                min: [1, 64, 3],
                axis: Axis::Z,
                width: 2,
                height: 3,
            }
        );
        let relative = found.relative([1.5, 64.6, 4.0]);
        assert_eq!(found.place(relative), [1.5, 64.6, 4.0]);
        assert_eq!(rectangle(&world, [2, 64, 3]), None);
    }

    #[test]
    fn the_spiral_starts_at_the_center_and_covers_the_square() {
        let columns: Vec<_> = spiral(2).collect();
        assert_eq!(columns[..4], [[0, 0], [1, 0], [1, 1], [0, 1]]);
        let distinct: std::collections::BTreeSet<_> = columns.iter().collect();
        for x in -2..=2 {
            for z in -2..=2 {
                assert!(distinct.contains(&[x, z]), "({x}, {z})");
            }
        }
    }

    #[tokio::test]
    async fn a_used_portal_is_waited_for_and_forgotten_once_gone() {
        let source = AnvilChunkSource::new_memory_dimension(None, Dimension::End);
        let at = [200, 64, 200];
        remember(&source, at);
        remember(&source, [201, 65, 200]);
        assert_eq!(unloaded_known(&source, [190, 64, 190], 16), [(12, 12)]);
        assert!(unloaded_known(&source, [0, 64, 0], 16).is_empty());
        load_chunk(&source, 12, 12).await;
        // Loaded and no portal there: the record goes.
        assert!(unloaded_known(&source, [190, 64, 190], 16).is_empty());
        let world = std::ptr::from_ref(source.as_ref()) as usize;
        assert!(known().iter().all(|&(of, _)| of != world));
    }
}
