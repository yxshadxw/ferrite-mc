//! Region-local block updates after a block changes: vanilla's `Block.updateNeighbourShapes`,
//! `Level.neighborShapeChanged` and the `canSurvive` rules of blocks that need support.
//!
//! Vanilla applies a block change in `Level.setBlock` -> `markAndNotifyBlock`: every neighbour
//! gets `BlockState.updateShape` in `Block.UPDATE_SHAPE_ORDER` (west, east, down, up, north,
//! south), and a shape update that fails replaces the block with air. Ferrite only updates
//! blocks whose chunk this region holds (Folia: only the owning region may touch a chunk). A
//! change on a region border is handed to the neighbouring region as a `Signal::NeighborUpdate`
//! through [`NeighborWorld::notify_foreign`]; the owner queues it with [`Updates::remote_changed`]
//! and re-validates only its own blocks, so nothing is ever written across the boundary and the
//! two regions cannot bounce the same update back and forth.
//!
//! Support rules follow the vanilla block classes named on each branch. They are checked both
//! by shape updates and by `BlockItem.place` (`BlockPlaceContext.canPlace` -> `canSurvive`).

use std::collections::HashMap;

use ferrite_data::block_props;
use ferrite_math::Direction;
use std::collections::VecDeque;

/// Vanilla `Block.UPDATE_LIMIT`: how far one chain of updates may travel.
pub const UPDATE_LIMIT: usize = 512;

/// Vanilla `Block.UPDATE_SHAPE_ORDER`.
pub(in crate::game) const SHAPE_ORDER: [Direction; 6] = [
    Direction::West,
    Direction::East,
    Direction::Down,
    Direction::Up,
    Direction::North,
    Direction::South,
];

/// Read access to block states.
pub trait BlockWorld {
    /// The state at a block, or `None` when its chunk is not loaded.
    fn block(&self, x: i32, y: i32, z: i32) -> Option<u16>;
}

/// A [`BlockWorld`] whose block states this framework may edit.
pub trait NeighborWorld: BlockWorld {
    fn set_block(&mut self, x: i32, y: i32, z: i32, state: u16);
    /// Whether this region owns the chunk containing `(x, z)`.
    fn owns(&self, x: i32, z: i32) -> bool;
    /// Whether the chunk containing `(x, z)` is block ticking. Scheduled block ticks (buttons,
    /// fire) in a frozen chunk stay queued until it is.
    fn ticking(&self, _x: i32, _z: i32) -> bool {
        true
    }
    /// A block at `origin` changed and `target`, one of its neighbours, belongs to another
    /// region. The implementation hands the update to the owner; the default drops it.
    fn notify_foreign(&mut self, _origin: [i32; 3], _target: [i32; 3]) {}
}

/// Face index in `ferrite_data::block_props::face_occlusion`: west, east, down, up, north, south.
const fn face_index(direction: Direction) -> usize {
    match direction {
        Direction::West => 0,
        Direction::East => 1,
        Direction::Down => 2,
        Direction::Up => 3,
        Direction::North => 4,
        Direction::South => 5,
    }
}

pub(super) fn direction_of(name: &'static str) -> Option<Direction> {
    match name {
        "down" => Some(Direction::Down),
        "up" => Some(Direction::Up),
        "north" => Some(Direction::North),
        "south" => Some(Direction::South),
        "west" => Some(Direction::West),
        "east" => Some(Direction::East),
        _ => None,
    }
}

fn short(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

pub(super) fn property(state: u16, key: &str) -> Option<&'static str> {
    let (_, props) = ferrite_data::blocks::state(state)?;
    props
        .iter()
        .find(|(name, _)| *name == key)
        .map(|(_, value)| *value)
}

pub(super) fn block_name(state: u16) -> Option<&'static str> {
    ferrite_data::blocks::state(state).map(|(name, _)| short(name))
}

pub(super) fn tagged(tag: &'static str, name: &'static str) -> bool {
    ferrite_data::tags::block_has(tag, name)
}

/// Rebuilds a state with one property replaced, keeping every other property (including
/// `waterlogged` and the other connection sides).
pub(super) fn with_property(state: u16, key: &str, value: &'static str) -> Option<u16> {
    let (base_name, props) = ferrite_data::blocks::state(state)?;
    let mut properties = props.to_vec();
    let mut found = false;
    for (name, current) in &mut properties {
        if *name == key {
            *current = value;
            found = true;
        }
    }
    if !found {
        return None;
    }
    ferrite_data::blocks::state_id(base_name, &properties)
}

pub(super) fn direction_key(direction: Direction) -> &'static str {
    match direction {
        Direction::North => "north",
        Direction::South => "south",
        Direction::West => "west",
        Direction::East => "east",
        Direction::Down => "down",
        Direction::Up => "up",
    }
}

fn is_fence(name: &'static str) -> bool {
    name.ends_with("_fence")
}

fn is_pane(name: &'static str) -> bool {
    name.ends_with("_pane") || name.ends_with("_bars")
}

/// `WallBlock` states end in `_wall`; `wall_torch`, `wall_sign` and `wall_banner` do not.
fn is_wall(name: &'static str) -> bool {
    name.ends_with("_wall")
}

pub(super) fn neighbor(
    world: &impl BlockWorld,
    pos: [i32; 3],
    direction: Direction,
) -> Option<u16> {
    let (dx, dy, dz) = direction.step();
    world.block(pos[0] + dx, pos[1] + dy, pos[2] + dz)
}

/// Vanilla `BlockState.isFaceSturdy`: `state` can carry something on `face`.
pub(super) fn sturdy(state: u16, face: Direction) -> bool {
    FACES[usize::from(state)][0] >> face_index(face) & 1 != 0
}

/// Vanilla `Block.isFaceFull` of the collision shape: leaves count.
pub(super) fn full_face(state: u16, face: Direction) -> bool {
    FACES[usize::from(state)][1] >> face_index(face) & 1 != 0
}

/// Vanilla `BlockState.isCollisionShapeFullBlock`.
pub(super) fn full_block(state: u16) -> bool {
    FACES[usize::from(state)][1] == 0x3F
}

/// The sturdy faces and the full faces of every state, one bit each in [`face_index`] order.
static FACES: std::sync::LazyLock<Vec<[u8; 2]>> = std::sync::LazyLock::new(|| {
    (0..ferrite_data::blocks::STATE_COUNT as u16)
        .map(|state| {
            let full = SHAPE_ORDER
                .iter()
                .filter(|&&face| collision_covers(state, face, |_, _| true))
                .fold(0, |mask, &face| mask | 1 << face_index(face));
            // `getBlockSupportShape` is the collision shape, except for these.
            let sturdy = match block_name(state) {
                Some(name) if tagged("leaves", name) => 0,
                Some("mud" | "soul_sand") => 0b11_1111,
                // The support shape has one layer more than the collision shape.
                Some("snow") if property(state, "layers") == Some("8") => 0b11_1111,
                Some("snow") => full | 1 << face_index(Direction::Down),
                Some("chorus_flower") => 0,
                _ => full,
            };
            [sturdy, full]
        })
        .collect()
});

/// Vanilla `Block.canSupportCenter`: the support shape fills the middle 2x2 pixels of `face`.
pub(super) fn supports_center(state: u16, face: Direction) -> bool {
    match block_name(state) {
        Some(name) if tagged("leaves", name) => false,
        Some(name) if name.ends_with("_fence_gate") && face == Direction::Down => false,
        Some("chorus_flower") => true,
        Some(name) if name.ends_with("hanging_sign") => true,
        _ => sturdy(state, face) || collision_covers(state, face, |u, v| inner(u) && inner(v)),
    }
}

/// The middle two of the sixteen pixels.
fn inner(pixel: u8) -> bool {
    matches!(pixel, 7 | 8)
}

/// The only side from which a block looks whether it is still held (`updateShape`), for blocks
/// that ask for nothing else there.
pub(super) fn holder(state: u16) -> Option<Direction> {
    static TABLE: std::sync::LazyLock<Box<[Option<Direction>]>> = std::sync::LazyLock::new(|| {
        (0..ferrite_data::blocks::STATE_COUNT)
            .map(|state| holder_by_name(state as u16))
            .collect()
    });
    TABLE.get(usize::from(state)).copied().flatten()
}

fn holder_by_name(state: u16) -> Option<Direction> {
    let name = block_name(state)?;
    if name.ends_with("wall_torch")
        || name.ends_with("_wall_sign") && !name.ends_with("_hanging_sign")
        || matches!(name, "ladder" | "tripwire_hook")
    {
        return facing_of(state).map(Direction::opposite);
    }
    if name == "lever" || name.ends_with("_button") {
        return match property(state, "face") {
            Some("floor") => Some(Direction::Down),
            Some("ceiling") => Some(Direction::Up),
            _ => facing_of(state).map(Direction::opposite),
        };
    }
    let stands = matches!(
        name,
        "redstone_wire" | "repeater" | "comparator" | "flower_pot" | "cake"
    ) || name.ends_with("torch")
        || name.ends_with("_pressure_plate")
        || name.ends_with("candle_cake")
        || name.starts_with("potted_")
        || name.ends_with("_sign") && !name.contains("hanging")
        || name.ends_with("_banner") && !name.contains("wall");
    stands.then_some(Direction::Down)
}

fn facing_of(state: u16) -> Option<Direction> {
    let facing = property(state, "facing")?;
    SHAPE_ORDER
        .into_iter()
        .find(|&side| direction_key(side) == facing)
}

/// Vanilla `Block.canSupportRigidBlock`: the support shape fills the outer two pixels of the top.
pub(super) fn supports_rigid(state: u16) -> bool {
    static RIM: std::sync::LazyLock<Box<[bool]>> = std::sync::LazyLock::new(|| {
        let rim = |pixel: u8| !(2..14).contains(&pixel);
        (0..ferrite_data::blocks::STATE_COUNT)
            .map(|state| collision_covers(state as u16, Direction::Up, |u, v| rim(u) || rim(v)))
            .collect()
    });
    sturdy(state, Direction::Up)
        || RIM.get(usize::from(state)).copied().unwrap_or(false)
            && !block_name(state).is_some_and(|name| tagged("leaves", name))
}

/// Whether the collision boxes of `state` together cover the pixels of `face` in `asked`.
fn collision_covers(state: u16, face: Direction, asked: impl Fn(u8, u8) -> bool) -> bool {
    let (dx, dy, dz) = face.step();
    let step = [dx, dy, dz];
    let axis = step.iter().position(|&d| d != 0).unwrap_or(1);
    let [u, v] = [[1, 2], [0, 2], [0, 1]][axis];
    let boxes = block_props::collision_shape(state);
    let touching = |b: &&[f64; 6]| {
        if step[axis] > 0 {
            b[axis + 3] >= 1.0
        } else {
            b[axis] <= 0.0
        }
    };
    let covered = |cu: u8, cv: u8| {
        let (cu, cv) = ((f64::from(cu) + 0.5) / 16.0, (f64::from(cv) + 0.5) / 16.0);
        boxes
            .iter()
            .filter(touching)
            .any(|b| b[u] <= cu && cu <= b[u + 3] && b[v] <= cv && cv <= b[v + 3])
    };
    (0..16).all(|cu| (0..16).all(|cv| !asked(cu, cv) || covered(cu, cv)))
}

/// The neighbour in `direction` can carry something on the face pointing back at `pos`. An
/// unloaded chunk counts as sturdy so a region border never breaks another region's blocks.
fn face_sturdy(world: &impl BlockWorld, pos: [i32; 3], direction: Direction) -> bool {
    neighbor(world, pos, direction).is_none_or(|state| sturdy(state, direction.opposite()))
}

/// The solid part of vanilla's fence, pane and wall `connectsTo`: a full face towards the block,
/// unless `Block.isExceptionForConnection` names the neighbour. Leaves are never sturdy.
fn face_joins(neighbor_state: u16, name: &'static str, toward: Direction) -> bool {
    full_face(neighbor_state, toward.opposite())
        && !matches!(
            name,
            "barrier" | "carved_pumpkin" | "jack_o_lantern" | "melon" | "pumpkin"
        )
        && !tagged("leaves", name)
        && !tagged("shulker_boxes", name)
}

/// `FenceGateBlock.connectsToDirection`: a gate joins what stands at its two ends.
fn gate_joins(neighbor_state: u16, name: &'static str, toward: Direction) -> bool {
    name.ends_with("_fence_gate")
        && property(neighbor_state, "facing")
            .and_then(direction_of)
            .is_some_and(|facing| {
                let along_z = |d| matches!(d, Direction::North | Direction::South);
                along_z(facing) != along_z(toward)
            })
}

/// Whether the fence, pane or wall `name` joins `neighbor_state`, which lies `toward` it:
/// `FenceBlock.connectsTo`, `IronBarsBlock.attachsTo` and `WallBlock.connectsTo`.
fn joins(name: &'static str, neighbor_state: u16, toward: Direction) -> bool {
    let Some(other) = block_name(neighbor_state) else {
        return false;
    };
    if face_joins(neighbor_state, other, toward) {
        return true;
    }
    if is_fence(name) {
        // Wooden fences connect across wood types; nether brick fences only to themselves.
        return gate_joins(neighbor_state, other, toward)
            || is_fence(other) && tagged("wooden_fences", name) == tagged("wooden_fences", other);
    }
    is_pane(other) || is_wall(other) || is_wall(name) && gate_joins(neighbor_state, other, toward)
}

pub(super) const SIDES: [Direction; 4] = [
    Direction::North,
    Direction::East,
    Direction::South,
    Direction::West,
];

/// Whether the underside of `state` covers the rectangle `x0..x1` by `z0..z1`, in sixteenths.
fn underside_covers(state: u16, [x0, z0, x1, z1]: [u8; 4]) -> bool {
    let boxes = block_props::collision_shape(state);
    (x0..x1).all(|x| {
        (z0..z1).all(|z| {
            let (x, z) = ((f64::from(x) + 0.5) / 16.0, (f64::from(z) + 0.5) / 16.0);
            boxes
                .iter()
                .any(|b| b[1] <= 0.0 && b[0] <= x && x <= b[3] && b[2] <= z && z <= b[5])
        })
    })
}

/// `WallBlock.updateShape(level, state, topPos, topNeighbour, north, east, south, west)`: a
/// joined side is tall when the block above covers it, and the post goes when the wall runs
/// straight on with nothing resting on it. `joined` is in [`SIDES`] order.
fn wall_shape(state: u16, joined: [bool; 4], above: u16) -> Option<u16> {
    const SIDE_TESTS: [[u8; 4]; 4] = [[7, 0, 9, 9], [7, 7, 16, 9], [7, 7, 9, 16], [0, 7, 9, 9]];
    const POST_TEST: [u8; 4] = [7, 7, 9, 9];
    let mut sides = ["none"; 4];
    for (i, side) in sides.iter_mut().enumerate() {
        if joined[i] {
            *side = if underside_covers(above, SIDE_TESTS[i]) {
                "tall"
            } else {
                "low"
            };
        }
    }
    let [north, east, south, west] = joined;
    let above_name = block_name(above).unwrap_or("air");
    let below_post = is_wall(above_name) && property(above, "up") == Some("true");
    let ends_or_turns = joined == [false; 4] || north != south || east != west;
    let tall_through =
        sides[0] == "tall" && sides[2] == "tall" || sides[1] == "tall" && sides[3] == "tall";
    let carries = tagged("wall_post_override", above_name) || underside_covers(above, POST_TEST);
    let post = below_post || ends_or_turns || !tall_through && carries;
    let mut shaped = with_property(state, "up", if post { "true" } else { "false" })?;
    for (direction, side) in SIDES.into_iter().zip(sides) {
        shaped = with_property(shaped, direction_key(direction), side)?;
    }
    Some(shaped)
}

/// The sides a wall state is joined on, in [`SIDES`] order.
fn wall_joined(state: u16) -> [bool; 4] {
    SIDES.map(|direction| property(state, direction_key(direction)) != Some("none"))
}

/// The block above `pos`, with an unloaded one read as air.
fn above(world: &impl BlockWorld, pos: [i32; 3]) -> u16 {
    neighbor(world, pos, Direction::Up).unwrap_or_else(|| {
        ferrite_data::blocks::default_state("air").expect("vanilla has an air state")
    })
}

/// Adds the horizontal connections a fence, pane or wall has when placed at `pos`. This is the
/// placement half of vanilla's `getStateForPlacement`, which this server has no per-block hook
/// for; [`Updates::apply`] runs it for the block that changed. It only adds connections: a
/// state that already names one (an explicit `/setblock`, or a preserved waterlogged fence) is
/// left alone, and removing a connection is [`update_shape`]'s job when a neighbour changes.
pub fn shape_for_placement(state: u16, pos: [i32; 3], world: &impl BlockWorld) -> Option<u16> {
    let name = block_name(state)?;
    if !(is_fence(name) || is_pane(name) || is_wall(name)) {
        return None;
    }
    let mut shaped = state;
    let mut joined = wall_joined(state);
    for (i, direction) in SIDES.into_iter().enumerate() {
        let Some(neighbor_state) = neighbor(world, pos, direction) else {
            continue;
        };
        if !joins(name, neighbor_state, direction) {
            continue;
        }
        joined[i] = true;
        if !is_wall(name) {
            shaped = with_property(shaped, direction_key(direction), "true")?;
        }
    }
    if is_wall(name) {
        return wall_shape(state, joined, above(world, pos));
    }
    Some(shaped)
}

/// Vanilla `BlockState.updateShape` for the blocks this server models. `toward` is the
/// direction from `pos` (the neighbour being updated) back to the block that changed.
fn update_shape(
    state: u16,
    toward: Direction,
    neighbor_state: u16,
    pos: [i32; 3],
    world: &impl BlockWorld,
) -> Option<u16> {
    let name = block_name(state)?;
    let key = direction_key(toward);
    if is_fence(name) || is_pane(name) {
        if matches!(toward, Direction::Up | Direction::Down) {
            return None;
        }
        let value = if joins(name, neighbor_state, toward) {
            "true"
        } else {
            "false"
        };
        return with_property(state, key, value);
    }
    if is_wall(name) {
        if toward == Direction::Down {
            return None;
        }
        let mut joined = wall_joined(state);
        if let Some(side) = SIDES.iter().position(|&side| side == toward) {
            joined[side] = joins(name, neighbor_state, toward);
        }
        return wall_shape(state, joined, above(world, pos));
    }
    // `NoteBlock.updateShape`: only a vertical neighbour change redoes the instrument.
    if name == "note_block" && matches!(toward, Direction::Up | Direction::Down) {
        let air = ferrite_data::blocks::default_state("air").expect("vanilla has an air state");
        let above = world.block(pos[0], pos[1] + 1, pos[2]).unwrap_or(air);
        let below = world.block(pos[0], pos[1] - 1, pos[2]).unwrap_or(air);
        return super::redstone::note_block_instrument(state, above, below);
    }
    None
}

/// Vanilla `BushBlock.mayPlaceOn`: the block below is in `tag`.
fn may_place_on(world: &impl BlockWorld, pos: [i32; 3], tag: &'static str) -> bool {
    let Some(state) = neighbor(world, pos, Direction::Down) else {
        return true;
    };
    block_name(state).is_some_and(|name| tagged(tag, name))
}

/// Whether the block next to `pos` toward `side` can carry a torch or a lantern there.
fn centre_support(world: &impl BlockWorld, pos: [i32; 3], side: Direction) -> bool {
    neighbor(world, pos, side).is_none_or(|state| supports_center(state, side.opposite()))
}

/// Vanilla `WallTorchBlock.canSurvive` / `WallSignBlock.canSurvive`: the block behind the
/// horizontal facing holds the attachment.
fn wall_support(world: &impl BlockWorld, pos: [i32; 3], state: u16) -> bool {
    let Some(facing) = property(state, "facing").and_then(direction_of) else {
        return true;
    };
    face_sturdy(world, pos, facing.opposite())
}

/// Vanilla `TallFlowerBlock.canSurvive`: the upper half needs the lower half below it.
fn tall_half_survives(world: &impl BlockWorld, pos: [i32; 3], state: u16) -> bool {
    match property(state, "half") {
        Some("upper") => {
            let Some(below) = neighbor(world, pos, Direction::Down) else {
                return true;
            };
            block_name(below) == block_name(state)
        }
        _ => may_place_on(world, pos, "supports_vegetation"),
    }
}

/// Vanilla `VegetationBlock`/`BushBlock` ground check: the block below is tagged
/// `#minecraft:supports_vegetation` (grass block, dirt, farmland, moss, ...).
fn vegetation_ground(world: &impl BlockWorld, pos: [i32; 3]) -> bool {
    may_place_on(world, pos, "supports_vegetation")
}

/// Single-cell plants with no properties (`ShortGrassBlock`, `FernBlock`, dead/firefly bush,
/// sweet berry bush). They are the common case behind a floating plant when the grass block
/// beneath it is broken.
fn is_single_vegetation(name: &'static str) -> bool {
    matches!(
        name,
        "short_grass" | "fern" | "bush" | "firefly_bush" | "sweet_berry_bush"
    )
}

/// Two-cell plants whose halves must stay stacked (`DoublePlantBlock`).
fn is_double_vegetation(name: &'static str) -> bool {
    matches!(name, "tall_grass" | "large_fern" | "pitcher_plant")
}

/// Vanilla `canSurvive` of one block state at `pos`.
///
/// Unknown blocks survive: this framework only removes states whose vanilla class has an
/// explicit support rule.
pub fn can_survive(state: u16, pos: [i32; 3], world: &impl BlockWorld) -> bool {
    let Some(name) = block_name(state) else {
        return true;
    };
    if matches!(name, "farmland" | "dirt_path") {
        return neighbor(world, pos, Direction::Up).is_none_or(|above| stays_worked(name, above));
    }
    // TorchBlock / WallTorchBlock, including soul, redstone and copper variants.
    if name.ends_with("wall_torch") {
        return wall_support(world, pos, state);
    }
    if name == "torch" || name.ends_with("_torch") {
        return centre_support(world, pos, Direction::Down);
    }
    // LanternBlock: hanging lanterns hang from a ceiling, the rest stand on a floor. Only the
    // lanterns have the `hanging` property: `sea_lantern` and `jack_o_lantern` are full blocks.
    if name.ends_with("lantern") && property(state, "hanging").is_some() {
        return if property(state, "hanging") == Some("true") {
            centre_support(world, pos, Direction::Up)
        } else {
            centre_support(world, pos, Direction::Down)
        };
    }
    // DoorBlock: the upper half belongs to the lower half; the lower half needs solid ground.
    if tagged("doors", name) {
        return if property(state, "half") == Some("upper") {
            neighbor(world, pos, Direction::Down)
                .and_then(block_name)
                .is_some_and(|below| below == name)
        } else {
            face_sturdy(world, pos, Direction::Down)
        };
    }
    // TallFlowerBlock and DoublePlantBlock (sunflower, lilac, rose bush, peony, tall grass,
    // large fern, pitcher plant): the upper half needs the lower half below it, and the lower
    // half needs `#supports_vegetation`.
    if matches!(name, "sunflower" | "lilac" | "rose_bush" | "peony") || is_double_vegetation(name) {
        return tall_half_survives(world, pos, state);
    }
    // ShortGrassBlock / VegetationBlock / BushBlock (short grass, fern, dead bush, bush,
    // firefly bush, sweet berry bush).
    if is_single_vegetation(name) {
        return vegetation_ground(world, pos);
    }
    // DeadBushBlock / ShortDryGrassBlock / TallDryGrassBlock: sand, terracotta or
    // `#supports_vegetation` (`#minecraft:supports_dry_vegetation`).
    if matches!(name, "dead_bush" | "short_dry_grass" | "tall_dry_grass") {
        return may_place_on(world, pos, "supports_dry_vegetation");
    }
    // Hanging mangrove propagules attach to mangrove leaves above; planted ones use BushBlock.
    if name == "mangrove_propagule" && property(state, "hanging") == Some("true") {
        return neighbor(world, pos, Direction::Up)
            .and_then(block_name)
            .is_none_or(|above| above == "mangrove_leaves");
    }
    // FlowerBlock / SaplingBlock (BushBlock.mayPlaceOn).
    if tagged("small_flowers", name) || tagged("saplings", name) {
        return may_place_on(world, pos, "supports_vegetation");
    }
    // CropBlock.mayPlaceOn: only farmland supports crops.
    if tagged("crops", name) {
        return may_place_on(world, pos, "supports_crops");
    }
    // BaseRailBlock.canSurvive.
    if tagged("rails", name) {
        return neighbor(world, pos, Direction::Down).is_none_or(supports_rigid);
    }
    // `StandingSignBlock`, `WallSignBlock`, `BannerBlock` and `WallBannerBlock` ask for any solid
    // block, not for a full face.
    if tagged("wall_signs", name) || name.ends_with("wall_banner") {
        let behind = property(state, "facing")
            .and_then(direction_of)
            .map(Direction::opposite);
        return behind
            .and_then(|side| neighbor(world, pos, side))
            .is_none_or(is_solid);
    }
    if tagged("standing_signs", name) || name.ends_with("_banner") {
        return neighbor(world, pos, Direction::Down).is_none_or(is_solid);
    }
    // ButtonBlock.canSurvive, by its attach face.
    if tagged("buttons", name) {
        return match property(state, "face") {
            Some("ceiling") => face_sturdy(world, pos, Direction::Up),
            Some("wall") => wall_support(world, pos, state),
            _ => face_sturdy(world, pos, Direction::Down),
        };
    }
    // BasePressurePlateBlock.canSurvive.
    if tagged("pressure_plates", name) {
        return neighbor(world, pos, Direction::Down)
            .is_none_or(|below| supports_rigid(below) || supports_center(below, Direction::Up));
    }
    // RedStoneWireBlock.canSurvive.
    if name == "redstone_wire" {
        return neighbor(world, pos, Direction::Down).is_none_or(super::redstone::can_hold_wire);
    }
    // FrogspawnBlock.canSurvive: a water surface with no fluid in the spawn's own cell.
    if name == "frogspawn" {
        return frogspawn_survives(world, pos);
    }
    if drops_with_support(name) || name == "lever" {
        // Daylight is not known here: a mushroom counts as shaded.
        return generated_survives(name, state, pos, world, false);
    }
    held_survives(name, state, pos, world)
}

/// `canSurvive` of the blocks nothing but a player, a command or a neighbour can cut loose.
fn held_survives(name: &'static str, state: u16, pos: [i32; 3], world: &impl BlockWorld) -> bool {
    let at = |side| neighbor(world, pos, side);
    let below = || at(Direction::Down);
    let below_in = |tag: &'static str| {
        below().is_none_or(|state| block_name(state).is_some_and(|below| tagged(tag, below)))
    };
    let named = |side, wanted: &[&str]| {
        at(side)
            .and_then(block_name)
            .is_some_and(|found| wanted.contains(&found))
    };
    match name {
        "cake" => below().is_none_or(is_solid),
        _ if name.ends_with("candle_cake") => below().is_none_or(is_solid),
        "repeater" | "comparator" => below().is_none_or(supports_rigid),
        "amethyst_cluster"
        | "large_amethyst_bud"
        | "medium_amethyst_bud"
        | "small_amethyst_bud" => property(state, "facing")
            .and_then(direction_of)
            .is_none_or(|facing| face_sturdy(world, pos, facing.opposite())),
        _ if name.contains("coral") && !name.ends_with("_block") => {
            if name.ends_with("wall_fan") {
                wall_support(world, pos, state)
            } else {
                face_sturdy(world, pos, Direction::Down)
            }
        }
        // `SeaPickleBlock.mayPlaceOn`: anything with a top.
        _ if name == "candle" || name.ends_with("_candle") => {
            centre_support(world, pos, Direction::Down)
        }
        "cocoa" => property(state, "facing")
            .and_then(direction_of)
            .and_then(at)
            .and_then(block_name)
            .is_none_or(|trunk| tagged("supports_cocoa", trunk)),
        "sea_pickle" => below().is_none_or(|below| {
            sturdy(below, Direction::Up)
                || collision_covers(below, Direction::Up, |x, z| inner(x) && inner(z))
        }),
        "shelf_mushroom" | "tripwire_hook" => wall_support(world, pos, state),
        "nether_wart" => below_in("supports_nether_wart"),
        "red_shrub" => vegetation_ground(world, pos),
        "attached_melon_stem" | "melon_stem" => below_in("supports_melon_stem"),
        "attached_pumpkin_stem" | "pumpkin_stem" => below_in("supports_pumpkin_stem"),
        "bamboo" | "bamboo_sapling" => below_in("supports_bamboo"),
        "cactus" => {
            let crowded = SIDES.into_iter().any(|side| {
                at(side).is_some_and(|state| {
                    is_solid(state)
                        || block_props::get(state).fluid.is_some_and(|(kind, ..)| {
                            matches!(
                                kind,
                                block_props::FluidKind::Lava | block_props::FluidKind::FlowingLava
                            )
                        })
                })
            });
            !crowded
                && (named(Direction::Down, &["cactus"]) || below_in("supports_cactus"))
                && !named(Direction::Up, &["water", "lava"])
        }
        "cactus_flower" => {
            below_in("support_override_cactus_flower")
                || centre_support(world, pos, Direction::Down)
        }
        "sugar_cane" => {
            named(Direction::Down, &["sugar_cane"])
                || below_in("supports_sugar_cane")
                    && below().is_none_or(|_| {
                        let ground = [pos[0], pos[1] - 1, pos[2]];
                        SIDES.into_iter().any(|side| {
                            neighbor(world, ground, side).is_none_or(|state| {
                                block_props::get(state).fluid.is_some_and(|(kind, ..)| {
                                    matches!(
                                        kind,
                                        block_props::FluidKind::Water
                                            | block_props::FluidKind::FlowingWater
                                    )
                                }) || block_name(state).is_some_and(|name| {
                                    tagged("supports_sugar_cane_adjacently", name)
                                })
                            })
                        })
                    })
        }
        "big_dripleaf" => {
            named(Direction::Down, &["big_dripleaf", "big_dripleaf_stem"])
                || below_in("supports_big_dripleaf")
        }
        "big_dripleaf_stem" => {
            (named(Direction::Down, &["big_dripleaf_stem"]) || below_in("supports_big_dripleaf"))
                && at(Direction::Up).is_none_or(|above| {
                    matches!(
                        block_name(above),
                        Some("big_dripleaf" | "big_dripleaf_stem")
                    )
                })
        }
        "small_dripleaf" => {
            if property(state, "half") == Some("upper") {
                below().is_none_or(|below| {
                    block_name(below) == Some(name) && property(below, "half") == Some("lower")
                })
            } else {
                below_in("supports_small_dripleaf")
                    || property(state, "waterlogged") == Some("true")
                        && vegetation_ground(world, pos)
            }
        }
        "chorus_flower" => {
            if named(Direction::Down, &["chorus_plant"]) || below_in("supports_chorus_flower") {
                return true;
            }
            if !below().is_none_or(|state| block_props::get(state).is_air) {
                return false;
            }
            let sides: Vec<u16> = SIDES.into_iter().filter_map(at).collect();
            let plants = sides
                .iter()
                .filter(|&&state| block_name(state) == Some("chorus_plant"))
                .count();
            let open = sides
                .iter()
                .filter(|&&state| block_props::get(state).is_air)
                .count();
            plants == 1 && plants + open == sides.len()
        }
        "chorus_plant" => {
            let grows_on = |state: Option<u16>| {
                state.is_none_or(|state| {
                    block_name(state)
                        .is_some_and(|n| n == "chorus_plant" || tagged("supports_chorus_plant", n))
                })
            };
            let solid =
                |state: Option<u16>| state.is_some_and(|state| !block_props::get(state).is_air);
            let enclosed = solid(at(Direction::Up)) && solid(below());
            for side in SIDES {
                if named(side, &["chorus_plant"]) {
                    if enclosed {
                        return false;
                    }
                    let (dx, _, dz) = side.step();
                    if grows_on(world.block(pos[0] + dx, pos[1] - 1, pos[2] + dz)) {
                        return true;
                    }
                }
            }
            grows_on(below())
        }
        "bell" => match property(state, "attachment") {
            Some("floor") => face_sturdy(world, pos, Direction::Down),
            Some("ceiling") => centre_support(world, pos, Direction::Up),
            _ => property(state, "facing")
                .and_then(direction_of)
                .is_none_or(|facing| face_sturdy(world, pos, facing)),
        },
        "pale_hanging_moss" => at(Direction::Up).is_none_or(|above| {
            block_name(above) == Some(name) || full_face(above, Direction::Down)
        }),
        "hanging_roots" => face_sturdy(world, pos, Direction::Up),
        "spore_blossom" => centre_support(world, pos, Direction::Up),
        "twisting_vines" | "twisting_vines_plant" => {
            named(Direction::Down, &["twisting_vines", "twisting_vines_plant"])
                || face_sturdy(world, pos, Direction::Down)
        }
        "weeping_vines" | "weeping_vines_plant" => {
            named(Direction::Up, &["weeping_vines", "weeping_vines_plant"])
                || face_sturdy(world, pos, Direction::Up)
        }
        "cave_vines" | "cave_vines_plant" => {
            named(Direction::Up, &["cave_vines", "cave_vines_plant"])
                || face_sturdy(world, pos, Direction::Up)
        }
        "kelp" | "kelp_plant" => {
            named(Direction::Down, &["kelp", "kelp_plant"])
                || face_sturdy(world, pos, Direction::Down)
                    && !below()
                        .and_then(block_name)
                        .is_some_and(|n| tagged("cannot_support_kelp", n))
        }
        _ if name.ends_with("_hanging_sign") && !name.contains("_wall_") => {
            at(Direction::Up).is_none_or(|above| supports_center(above, Direction::Down))
        }
        _ if is_speleothem(name) => property(state, "vertical_direction")
            .and_then(direction_of)
            .is_none_or(|tip| {
                at(tip.opposite()).is_none_or(|behind| {
                    sturdy(behind, tip)
                        || ferrite_data::blocks::same_block(behind, state)
                            && property(behind, "vertical_direction")
                                == property(state, "vertical_direction")
                })
            }),
        "scaffolding" => scaffolding_distance(pos, world) < 7,
        _ => true,
    }
}

/// The world for code that looks at a portal frame without lighting it.
struct Still<'a, W>(&'a W);

impl<W: BlockWorld> super::portal::PortalWorld for Still<'_, W> {
    fn block(&self, x: i32, y: i32, z: i32) -> Option<u16> {
        self.0.block(x, y, z)
    }
    fn set_block(&self, _x: i32, _y: i32, _z: i32, _state: u16) -> bool {
        false
    }
}

/// The dead block a living coral turns into when no water touches it
/// (`CoralBlock.scanForWater`, `BaseCoralPlantTypeBlock.scanForWater`).
pub fn dies_dry(state: u16, pos: [i32; 3], world: &impl BlockWorld) -> Option<u16> {
    let name = block_name(state)?;
    if !name.contains("coral") || name.starts_with("dead_") {
        return None;
    }
    let is_block = name.ends_with("_block");
    let wet = !is_block && property(state, "waterlogged") == Some("true")
        || SHAPE_ORDER.iter().any(|&side| {
            neighbor(world, pos, side).is_none_or(|beside| {
                matches!(
                    ferrite_data::block_props::get(beside).fluid,
                    Some((
                        ferrite_data::block_props::FluidKind::Water
                            | ferrite_data::block_props::FluidKind::FlowingWater,
                        ..
                    ))
                )
            })
        });
    if wet {
        return None;
    }
    let dead = format!("dead_{name}");
    if is_block {
        return ferrite_data::blocks::default_state(&dead);
    }
    let mut props = vec![("waterlogged", "false")];
    props.extend(property(state, "facing").map(|facing| ("facing", facing)));
    ferrite_data::blocks::state_id(&dead, &props)
}

/// The values of a `distance` property.
const FAR: [&str; 8] = ["0", "1", "2", "3", "4", "5", "6", "7"];

/// `ScaffoldingBlock.getDistance`: how far the nearest ground is along the scaffolding.
pub(super) fn scaffolding_distance(pos: [i32; 3], world: &impl BlockWorld) -> u8 {
    let reach = |state: u16| {
        (block_name(state) == Some("scaffolding"))
            .then(|| property(state, "distance")?.parse::<u8>().ok())
            .flatten()
    };
    let Some(below) = neighbor(world, pos, Direction::Down) else {
        return 0;
    };
    let mut distance = match reach(below) {
        Some(distance) => distance,
        None if sturdy(below, Direction::Up) => return 0,
        None => 7,
    };
    for side in SIDES {
        if let Some(beside) = neighbor(world, pos, side).and_then(reach) {
            distance = distance.min(beside + 1);
        }
    }
    distance
}

/// `ScaffoldingBlock.tick`: the scaffolding at `pos` with the distance and foot it has now.
pub(super) fn scaffolding_shape(state: u16, pos: [i32; 3], world: &impl BlockWorld) -> u16 {
    let distance = scaffolding_distance(pos, world);
    let stacked = neighbor(world, pos, Direction::Down).and_then(block_name) == Some("scaffolding");
    let bottom = if distance > 0 && !stacked {
        "true"
    } else {
        "false"
    };
    with_property(state, "distance", FAR[usize::from(distance.min(7))])
        .and_then(|state| with_property(state, "bottom", bottom))
        .unwrap_or(state)
}

/// `LeavesBlock.getOptionalDistanceAt`: how far a block is from the nearest log.
fn log_distance(state: u16) -> Option<u8> {
    if block_name(state).is_some_and(|name| tagged("prevents_nearby_leaf_decay", name)) {
        return Some(0);
    }
    property(state, "distance")?.parse().ok()
}

/// `LeavesBlock.updateDistance`.
pub(super) fn leaves_shape(state: u16, pos: [i32; 3], world: &impl BlockWorld) -> u16 {
    let near = SHAPE_ORDER
        .into_iter()
        .filter_map(|side| log_distance(neighbor(world, pos, side)?))
        .map(|distance| distance + 1)
        .min()
        .unwrap_or(7)
        .min(7);
    with_property(state, "distance", FAR[usize::from(near)]).unwrap_or(state)
}

/// Still water or a bubble column: what a column can stand in (`BubbleColumnBlock.canOccupy`).
fn is_bubble_cell(state: u16) -> bool {
    static CELLS: std::sync::OnceLock<Vec<u16>> = std::sync::OnceLock::new();
    CELLS
        .get_or_init(|| {
            ["true", "false"]
                .iter()
                .filter_map(|drag| {
                    ferrite_data::blocks::state_id("bubble_column", &[("drag", drag)])
                })
                .chain(ferrite_data::blocks::default_state("water"))
                .collect()
        })
        .contains(&state)
}

/// Whether `state` is the block of still water.
pub(super) fn is_still_water(state: u32) -> bool {
    static WATER: std::sync::OnceLock<Option<u16>> = std::sync::OnceLock::new();
    WATER
        .get_or_init(|| ferrite_data::blocks::default_state("water"))
        .is_some_and(|water| u32::from(water) == state)
}

/// Whether the block below `pos` makes the still water there rise or sink.
pub(super) fn feeds_bubbles(pos: [i32; 3], world: &impl BlockWorld) -> bool {
    neighbor(world, pos, Direction::Down)
        .and_then(block_name)
        .is_some_and(|name| {
            tagged("enables_bubble_column_push_up", name)
                || tagged("enables_bubble_column_drag_down", name)
        })
}

/// `BubbleColumnBlock.updateColumn` from `pos` up: the cells to write, lowest first.
pub(super) fn bubble_column(
    pos: [i32; 3],
    world: &impl BlockWorld,
) -> Option<Vec<([i32; 3], u16)>> {
    let state = world.block(pos[0], pos[1], pos[2])?;
    if !is_bubble_cell(state) {
        return None;
    }
    let below = neighbor(world, pos, Direction::Down)?;
    let name = block_name(below)?;
    let drags = |drag| ferrite_data::blocks::state_id("bubble_column", &[("drag", drag)]);
    let next = if name == "bubble_column" {
        below
    } else if tagged("enables_bubble_column_push_up", name) {
        drags("false")?
    } else if tagged("enables_bubble_column_drag_down", name) {
        drags("true")?
    } else {
        ferrite_data::blocks::default_state("water")?
    };
    let mut cells = Vec::new();
    if next != state {
        cells.push((pos, next));
    }
    for y in pos[1] + 1.. {
        match world.block(pos[0], y, pos[2]) {
            Some(above) if above != next && is_bubble_cell(above) => {
                cells.push(([pos[0], y, pos[2]], next));
            }
            _ => break,
        }
    }
    Some(cells)
}

/// The tick a block asks for when the block that lies `toward` changes, or when it was itself
/// set (`None`): the `scheduleTick` calls of `updateShape`, `onPlace` and `neighborChanged` of the
/// blocks that only act in that tick.
fn tick_asked(
    state: u16,
    toward: Option<Direction>,
    pos: [i32; 3],
    world: &impl BlockWorld,
) -> Option<u32> {
    let name = block_name(state)?;
    if is_bubble_cell(state) {
        if name == "water" {
            return feeds_bubbles(pos, world).then_some(20);
        }
        let above = || neighbor(world, pos, Direction::Up);
        let asks = match toward {
            Some(Direction::Down) => true,
            Some(Direction::Up)
                if above().is_some_and(|above| {
                    block_name(above) == Some("water") && is_bubble_cell(above)
                }) =>
            {
                true
            }
            _ => !survives_where_set(state, pos, world),
        };
        return asks.then_some(5);
    }
    if name == "scaffolding" {
        return Some(1);
    }
    if tagged("leaves", name) {
        let distance = neighbor(world, pos, toward?)
            .and_then(log_distance)
            .unwrap_or(7)
            + 1;
        return (distance != 1 || log_distance(state) != Some(distance)).then_some(1);
    }
    if is_speleothem(name) && held_side(name, state) == toward && !can_survive(state, pos, world) {
        return Some(if toward == Some(Direction::Up) { 2 } else { 1 });
    }
    None
}

/// `Block.updateFromNeighbourShapes`: what a block becomes where it is put, air when it breaks.
pub(super) fn settled_shape(state: u16, pos: [i32; 3], world: &impl BlockWorld) -> u16 {
    let mut state = state;
    for toward in SHAPE_ORDER {
        if let Some(beside) = neighbor(world, pos, toward) {
            state = live_shape(state, toward, beside, pos, world);
        }
    }
    state
}

/// Blocks that never do anything when a shape beside them changes. Not all of them are here:
/// these are the ones that stand beside redstone, so that a pulse passes them quickly.
fn is_plain(state: u16) -> bool {
    static TABLE: std::sync::LazyLock<Box<[bool]>> = std::sync::LazyLock::new(|| {
        let plain = |name: &'static str| {
            matches!(
                name,
                "air"
                    | "cave_air"
                    | "void_air"
                    | "stone"
                    | "cobblestone"
                    | "smooth_stone"
                    | "deepslate"
                    | "obsidian"
                    | "bedrock"
                    | "barrier"
                    | "glass"
                    | "quartz_block"
                    | "iron_block"
                    | "slime_block"
                    | "honey_block"
                    | "redstone_block"
                    | "redstone_lamp"
                    | "target"
                    | "tnt"
                    | "piston"
                    | "sticky_piston"
                    | "observer"
                    | "dispenser"
                    | "dropper"
                    | "crafter"
                    | "hopper"
            ) || name.ends_with("_planks")
                || name.ends_with("_wool")
                || name.ends_with("_concrete")
                || name.ends_with("terracotta")
                || name.ends_with("_stained_glass")
                || name.ends_with("copper_bulb")
        };
        (0..ferrite_data::blocks::STATE_COUNT)
            .map(|state| block_name(state as u16).is_some_and(plain))
            .collect()
    });
    TABLE.get(usize::from(state)).copied().unwrap_or(false)
}

fn toward_is_no_matter(state: u16, toward: Direction) -> bool {
    holder(state).is_some_and(|held| held != toward)
}

/// `BlockState.updateShape` in a running world: [`generated_shape`] plus the blocks that only
/// a change around them cuts loose. The result is air when the block breaks.
fn live_shape(
    state: u16,
    toward: Direction,
    neighbor_state: u16,
    pos: [i32; 3],
    world: &impl BlockWorld,
) -> u16 {
    const AIR: u16 = 0;
    let Some(name) = block_name(state) else {
        return state;
    };
    if toward_is_no_matter(state, toward) {
        return state;
    }
    // `PistonHeadBlock.canSurvive`.
    if name == "piston_head" {
        let behind = facing_of(state).map(Direction::opposite);
        let fits = || {
            block_name(neighbor_state) == Some("moving_piston")
                && facing_of(neighbor_state) == facing_of(state)
                || super::piston::piston(neighbor_state).is_some_and(|(front, sticky, extended)| {
                    extended
                        && Some(front) == facing_of(state)
                        && sticky == (property(state, "type") == Some("sticky"))
                })
        };
        return if behind == Some(toward) && !fits() {
            AIR
        } else {
            state
        };
    }
    // Rails ask what they lie on only when they are told of a change.
    if tagged("rails", name) {
        return state;
    }
    // Scaffolding and leaves work out how far they are in a tick of their own.
    if name == "scaffolding" || tagged("leaves", name) || is_bubble_cell(state) {
        return state;
    }
    if is_speleothem(name)
        && held_side(name, state) == Some(toward)
        && !can_survive(state, pos, world)
    {
        return state;
    }
    // `RedStoneWireBlock.neighborChanged` asks on every change around it.
    if name == "redstone_wire" && !can_survive(state, pos, world) {
        return AIR;
    }
    // `MultifaceBlock.updateShape`: one without faces is gone.
    if is_multiface(name)
        && !SHAPE_ORDER
            .iter()
            .any(|&side| property(state, direction_key(side)) == Some("true"))
    {
        return AIR;
    }
    // `FireBlock.updateShape`, `SoulFireBlock.updateShape`.
    if matches!(name, "fire" | "soul_fire") {
        if !survives_where_set(state, pos, world) {
            return AIR;
        }
        if name == "fire" {
            let block = |[x, y, z]: [i32; 3]| world.block(pos[0] + x, pos[1] + y, pos[2] + z);
            return super::fire::shaped(super::fire::age(state), block).unwrap_or(state);
        }
    }
    // `NetherPortalBlock.updateShape`: a portal goes out with its frame.
    if name == "nether_portal" {
        let axis = property(state, "axis").unwrap_or("x");
        let across = match toward {
            Direction::Up | Direction::Down => false,
            Direction::East | Direction::West => axis != "x",
            Direction::North | Direction::South => axis != "z",
        };
        if !across
            && block_name(neighbor_state) != Some(name)
            && !super::portal::is_complete(&Still(world), pos, axis)
        {
            return AIR;
        }
        return state;
    }
    // Crops keep their light here, mushrooms their shade.
    let bright = tagged("crops", name) || name == "pitcher_crop" || name == "torchflower_crop";
    let shaped = if shape_reacts(state) {
        generated_shape(state, toward, neighbor_state, pos, world, bright)
    } else {
        update_shape(state, toward, neighbor_state, pos, world).unwrap_or(state)
    };
    if shaped == AIR || drops_when_updated(name) || tagged("doors", name) {
        return shaped;
    }
    let state = match name {
        "attached_melon_stem" | "attached_pumpkin_stem" => {
            // The fruit is gone: the stem stands up again.
            let (fruit, stem) = if name == "attached_melon_stem" {
                ("melon", "melon_stem")
            } else {
                ("pumpkin", "pumpkin_stem")
            };
            if property(state, "facing") == Some(direction_key(toward))
                && block_name(neighbor_state) != Some(fruit)
            {
                ferrite_data::blocks::default_state(stem)
                    .and_then(|stem| with_property(stem, "age", "7"))
                    .unwrap_or(state)
            } else {
                state
            }
        }
        "tripwire" if !matches!(toward, Direction::Up | Direction::Down) => {
            let joined = tripwire_joins(neighbor_state, toward);
            with_property(
                state,
                direction_key(toward),
                if joined { "true" } else { "false" },
            )
            .unwrap_or(state)
        }
        // `HugeMushroomBlock.updateShape`: only ever closes a side.
        "brown_mushroom_block" | "red_mushroom_block" | "mushroom_stem"
            if ferrite_data::blocks::same_block(state, neighbor_state) =>
        {
            with_property(state, direction_key(toward), "false").unwrap_or(state)
        }
        "bamboo_sapling"
            if toward == Direction::Up && block_name(neighbor_state) == Some("bamboo") =>
        {
            ferrite_data::blocks::default_state("bamboo").unwrap_or(state)
        }
        "bamboo"
            if toward == Direction::Up
                && block_name(neighbor_state) == Some(name)
                && property(state, "age") == Some("0")
                && property(neighbor_state, "age") == Some("1") =>
        {
            with_property(state, "age", "1").unwrap_or(state)
        }
        // `GrowingPlantHeadBlock.updateShape`: a tip that is grown over becomes stem.
        "kelp" | "twisting_vines" | "weeping_vines" | "cave_vines" => {
            let stem = match name {
                "kelp" => "kelp_plant",
                "twisting_vines" => "twisting_vines_plant",
                "weeping_vines" => "weeping_vines_plant",
                _ => "cave_vines_plant",
            };
            let grown = growing_plant(stem).is_some_and(|(_, way)| way == toward)
                && block_name(neighbor_state).is_some_and(|n| n == name || n == stem);
            if grown {
                ferrite_data::blocks::default_state(stem)
                    .and_then(|stem| match property(state, "berries") {
                        Some(berries) => with_property(stem, "berries", berries),
                        None => Some(stem),
                    })
                    .unwrap_or(state)
            } else {
                shaped
            }
        }
        "big_dripleaf"
            if toward == Direction::Up && block_name(neighbor_state) == Some("big_dripleaf") =>
        {
            ferrite_data::blocks::default_state("big_dripleaf_stem")
                .and_then(|stem| with_property(stem, "facing", property(state, "facing")?))
                .and_then(|stem| {
                    with_property(stem, "waterlogged", property(state, "waterlogged")?)
                })
                .unwrap_or(state)
        }
        "chorus_plant" => {
            let joined = block_name(neighbor_state).is_some_and(|n| {
                matches!(n, "chorus_plant" | "chorus_flower")
                    || toward == Direction::Down && tagged("supports_chorus_plant", n)
            });
            with_property(
                state,
                direction_key(toward),
                if joined { "true" } else { "false" },
            )
            .unwrap_or(state)
        }
        "small_dripleaf"
            if property(state, "half") == Some("lower")
                && toward == Direction::Up
                && block_name(neighbor_state) != Some(name) =>
        {
            return AIR;
        }
        _ => shaped,
    };
    let checked = held_side(name, state).is_none_or(|side| side == toward);
    if checked && !can_survive(state, pos, world) {
        return AIR;
    }
    state
}

/// `TripWireBlock.shouldConnectTo`.
fn tripwire_joins(beside: u16, toward: Direction) -> bool {
    match block_name(beside) {
        Some("tripwire") => true,
        Some("tripwire_hook") => {
            property(beside, "facing") == Some(direction_key(toward.opposite()))
        }
        _ => false,
    }
}

/// `MultifaceBlock.canAttachTo` for the block that lies `toward`.
pub(super) fn face_supports_multiface(beside: u16, toward: Direction) -> bool {
    sturdy(beside, toward.opposite()) || full_face(beside, toward.opposite())
}

/// `SpeleothemBlock.calculateSpeleothemThickness` of a spike that is being placed; two tips that
/// meet grow together when `merges`.
pub(super) fn tip_shape(state: u16, pos: [i32; 3], world: &impl BlockWorld, merges: bool) -> u16 {
    let Some(tip) = property(state, "vertical_direction").and_then(direction_of) else {
        return state;
    };
    let meets = neighbor(world, pos, tip).is_some_and(|ahead| {
        ferrite_data::blocks::same_block(ahead, state)
            && property(ahead, "vertical_direction") == Some(direction_key(tip.opposite()))
    });
    let state = speleothem_shape(state, tip, pos, world);
    if merges && meets {
        return with_property(state, "thickness", "tip_merge").unwrap_or(state);
    }
    state
}

/// The part of `Block.getStateForPlacement` that joins a block to those around it.
pub(super) fn placed_shape(state: u16, pos: [i32; 3], world: &impl BlockWorld) -> u16 {
    let Some(name) = block_name(state) else {
        return state;
    };
    let beside = |side| neighbor(world, pos, side);
    let joined = |state, sides: &[Direction], joins: &dyn Fn(u16, Direction) -> bool| {
        sides.iter().fold(state, |state, &side| {
            let value = if beside(side).is_some_and(|beside| joins(beside, side)) {
                "true"
            } else {
                "false"
            };
            with_property(state, direction_key(side), value).unwrap_or(state)
        })
    };
    if let Some(shaped) = shape_for_placement(state, pos, world) {
        return shaped;
    }
    if is_stairs(state) {
        return stairs_shape(state, pos, world);
    }
    if tagged("leaves", name) {
        return leaves_shape(state, pos, world);
    }
    match name {
        "scaffolding" => scaffolding_shape(state, pos, world),
        "chorus_plant" => joined(state, &SHAPE_ORDER, &|beside, side| {
            block_name(beside).is_some_and(|n| {
                matches!(n, "chorus_plant" | "chorus_flower")
                    || side == Direction::Down && tagged("supports_chorus_plant", n)
            })
        }),
        "tripwire" => joined(state, &SIDES, &tripwire_joins),
        "brown_mushroom_block" | "red_mushroom_block" | "mushroom_stem" => {
            joined(state, &SHAPE_ORDER, &|beside, _| {
                !ferrite_data::blocks::same_block(beside, state)
            })
        }
        "pale_moss_carpet" => pale_moss_carpet_shape(state, pos, world),
        _ if tagged("fence_gates", name) => {
            let Some(facing) = property(state, "facing").and_then(direction_of) else {
                return state;
            };
            let low = [clockwise(facing), clockwise(facing).opposite()]
                .into_iter()
                .any(|side| beside(side).and_then(block_name).is_some_and(is_wall));
            with_property(state, "in_wall", if low { "true" } else { "false" }).unwrap_or(state)
        }
        _ if property(state, "snowy").is_some() => {
            let snowy = beside(Direction::Up)
                .and_then(block_name)
                .is_some_and(|n| tagged("snow", n));
            with_property(state, "snowy", if snowy { "true" } else { "false" }).unwrap_or(state)
        }
        _ => state,
    }
}

/// [`support_side`] of the blocks of [`held_survives`] and the lanterns.
fn held_side(name: &'static str, state: u16) -> Option<Direction> {
    match name {
        "cake" | "big_dripleaf" => Some(Direction::Down),
        "shelf_mushroom" | "tripwire_hook" => property(state, "facing")
            .and_then(direction_of)
            .map(Direction::opposite),
        _ if name.ends_with("candle_cake") => Some(Direction::Down),
        "hanging_roots" | "spore_blossom" => Some(Direction::Up),
        "amethyst_cluster"
        | "large_amethyst_bud"
        | "medium_amethyst_bud"
        | "small_amethyst_bud" => property(state, "facing")
            .and_then(direction_of)
            .map(Direction::opposite),
        "bell" => match property(state, "attachment") {
            Some("floor") => Some(Direction::Down),
            Some("ceiling") => Some(Direction::Up),
            _ => property(state, "facing").and_then(direction_of),
        },
        _ if name.ends_with("coral_wall_fan") => property(state, "facing")
            .and_then(direction_of)
            .map(Direction::opposite),
        _ if name.contains("coral") => Some(Direction::Down),
        _ if name.ends_with("_hanging_sign") => Some(Direction::Up),
        _ if is_speleothem(name) => property(state, "vertical_direction")
            .and_then(direction_of)
            .map(Direction::opposite),
        _ if name.ends_with("lantern") => Some(if property(state, "hanging") == Some("true") {
            Direction::Up
        } else {
            Direction::Down
        }),
        _ => None,
    }
}

/// Vanilla `FrogspawnBlock.canSurvive`: the block below is water (`#supports_frogspawn`, whose
/// fluid tag is `minecraft:water`) and the spawn's own cell holds no fluid. The block tag is
/// empty in 26.3, so only the fluid half applies.
fn frogspawn_survives(world: &impl BlockWorld, pos: [i32; 3]) -> bool {
    let Some(here) = world.block(pos[0], pos[1], pos[2]) else {
        return true;
    };
    if block_props::get(here).fluid.is_some() {
        return false;
    }
    let Some(below) = neighbor(world, pos, Direction::Down) else {
        return true;
    };
    matches!(
        block_props::get(below).fluid,
        Some((
            block_props::FluidKind::Water | block_props::FluidKind::FlowingWater,
            _,
            _
        ))
    )
}

/// `MultifaceBlock.updateShape` and `VineBlock.updateShape` blocks: thin blocks whose `true`
/// sides each hang on the neighbour there.
fn is_multiface(name: &'static str) -> bool {
    matches!(name, "glow_lichen" | "sculk_vein" | "resin_clump")
}

/// Plants and layers whose `updateShape` turns them to air as soon as `canSurvive` fails.
/// Sugar cane, cactus and bamboo are missing on purpose: they only schedule a tick.
pub(in crate::game) fn drops_with_support(name: &'static str) -> bool {
    is_single_vegetation(name)
        || is_double_vegetation(name)
        || tagged("small_flowers", name)
        || tagged("saplings", name)
        || name.ends_with("_carpet")
        || matches!(
            name,
            "sunflower"
                | "lilac"
                | "rose_bush"
                | "peony"
                | "dead_bush"
                | "short_dry_grass"
                | "tall_dry_grass"
                | "leaf_litter"
                | "pink_petals"
                | "wildflowers"
                | "brown_mushroom"
                | "red_mushroom"
                | "azalea"
                | "flowering_azalea"
                | "crimson_roots"
                | "warped_roots"
                | "nether_sprouts"
                | "crimson_fungus"
                | "warped_fungus"
                | "lily_pad"
                | "snow"
                | "ladder"
        )
}

/// `SnowLayerBlock.canSurvive` for the block below.
pub(in crate::game) fn holds_snow(below: u16) -> bool {
    let name = block_name(below).unwrap_or("air");
    !tagged("cannot_support_snow_layer", name)
        && (tagged("support_override_snow_layer", name)
            || full_face(below, Direction::Up)
            || name == "snow" && property(below, "layers") == Some("8"))
}

/// `BlockState.isSolid`.
pub(super) fn is_solid(state: u16) -> bool {
    // `blocksMotion` is `isSolid` without these two.
    ferrite_data::block_props::get(state).blocks_motion
        || ferrite_data::blocks::state(state).is_some_and(|(name, _)| {
            matches!(name, "minecraft:cobweb" | "minecraft:bamboo_sapling")
        })
}

/// `canSurvive` of the blocks of [`drops_with_support`]; `bright` is
/// `getRawBrightness(pos, 0) >= 13`, which only mushrooms ask for.
fn generated_survives(
    name: &'static str,
    state: u16,
    pos: [i32; 3],
    world: &impl BlockWorld,
    bright: bool,
) -> bool {
    let below = || neighbor(world, pos, Direction::Down);
    match name {
        "leaf_litter" => face_sturdy(world, pos, Direction::Down),
        "pink_petals" | "wildflowers" => vegetation_ground(world, pos),
        "brown_mushroom" | "red_mushroom" => below().is_none_or(|state| {
            block_name(state).is_some_and(|n| tagged("overrides_mushroom_light_requirement", n))
                || !bright && block_props::get(state).is_solid_render
        }),
        // A crop needs light, and there is none before a chunk is lit.
        "wheat" | "carrots" | "potatoes" | "beetroots" | "torchflower_crop" | "pitcher_crop" => {
            bright && can_survive(state, pos, world)
        }
        "azalea" | "flowering_azalea" => may_place_on(world, pos, "supports_azalea"),
        "crimson_roots" => may_place_on(world, pos, "supports_crimson_roots"),
        "warped_roots" => may_place_on(world, pos, "supports_warped_roots"),
        "nether_sprouts" => may_place_on(world, pos, "supports_nether_sprouts"),
        "crimson_fungus" => may_place_on(world, pos, "supports_crimson_fungus"),
        "warped_fungus" => may_place_on(world, pos, "supports_warped_fungus"),
        "lily_pad" => below().is_none_or(|state| {
            block_props::get(state).fluid.is_some_and(|(kind, ..)| {
                matches!(
                    kind,
                    block_props::FluidKind::Water | block_props::FluidKind::FlowingWater
                )
            }) || block_name(state).is_some_and(|n| tagged("supports_lily_pad", n))
        }),
        "snow" => below().is_none_or(holds_snow),
        "ladder" => wall_support(world, pos, state),
        "lever" => match property(state, "face") {
            Some("ceiling") => face_sturdy(world, pos, Direction::Up),
            Some("wall") => wall_support(world, pos, state),
            _ => face_sturdy(world, pos, Direction::Down),
        },
        // `SeagrassBlock` and `TallSeagrassBlock`.
        "seagrass" | "tall_seagrass" if property(state, "half") != Some("upper") => below()
            .is_none_or(|state| {
                sturdy(state, Direction::Up)
                    && !block_name(state).is_some_and(|n| tagged("cannot_support_seagrass", n))
            }),
        "tall_seagrass" => below().is_none_or(|below| {
            block_name(below) == Some(name) && property(below, "half") == Some("lower")
        }),
        _ if name.ends_with("_carpet") => {
            below().is_none_or(|state| !block_props::get(state).is_air)
        }
        _ => can_survive(state, pos, world),
    }
}

/// The other blocks that go with their support, or with the other half of their plant.
fn drops_when_updated(name: &'static str) -> bool {
    drops_with_support(name)
        || name.ends_with("torch")
        || name.ends_with("_banner")
        || tagged("signs", name)
        || tagged("buttons", name)
        || tagged("pressure_plates", name)
        || tagged("crops", name)
        || matches!(
            name,
            "seagrass" | "tall_seagrass" | "lever" | "redstone_wire"
        )
}

/// The only side whose updates make a block look for its support, `None` when all of them do.
fn support_side(name: &'static str, state: u16) -> Option<Direction> {
    let behind = || {
        property(state, "facing")
            .and_then(direction_of)
            .map(Direction::opposite)
    };
    if name == "lever" || tagged("buttons", name) {
        return match property(state, "face") {
            Some("ceiling") => Some(Direction::Up),
            Some("wall") => behind(),
            _ => Some(Direction::Down),
        };
    }
    if name == "ladder"
        || name.ends_with("wall_torch")
        || name.ends_with("wall_banner")
        || tagged("wall_signs", name)
    {
        return behind();
    }
    (name.ends_with("torch")
        || name.ends_with("_banner")
        || name == "redstone_wire"
        || tagged("standing_signs", name)
        || tagged("pressure_plates", name))
    .then_some(Direction::Down)
}

fn is_chest(name: &'static str) -> bool {
    name.ends_with("chest") && name != "ender_chest"
}

pub(super) fn clockwise(facing: Direction) -> Direction {
    match facing {
        Direction::North => Direction::East,
        Direction::East => Direction::South,
        Direction::South => Direction::West,
        _ => Direction::North,
    }
}

/// `ChestBlock.updateShape`: the halves of a double chest find and lose each other. Copper chests
/// of any age and wax pair up, and the older half of a pair becomes the block of the other.
fn chest_shape(state: u16, toward: Direction, beside: u16) -> u16 {
    let connects = |state| {
        let facing = property(state, "facing").and_then(direction_of)?;
        match property(state, "type")? {
            "left" => Some(clockwise(facing)),
            "right" => Some(clockwise(facing).opposite()),
            _ => None,
        }
    };
    let copper = |state| block_name(state).is_some_and(|name| tagged("copper_chests", name));
    let double = connects(state);
    let shaped =
        if ferrite_data::blocks::same_block(state, beside) || copper(state) && copper(beside) {
            if double.is_none()
                && property(state, "facing") == property(beside, "facing")
                && connects(beside) == Some(toward.opposite())
            {
                let half = if property(beside, "type") == Some("left") {
                    "right"
                } else {
                    "left"
                };
                with_property(state, "type", half).unwrap_or(state)
            } else {
                state
            }
        } else if double == Some(toward) {
            with_property(state, "type", "single").unwrap_or(state)
        } else {
            state
        };
    if copper(state) && copper(beside) && connects(shaped) == Some(toward) {
        return ferrite_data::blocks::state(beside)
            .zip(ferrite_data::blocks::state(shaped))
            .and_then(|((other, _), (_, props))| ferrite_data::blocks::state_id(other, props))
            .unwrap_or(shaped);
    }
    shaped
}

/// Whether [`generated_shape`] can change `state`: everything else skips the update.
pub(in crate::game) fn shape_reacts(state: u16) -> bool {
    static TABLE: std::sync::LazyLock<Vec<bool>> = std::sync::LazyLock::new(|| {
        (0..ferrite_data::blocks::STATE_COUNT as u16)
            .map(|state| {
                block_name(state).is_some_and(|name| {
                    is_fence(name)
                        || growing_plant(name).is_some()
                        || is_pane(name)
                        || is_wall(name)
                        || is_stairs(state)
                        || is_multiface(name)
                        || matches!(
                            name,
                            "vine" | "cocoa" | "pale_hanging_moss" | "pale_moss_carpet"
                        )
                        || property(state, "snowy").is_some()
                        || is_speleothem(name)
                        || drops_when_updated(name)
                        || tagged("doors", name)
                        || tagged("beds", name)
                        || tagged("fence_gates", name)
                        || is_chest(name)
                })
            })
            .collect()
    });
    TABLE[usize::from(state)]
}

/// `BlockState.updateShape` for the blocks world generation leaves behind: `toward` leads from
/// `pos` to the neighbour holding `neighbor_state`.
pub(in crate::game) fn generated_shape(
    state: u16,
    toward: Direction,
    neighbor_state: u16,
    pos: [i32; 3],
    world: &impl BlockWorld,
    bright: bool,
) -> u16 {
    const AIR: u16 = 0;
    let Some(name) = block_name(state) else {
        return state;
    };
    let key = direction_key(toward);
    let vertical = matches!(toward, Direction::Up | Direction::Down);
    if is_multiface(name) {
        let faces = |state| {
            SHAPE_ORDER
                .iter()
                .any(|&side| property(state, direction_key(side)) == Some("true"))
        };
        if property(state, key) != Some("true") || full_face(neighbor_state, toward.opposite()) {
            return state;
        }
        let less = with_property(state, key, "false").unwrap_or(AIR);
        if faces(less) {
            return less;
        }
        return if property(state, "waterlogged") == Some("true") {
            ferrite_data::blocks::default_state("water").unwrap_or(AIR)
        } else {
            AIR
        };
    }
    if name == "vine" {
        return if toward == Direction::Down {
            state
        } else {
            vine_shape(state, pos, world)
        };
    }
    if is_stairs(state) {
        return if vertical {
            state
        } else {
            stairs_shape(state, pos, world)
        };
    }
    if is_chest(name) {
        return if vertical {
            state
        } else {
            chest_shape(state, toward, neighbor_state)
        };
    }
    if tagged("beds", name) {
        let facing = property(state, "facing").and_then(direction_of);
        let part = property(state, "part");
        let other = if part == Some("head") {
            facing.map(Direction::opposite)
        } else {
            facing
        };
        let whole = other != Some(toward)
            || block_name(neighbor_state) == Some(name) && property(neighbor_state, "part") != part;
        return if whole { state } else { AIR };
    }
    // `DoorBlock.updateShape`: a half is always like the other one.
    if tagged("doors", name) {
        let half = property(state, "half").unwrap_or("lower");
        let lower = half == "lower";
        if vertical && lower == (toward == Direction::Up) {
            let other = block_name(neighbor_state).is_some_and(|n| tagged("doors", n))
                && property(neighbor_state, "half") != Some(half);
            return if other {
                with_property(neighbor_state, "half", half).unwrap_or(AIR)
            } else {
                AIR
            };
        }
        let falls = lower && toward == Direction::Down && !can_survive(state, pos, world);
        return if falls { AIR } else { state };
    }
    if tagged("fence_gates", name) {
        let Some(facing) = property(state, "facing").and_then(direction_of) else {
            return state;
        };
        if vertical || toward == facing || toward == facing.opposite() {
            return state;
        }
        let wall = |s: Option<u16>| s.and_then(block_name).is_some_and(is_wall);
        let low = wall(Some(neighbor_state)) || wall(neighbor(world, pos, toward.opposite()));
        return with_property(state, "in_wall", if low { "true" } else { "false" })
            .unwrap_or(state);
    }
    if name == "cocoa" {
        let holds = property(state, "facing") != Some(key)
            || block_name(neighbor_state).is_some_and(|n| tagged("supports_cocoa", n));
        return if holds { state } else { AIR };
    }
    if name == "pale_hanging_moss" {
        let below = neighbor(world, pos, Direction::Down).and_then(block_name);
        let tip = if below == Some(name) { "false" } else { "true" };
        return with_property(state, "tip", tip).unwrap_or(state);
    }
    if name == "pale_moss_carpet" {
        return pale_moss_carpet_shape(state, pos, world);
    }
    // `GrowingPlantBodyBlock.updateShape`: a stem whose tip is gone gets a new one. Its age is
    // random, so here it is only the same every time.
    if let Some((head, grows)) = growing_plant(name) {
        let cut =
            toward == grows && !block_name(neighbor_state).is_some_and(|n| n == name || n == head);
        if cut {
            const AGES: [&str; 25] = [
                "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14",
                "15", "16", "17", "18", "19", "20", "21", "22", "23", "24",
            ];
            let age = (pos[0].wrapping_mul(31) + pos[1])
                .wrapping_mul(31)
                .wrapping_add(pos[2])
                .rem_euclid(25);
            let berries = property(state, "berries");
            return ferrite_data::blocks::default_state(head)
                .and_then(|tip| with_property(tip, "age", AGES[age as usize]))
                .and_then(|tip| match berries {
                    Some(berries) => with_property(tip, "berries", berries),
                    None => Some(tip),
                })
                .unwrap_or(state);
        }
    }
    if is_speleothem(name) {
        return if vertical {
            speleothem_shape(state, toward, pos, world)
        } else {
            state
        };
    }
    if property(state, "snowy").is_some() {
        if toward != Direction::Up {
            return state;
        }
        let snowy = block_name(neighbor_state).is_some_and(|n| tagged("snow", n));
        let value = if snowy { "true" } else { "false" };
        return with_property(state, "snowy", value).unwrap_or(state);
    }
    // `DoublePlantBlock.updateShape`: a half without its other half is gone.
    if let Some(half) = property(state, "half")
        && drops_when_updated(name)
        && vertical
        && (half == "lower") == (toward == Direction::Up)
        && (block_name(neighbor_state) != Some(name)
            || property(neighbor_state, "half") == Some(half))
    {
        return AIR;
    }
    let survives = !drops_when_updated(name)
        || support_side(name, state).is_some_and(|side| side != toward)
        || generated_survives(name, state, pos, world, bright);
    if !survives {
        return AIR;
    }
    update_shape(state, toward, neighbor_state, pos, world).unwrap_or(state)
}

/// The tip that belongs to the stem of a growing plant, and the way it grows.
fn growing_plant(stem: &str) -> Option<(&'static str, Direction)> {
    match stem {
        "cave_vines_plant" => Some(("cave_vines", Direction::Down)),
        "weeping_vines_plant" => Some(("weeping_vines", Direction::Down)),
        "twisting_vines_plant" => Some(("twisting_vines", Direction::Up)),
        "kelp_plant" => Some(("kelp", Direction::Up)),
        _ => None,
    }
}

fn is_speleothem(name: &'static str) -> bool {
    tagged("speleothems", name)
}

/// `SpeleothemBlock.updateShape`: a spike is as thick as its place in the column makes it. One that
/// lost its hold keeps its shape until it falls.
fn speleothem_shape(state: u16, toward: Direction, pos: [i32; 3], world: &impl BlockWorld) -> u16 {
    let points = |state: u16| {
        block_name(state)
            .is_some_and(is_speleothem)
            .then(|| property(state, "vertical_direction").and_then(direction_of))
            .flatten()
    };
    let Some(tip) = points(state) else {
        return state;
    };
    let back = tip.opposite();
    let same_block = |other: u16| ferrite_data::blocks::same_block(other, state);
    let behind = neighbor(world, pos, back);
    let held = behind.is_none_or(|s| sturdy(s, tip) || points(s) == Some(tip) && same_block(s));
    if toward == back && !held {
        return state;
    }
    let ahead = neighbor(world, pos, tip).filter(|&s| points(s).is_some());
    let thickness = match ahead {
        Some(s) if points(s) == Some(back) && same_block(s) => {
            let merged = [state, s].map(|s| property(s, "thickness") == Some("tip_merge"));
            if merged.contains(&true) {
                "tip_merge"
            } else {
                "tip"
            }
        }
        Some(s) if points(s) == Some(tip) => {
            if matches!(property(s, "thickness"), Some("tip" | "tip_merge")) {
                "frustum"
            } else if behind.and_then(points) == Some(tip) {
                "middle"
            } else {
                "base"
            }
        }
        _ => "tip",
    };
    with_property(state, "thickness", thickness).unwrap_or(state)
}

fn is_stairs(state: u16) -> bool {
    block_name(state).is_some_and(|name| name.ends_with("_stairs"))
}

/// `StairBlock.getStairsShape`: a stair turns into a corner when the one behind or in front of it
/// faces sideways, unless the stair beside it already continues the straight run.
fn stairs_shape(state: u16, pos: [i32; 3], world: &impl BlockWorld) -> u16 {
    let facing_of = |state| property(state, "facing").and_then(direction_of);
    let Some(facing) = facing_of(state) else {
        return state;
    };
    let half = property(state, "half");
    let stairs_at = |toward| {
        neighbor(world, pos, toward).filter(|&s| is_stairs(s) && property(s, "half") == half)
    };
    let free = |toward| stairs_at(toward).and_then(facing_of) != Some(facing);
    let sideways = |other: Direction| other != facing && other != facing.opposite();
    // The side counter-clockwise of `facing`, seen from above.
    let left = match facing {
        Direction::North => Direction::West,
        Direction::West => Direction::South,
        Direction::South => Direction::East,
        _ => Direction::North,
    };
    let shape = if let Some(behind) = stairs_at(facing)
        .and_then(facing_of)
        .filter(|&behind| sideways(behind) && free(behind.opposite()))
    {
        if behind == left {
            "outer_left"
        } else {
            "outer_right"
        }
    } else if let Some(front) = stairs_at(facing.opposite())
        .and_then(facing_of)
        .filter(|&front| sideways(front) && free(front))
    {
        if front == left {
            "inner_left"
        } else {
            "inner_right"
        }
    } else {
        "straight"
    };
    with_property(state, "shape", shape).unwrap_or(state)
}

/// `StructurePiece.reorient`: turns a chest its back to the only wall beside it, or away from the
/// walls. A chest next to another chest stays as it is.
pub(in crate::game) fn reoriented_chest(
    chest: u16,
    [x, y, z]: [i32; 3],
    block: impl Fn([i32; 3]) -> Option<u16>,
) -> u16 {
    const SIDES: [(&str, [i32; 2]); 4] = [
        ("north", [0, -1]),
        ("east", [1, 0]),
        ("south", [0, 1]),
        ("west", [-1, 0]),
    ];
    let beside = SIDES.map(|(_, [dx, dz])| block([x + dx, y, z + dz]));
    let solid = beside.map(|s| s.is_some_and(|s| block_props::get(s).is_solid_render));
    let mut wall = None;
    for side in 0..4 {
        if beside[side].is_some_and(|s| ferrite_data::blocks::same_block(s, chest)) {
            return chest;
        }
        if solid[side] && wall.replace(side).is_some() {
            wall = None;
            break;
        }
    }
    let facing = wall.map_or_else(
        || {
            let turns = [2, 1, 2].into_iter();
            turns.fold(0, |at, turn| if solid[at] { (at + turn) % 4 } else { at })
        },
        |wall| (wall + 2) % 4,
    );
    with_property(chest, "facing", SIDES[facing].0).unwrap_or(chest)
}

/// `VineBlock.getUpdatedState`: every side keeps only while a full face or the vine above holds it.
fn vine_shape(state: u16, pos: [i32; 3], world: &impl BlockWorld) -> u16 {
    let above = neighbor(world, pos, Direction::Up);
    let mut out = state;
    let mut any = false;
    for side in [
        Direction::Up,
        Direction::North,
        Direction::East,
        Direction::South,
        Direction::West,
    ] {
        let key = direction_key(side);
        if property(state, key) != Some("true") {
            continue;
        }
        let held = neighbor(world, pos, side).is_none_or(|s| full_face(s, side.opposite()))
            || side != Direction::Up
                && above.is_some_and(|s| {
                    block_name(s) == Some("vine") && property(s, key) == Some("true")
                });
        if held {
            any = true;
        } else {
            out = with_property(out, key, "false").unwrap_or(out);
        }
    }
    if any { out } else { 0 }
}

/// `MossyCarpetBlock.updateShape`: the bottom carpet grows a side up every face beside it, the
/// upper one only loses sides.
fn pale_moss_carpet_shape(state: u16, pos: [i32; 3], world: &impl BlockWorld) -> u16 {
    let carpet = |s: Option<u16>| s.filter(|&s| block_name(s) == Some("pale_moss_carpet"));
    let bottom = property(state, "bottom") == Some("true");
    let below = neighbor(world, pos, Direction::Down);
    let survives = if bottom {
        below.is_some_and(|s| !block_props::get(s).is_air)
    } else {
        carpet(below).is_some_and(|s| property(s, "bottom") == Some("true"))
    };
    if !survives {
        return 0;
    }
    let above = carpet(neighbor(world, pos, Direction::Up))
        .filter(|&s| property(s, "bottom") == Some("false"));
    let mut out = state;
    let mut any = bottom;
    for side in [
        Direction::North,
        Direction::East,
        Direction::South,
        Direction::West,
    ] {
        let key = direction_key(side);
        let held = neighbor(world, pos, side).is_some_and(|s| full_face(s, side.opposite()));
        let mut value = match held {
            false => "none",
            true if bottom => "low",
            true => property(state, key).unwrap_or("none"),
        };
        if value == "low" {
            if above.is_some_and(|s| property(s, key) != Some("none")) {
                value = "tall";
            }
            if !bottom && carpet(below).is_some_and(|s| property(s, key) == Some("none")) {
                value = "none";
            }
        }
        any |= value != "none";
        out = with_property(out, key, value).unwrap_or(out);
    }
    if any { out } else { 0 }
}

/// `Block.updateFromNeighbourShapes`, which `LevelChunk.postProcessGeneration` runs on the
/// positions generation marked: the block takes the shape its six neighbours give it.
pub(in crate::game) fn post_process_shape(
    state: u16,
    pos: [i32; 3],
    world: &impl BlockWorld,
    bright: bool,
) -> u16 {
    let mut shaped = state;
    for toward in SHAPE_ORDER {
        if !shape_reacts(shaped) {
            break;
        }
        if let Some(next) = neighbor(world, pos, toward) {
            shaped = generated_shape(shaped, toward, next, pos, world, bright);
        }
    }
    shaped
}

/// A [`BlockWorld`] that world generation writes to.
pub(in crate::game) trait GeneratedWorld: BlockWorld {
    fn put(&mut self, pos: [i32; 3], state: u16);
}

/// `StructureTemplate.updateShapeAtEdge` of the blocks a template placed: both blocks at every face
/// between one of them and any other block react to each other.
pub(in crate::game) fn update_shapes_around(
    world: &mut impl GeneratedWorld,
    placed: impl Iterator<Item = [i32; 3]> + Clone,
) {
    let Some(first) = placed.clone().next() else {
        return;
    };
    let (min, max) = placed.clone().fold((first, first), |(min, max), at| {
        (
            [0, 1, 2].map(|axis| min[axis].min(at[axis])),
            [0, 1, 2].map(|axis| max[axis].max(at[axis])),
        )
    });
    let span = [0, 1, 2].map(|axis| (max[axis] - min[axis] + 1) as usize);
    let mut filled = vec![false; span[0] * span[1] * span[2]];
    for at in placed {
        let [x, y, z] = [0, 1, 2].map(|axis| (at[axis] - min[axis]) as usize);
        filled[(y * span[2] + z) * span[0] + x] = true;
    }
    update_shapes_at_edge(world, &filled, min, span);
}

/// [`update_shapes_around`] for the `filled` cells of a box, indexed `[y][z][x]`.
pub(in crate::game) fn update_shapes_at_edge(
    world: &mut impl GeneratedWorld,
    filled: &[bool],
    min: [i32; 3],
    span: [usize; 3],
) {
    use Direction as D;
    let full = |at: [usize; 3]| filled[(at[1] * span[2] + at[2]) * span[0] + at[0]];
    // `forAllAxisFaces` for the axis cycles `NONE`, `FORWARD` and `BACKWARD`: the axes of the
    // outer, middle and inner loop, and the faces the inner loop crosses.
    for (axes, enter, leave) in [
        ([0, 1, 2], D::North, D::South),
        ([2, 0, 1], D::Down, D::Up),
        ([1, 2, 0], D::West, D::East),
    ] {
        for a in 0..span[axes[0]] {
            for b in 0..span[axes[1]] {
                let mut inside = false;
                for c in 0..=span[axes[2]] {
                    let mut at = [0; 3];
                    (at[axes[0]], at[axes[1]], at[axes[2]]) = (a, b, c);
                    let now = c < span[axes[2]] && full(at);
                    if now == inside {
                        continue;
                    }
                    inside = now;
                    let face = if now { enter } else { leave };
                    if !now {
                        at[axes[2]] -= 1;
                    }
                    let p = [0, 1, 2].map(|axis| min[axis] + at[axis] as i32);
                    let (dx, dy, dz) = face.step();
                    let q = [p[0] + dx, p[1] + dy, p[2] + dz];
                    let (Some(mut inner), Some(outer)) =
                        (world.block(p[0], p[1], p[2]), world.block(q[0], q[1], q[2]))
                    else {
                        continue;
                    };
                    if shape_reacts(inner) {
                        let shaped = generated_shape(inner, face, outer, p, world, false);
                        if shaped != inner {
                            world.put(p, shaped);
                            inner = shaped;
                        }
                    }
                    if shape_reacts(outer) {
                        let back = face.opposite();
                        let shaped = generated_shape(outer, back, inner, q, world, false);
                        if shaped != outer {
                            world.put(q, shaped);
                        }
                    }
                }
            }
        }
    }
}

/// Where a pending change comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Origin {
    Here,
    /// Another region: its unowned neighbours are not forwarded again.
    Remote,
    /// A component that switched: nothing is asked of the block itself.
    Switched,
}

/// Pending block changes: each origin notifies its neighbours, and a removed block becomes a new
/// origin, so one break cascades until nothing is left unsupported.
#[derive(Debug, Default)]
pub struct Updates {
    queue: VecDeque<([i32; 3], Origin)>,
    /// Blocks whose `updateShape` only schedules a tick, and the delay of that tick.
    deferred: Vec<([i32; 3], u32)>,
    /// Blocks a command set, which take the shape their neighbours ask for.
    /// With each whether it fits the blocks around it already.
    placed: Vec<([i32; 3], bool)>,
    /// Living corals that no water touches.
    dry: Vec<[i32; 3]>,
    /// Blocks that took another shape, for the observers beside them.
    shaped: Vec<[i32; 3]>,
    /// Sponges that were placed (true) or heard of a change beside them.
    thirsty: Vec<([i32; 3], bool)>,
}

/// The blocks that lose their support in a scheduled tick (`scheduleTick(pos, this, 1)`), not in
/// `updateShape`: a sugar cane column falls block by block.
pub fn breaks_by_tick(state: u16) -> bool {
    block_name(state).is_some_and(|name| {
        matches!(
            name,
            "bamboo"
                | "cactus"
                | "sugar_cane"
                | "chorus_plant"
                | "chorus_flower"
                | "big_dripleaf_stem"
                | "pale_hanging_moss"
                | "cave_vines"
                | "cave_vines_plant"
                | "weeping_vines"
                | "weeping_vines_plant"
                | "twisting_vines"
                | "twisting_vines_plant"
                | "farmland"
                | "dirt_path"
        )
    })
}

/// `FarmlandBlock.canSurvive` and `PathBlock.canSurvive`: whether `above` lets the tilled or
/// trodden `ground` stay what it is.
pub fn stays_worked(ground: &str, above: u16) -> bool {
    !is_solid(above)
        || block_name(above).is_some_and(|name| {
            if ground == "farmland" {
                tagged("maintains_farmland", name)
            } else {
                tagged("fence_gates", name)
            }
        })
}

/// `canSurvive` of a freshly set block: [`can_survive`] plus the blocks other systems look after
/// once they stand.
pub fn survives_where_set(state: u16, pos: [i32; 3], world: &impl BlockWorld) -> bool {
    let below = neighbor(world, pos, Direction::Down);
    let below_in =
        |tag| below.is_none_or(|state| block_name(state).is_some_and(|b| tagged(tag, b)));
    match block_name(state) {
        Some("fire") => {
            below.is_none_or(|below| sturdy(below, Direction::Up))
                || SHAPE_ORDER.iter().any(|&side| {
                    neighbor(world, pos, side)
                        .is_some_and(|beside| super::fire::flammable(beside).is_some())
                })
        }
        Some("soul_fire") => below_in("soul_fire_base_blocks"),
        Some("bubble_column") => {
            below.and_then(block_name) == Some("bubble_column")
                || below_in("enables_bubble_column_push_up")
                || below_in("enables_bubble_column_drag_down")
        }
        _ => can_survive(state, pos, world),
    }
}

/// `FluidState.createLegacyBlock`: what is left where `state` broke.
pub fn left_behind(state: u16, air: u16) -> u16 {
    let wet = property(state, "waterlogged") == Some("true")
        || matches!(
            block_name(state),
            Some("kelp" | "kelp_plant" | "seagrass" | "tall_seagrass" | "bubble_column")
        );
    if matches!(block_name(state), Some("farmland" | "dirt_path")) {
        ferrite_data::blocks::default_state("dirt").unwrap_or(air)
    } else if wet {
        ferrite_data::blocks::default_state("water").unwrap_or(air)
    } else {
        air
    }
}

/// What `onPlace` does to a block that was set where it has no support.
enum Unsupported {
    /// It stays until something next to it changes.
    Stays,
    Breaks,
    /// It breaks in a scheduled tick.
    Later(u32),
}

/// `BaseFireBlock.onPlace`, `BaseRailBlock.onPlace`, `RedstoneWireBlock.onPlace` and the ticks
/// that `updateFromNeighbourShapes` schedules for a freshly set block.
fn unsupported_when_placed(state: u16, pos: [i32; 3], world: &impl BlockWorld) -> Unsupported {
    let Some(name) = block_name(state) else {
        return Unsupported::Stays;
    };
    match name {
        "fire" | "soul_fire" | "powered_rail" | "detector_rail" | "activator_rail"
        | "redstone_wire" => Unsupported::Breaks,
        "bubble_column" => Unsupported::Later(5),
        _ if is_speleothem(name) => {
            Unsupported::Later(if property(state, "vertical_direction") == Some("up") {
                1
            } else {
                2
            })
        }
        _ if breaks_by_tick(state) => Unsupported::Later(1),
        // The water in it flows out, and that change makes it look for its support.
        "kelp" | "kelp_plant" => Unsupported::Later(5),
        _ if name.contains("coral") && property(state, "waterlogged") == Some("true") => {
            let open = held_side(name, state)
                .and_then(|side| neighbor(world, pos, side))
                .is_some_and(|beside| ferrite_data::block_props::get(beside).is_air);
            if open {
                Unsupported::Later(5)
            } else {
                Unsupported::Stays
            }
        }
        _ => Unsupported::Stays,
    }
}

fn is_sponge(state: u16) -> bool {
    static SPONGE: std::sync::OnceLock<Option<u16>> = std::sync::OnceLock::new();
    *SPONGE.get_or_init(|| ferrite_data::blocks::default_state("sponge")) == Some(state)
}

impl Updates {
    /// The blocks to break in a coming tick, if they still lack their support then, and how
    /// many ticks that is away.
    pub fn take_deferred(&mut self) -> Vec<([i32; 3], u32)> {
        // `LevelTicks.schedule`: a block that waits already does not wait again.
        let mut waiting = std::collections::HashSet::new();
        let mut deferred = std::mem::take(&mut self.deferred);
        deferred.retain(|(pos, _)| waiting.insert(*pos));
        deferred
    }

    pub(super) fn take_shaped(&mut self) -> Vec<[i32; 3]> {
        std::mem::take(&mut self.shaped)
    }

    /// The corals that begin to die (`tryScheduleDieTick`).
    pub fn take_dry(&mut self) -> Vec<[i32; 3]> {
        std::mem::take(&mut self.dry)
    }

    /// The sponges that look for water (`SpongeBlock.tryAbsorbWater`).
    pub fn take_thirsty(&mut self) -> Vec<([i32; 3], bool)> {
        std::mem::take(&mut self.thirsty)
    }

    fn heard(&mut self, pos: [i32; 3], state: u16, placed: bool) {
        if is_sponge(state) && self.thirsty.iter().all(|(at, _)| *at != pos) {
            self.thirsty.push((pos, placed));
        }
    }

    /// `Block.updateFromNeighbourShapes` for a block that `/setblock` and the like put at `pos`.
    pub fn block_placed(&mut self, pos: [i32; 3]) {
        self.placed.push((pos, false));
        self.block_changed(pos);
    }

    /// The same for one that has the shape already that it should have.
    pub fn block_settled(&mut self, pos: [i32; 3]) {
        self.placed.push((pos, true));
        self.block_changed(pos);
    }

    /// Whether any block changes are waiting to be flushed.
    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
            && self.placed.is_empty()
            && self.deferred.is_empty()
            && self.dry.is_empty()
            && self.thirsty.is_empty()
    }

    /// Queues the block at `pos` as changed (vanilla `Level.markAndNotifyBlock`).
    pub fn block_changed(&mut self, pos: [i32; 3]) {
        self.queue.push_back((pos, Origin::Here));
    }

    /// Queues a block that stays the same but for its state, set without telling its neighbours:
    /// they only see its new shape.
    pub fn shape_changed(&mut self, pos: [i32; 3]) {
        self.queue.push_back((pos, Origin::Switched));
    }

    /// Queues a change another region made at `pos`: only this region's neighbours of it are
    /// re-validated, and nothing is forwarded back.
    pub fn remote_changed(&mut self, pos: [i32; 3]) {
        self.queue.push_back((pos, Origin::Remote));
    }

    /// Flushes the queue. Returns the blocks that no longer survive, with their old states;
    /// the caller drops their loot. Neighbours in chunks this region does not own are never
    /// written: a local change is handed to their owner through [`NeighborWorld::notify_foreign`].
    pub fn apply(&mut self, world: &mut impl NeighborWorld, removed: &mut Vec<([i32; 3], u16)>) {
        let air = ferrite_data::blocks::default_state("air").expect("vanilla has an air state");
        let mut budget = UPDATE_LIMIT;
        // How often each block is still to be set: a command that ran after a change is not
        // undone by it.
        let mut to_come: HashMap<[i32; 3], u32> = HashMap::new();
        let mut settled: std::collections::HashSet<[i32; 3]> = std::collections::HashSet::new();
        for (pos, fits) in std::mem::take(&mut self.placed) {
            *to_come.entry(pos).or_default() += 1;
            if fits {
                settled.insert(pos);
                continue;
            }
            let Some(before) = world
                .owns(pos[0], pos[2])
                .then(|| world.block(pos[0], pos[1], pos[2]))
                .flatten()
            else {
                continue;
            };
            let state = settled_shape(before, pos, world);
            // One that would break stays as it was set.
            if state != air && state != before {
                world.set_block(pos[0], pos[1], pos[2], state);
            }
        }
        while let Some((pos, origin)) = self.queue.pop_front() {
            let remote = origin == Origin::Remote;
            let itself = origin != Origin::Switched;
            if budget == 0 {
                self.queue.clear();
                break;
            }
            budget -= 1;
            if let Some(times) = to_come.get_mut(&pos).filter(|_| origin == Origin::Here) {
                *times = times.saturating_sub(1);
            }
            // The changed block itself may be a fence, pane or wall whose placement state was
            // computed without a world. Vanilla does this in `getStateForPlacement`; applying
            // the same connection pass here also covers `/setblock`, pistons and dispensers.
            if itself
                && world.owns(pos[0], pos[2])
                && !settled.contains(&pos)
                && let Some(state) = world.block(pos[0], pos[1], pos[2])
                && let Some(shaped) = shape_for_placement(state, pos, world)
                && shaped != state
            {
                world.set_block(pos[0], pos[1], pos[2], shaped);
            }
            if itself
                && world.owns(pos[0], pos[2])
                && let Some(state) = world.block(pos[0], pos[1], pos[2])
                && dies_dry(state, pos, world).is_some()
            {
                self.dry.push(pos);
            }
            if itself
                && world.owns(pos[0], pos[2])
                && let Some(state) = world.block(pos[0], pos[1], pos[2])
            {
                self.heard(pos, state, !remote);
            }
            if itself
                && world.owns(pos[0], pos[2])
                && let Some(state) = world.block(pos[0], pos[1], pos[2])
            {
                let asked = if to_come.contains_key(&pos) && !settled.contains(&pos) {
                    SHAPE_ORDER
                        .into_iter()
                        .find_map(|toward| tick_asked(state, Some(toward), pos, world))
                } else {
                    tick_asked(state, None, pos, world)
                };
                if let Some(ticks) = asked {
                    self.deferred.push((pos, ticks));
                }
            }
            // `Block.updateFromNeighbourShapes` asks a freshly set block too.
            if itself
                && world.owns(pos[0], pos[2])
                && let Some(state) = world.block(pos[0], pos[1], pos[2])
                && state != air
                && !survives_where_set(state, pos, world)
            {
                match unsupported_when_placed(state, pos, world) {
                    Unsupported::Stays => {}
                    Unsupported::Breaks => {
                        world.set_block(pos[0], pos[1], pos[2], left_behind(state, air));
                        removed.push((pos, state));
                    }
                    Unsupported::Later(ticks) => self.deferred.push((pos, ticks)),
                }
            }
            for direction in SHAPE_ORDER {
                let (dx, dy, dz) = direction.step();
                let target = [pos[0] + dx, pos[1] + dy, pos[2] + dz];
                if !world.owns(target[0], target[2]) {
                    if !remote && world.owns(pos[0], pos[2]) {
                        world.notify_foreign(pos, target);
                    }
                    continue;
                }
                let Some(state) = world.block(target[0], target[1], target[2]) else {
                    continue;
                };
                if itself {
                    self.heard(target, state, false);
                }
                if is_plain(state) || toward_is_no_matter(state, direction.opposite()) {
                    continue;
                }
                if dies_dry(state, target, world).is_some() {
                    self.dry.push(target);
                }
                if let Some(ticks) = tick_asked(state, Some(direction.opposite()), target, world) {
                    self.deferred.push((target, ticks));
                }
                let neighbor_state = world.block(pos[0], pos[1], pos[2]).unwrap_or(state);
                let shaped = live_shape(state, direction.opposite(), neighbor_state, target, world);
                if shaped == state {
                    continue;
                }
                if shaped != air {
                    world.set_block(target[0], target[1], target[2], shaped);
                    self.shaped.push(target);
                    self.queue.push_back((target, Origin::Here));
                    continue;
                }
                if to_come.get(&target).is_some_and(|times| *times > 0) {
                    continue;
                }
                if breaks_by_tick(state) {
                    self.deferred.push((target, 1));
                    continue;
                }
                // `Block.updateOrDestroy`: the block breaks and drops, its water stays.
                world.set_block(target[0], target[1], target[2], left_behind(state, air));
                removed.push((target, state));
                self.queue.push_back((target, Origin::Here));
            }
        }
    }
}

impl BlockWorld for super::anvil::AnvilChunkSource {
    fn block(&self, x: i32, y: i32, z: i32) -> Option<u16> {
        super::anvil::AnvilChunkSource::block(self, x, y, z)
            .and_then(|state| u16::try_from(state).ok())
    }
}

impl<H: std::hash::BuildHasher> BlockWorld for super::fluid::RegionFluidWorld<'_, H> {
    fn block(&self, x: i32, y: i32, z: i32) -> Option<u16> {
        u16::try_from(ferrite_fluid::FluidWorld::block(self, x, y, z)).ok()
    }
}

impl<H: std::hash::BuildHasher> NeighborWorld for super::fluid::RegionFluidWorld<'_, H> {
    fn set_block(&mut self, x: i32, y: i32, z: i32, state: u16) {
        ferrite_fluid::FluidWorld::set_block(self, x, y, z, u32::from(state));
    }

    fn owns(&self, x: i32, z: i32) -> bool {
        super::fluid::RegionFluidWorld::owns(self, x, z)
    }

    fn ticking(&self, x: i32, z: i32) -> bool {
        super::fluid::RegionFluidWorld::ticking(self, x, z)
    }

    fn notify_foreign(&mut self, origin: [i32; 3], target: [i32; 3]) {
        // Only a loaded chunk has an owner that can act; an unloaded one re-validates on load.
        if let Some(signals) = &self.signals
            && self.source.block(target[0], target[1], target[2]).is_some()
        {
            let _ = signals.send(super::region::Signal::NeighborUpdate {
                dimension: self.source.dimension(),
                origin,
                target,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct Grid {
        blocks: HashMap<[i32; 3], u16>,
        owned: Vec<[i32; 3]>,
    }

    impl Grid {
        fn new() -> Self {
            Self {
                blocks: HashMap::new(),
                owned: Vec::new(),
            }
        }

        fn set(&mut self, pos: [i32; 3], name: &str) -> u16 {
            self.set_state(pos, state(name))
        }

        fn set_state(&mut self, pos: [i32; 3], state: u16) -> u16 {
            self.blocks.insert(pos, state);
            self.owned.push(pos);
            state
        }

        fn get(&self, pos: [i32; 3]) -> u16 {
            *self.blocks.get(&pos).unwrap_or(&state("air"))
        }
    }

    fn state(name: &str) -> u16 {
        ferrite_data::blocks::default_state(name).unwrap()
    }

    fn state_with(name: &str, props: &[(&str, &str)]) -> u16 {
        ferrite_data::blocks::state_id(name, props).unwrap()
    }

    impl BlockWorld for Grid {
        fn block(&self, x: i32, y: i32, z: i32) -> Option<u16> {
            Some(self.get([x, y, z]))
        }
    }

    impl NeighborWorld for Grid {
        fn set_block(&mut self, x: i32, y: i32, z: i32, state: u16) {
            self.blocks.insert([x, y, z], state);
        }

        fn owns(&self, _: i32, _: i32) -> bool {
            true
        }
    }

    /// `LevelChunk.postProcessGeneration` of one block.
    fn settled(grid: &Grid, pos: [i32; 3], bright: bool) -> u16 {
        post_process_shape(grid.get(pos), pos, grid, bright)
    }

    /// A spike that lost its neighbours is as thick as its place in what is left.
    #[test]
    fn generated_spikes_are_as_thick_as_their_column_makes_them() {
        let spike = |thickness| {
            state_with(
                "pointed_dripstone",
                &[
                    ("vertical_direction", "up"),
                    ("thickness", thickness),
                    ("waterlogged", "false"),
                ],
            )
        };
        let mut grid = Grid::new();
        grid.set([0, 0, 0], "dripstone_block");
        for (y, _) in (1..=4).enumerate() {
            grid.set_state([0, y as i32 + 1, 0], spike("tip"));
        }
        let mut found = Vec::new();
        for y in (1..=4).rev() {
            let shaped = settled(&grid, [0, y, 0], false);
            grid.set_state([0, y, 0], shaped);
            found.push(property(shaped, "thickness").unwrap());
        }
        assert_eq!(found, ["tip", "frustum", "middle", "base"]);
        // Tips that meet but were not made as one stay apart.
        let down = with_property(spike("tip_merge"), "vertical_direction", "down").unwrap();
        grid.set_state([0, 5, 0], down);
        let met = settled(&grid, [0, 4, 0], false);
        assert_eq!(property(met, "thickness"), Some("tip_merge"));
    }

    /// Lava that flows over the end of a cave vine leaves a new tip where the stem was cut.
    #[test]
    fn a_cut_stem_grows_a_new_tip_in_generation() {
        let mut grid = Grid::new();
        grid.set([0, 9, 0], "stone");
        for y in 7..=8 {
            grid.set_state(
                [0, y, 0],
                state_with("cave_vines_plant", &[("berries", "true")]),
            );
        }
        grid.set([0, 6, 0], "lava");
        let tip = settled(&grid, [0, 7, 0], false);
        assert_eq!(block_name(tip), Some("cave_vines"));
        assert_eq!(property(tip, "berries"), Some("true"));
        assert_eq!(settled(&grid, [0, 8, 0], false), grid.get([0, 8, 0]));
    }

    /// Crops and mushrooms go by the light of the chunk: crops need it, mushrooms avoid it.
    #[test]
    fn light_decides_about_generated_crops_and_mushrooms() {
        let mut grid = Grid::new();
        for (x, ground, plant) in [
            (0, "farmland", "wheat"),
            (2, "farmland", "beetroots"),
            (4, "stone", "brown_mushroom"),
            (6, "podzol", "red_mushroom"),
        ] {
            grid.set([x, 0, 0], ground);
            grid.set([x, 1, 0], plant);
        }
        let stays = |bright| [0, 2, 4, 6].map(|x| settled(&grid, [x, 1, 0], bright) != 0);
        assert_eq!(stays(true), [true, true, false, true]);
        assert_eq!(stays(false), [false, false, true, true]);
    }

    #[test]
    fn standing_and_wall_torches_need_their_support() {
        let mut grid = Grid::new();
        let floor = grid.set([0, 63, 0], "stone");
        let torch = grid.set([0, 64, 0], "torch");
        assert!(can_survive(torch, [0, 64, 0], &grid));
        // A wall torch facing east hangs on the block to its west.
        let wall_pos = [2, 64, 0];
        let wall = state_with("wall_torch", &[("facing", "east")]);
        grid.set_state([1, 64, 0], floor);
        assert!(can_survive(wall, wall_pos, &grid));
        grid.set_state([1, 64, 0], state("air"));
        assert!(!can_survive(wall, wall_pos, &grid));
        // The floor turns into air: the standing torch no longer survives.
        grid.set([0, 63, 0], "air");
        assert!(!can_survive(torch, [0, 64, 0], &grid));
    }

    #[test]
    fn grass_and_tall_grass_fall_when_their_ground_is_broken() {
        let mut grid = Grid::new();
        grid.set([0, 63, 0], "grass_block");
        let short = grid.set([0, 64, 0], "short_grass");
        assert!(can_survive(short, [0, 64, 0], &grid));

        // A plant on a block that is not `#supports_vegetation` (stone) is unsupported too.
        grid.set([2, 63, 0], "stone");
        let fern = grid.set([2, 64, 0], "fern");
        assert!(!can_survive(fern, [2, 64, 0], &grid));

        // Breaking the grass block removes the short grass above it.
        grid.set([0, 63, 0], "air");
        let mut updates = Updates::default();
        updates.block_changed([0, 63, 0]);
        let mut removed = Vec::new();
        updates.apply(&mut grid, &mut removed);
        assert_eq!(removed, vec![([0, 64, 0], short)]);
        assert_eq!(grid.get([0, 64, 0]), state("air"));

        // Tall grass is one plant in two cells: the lower half needs ground, the upper half
        // needs the lower half. Breaking the ground removes both through the cascade.
        grid.set([4, 63, 0], "grass_block");
        let lower = state_with("tall_grass", &[("half", "lower")]);
        let upper = state_with("tall_grass", &[("half", "upper")]);
        grid.set_state([4, 64, 0], lower);
        grid.set_state([4, 65, 0], upper);
        assert!(can_survive(lower, [4, 64, 0], &grid));
        assert!(can_survive(upper, [4, 65, 0], &grid));
        grid.set([4, 63, 0], "air");
        let mut updates = Updates::default();
        updates.block_changed([4, 63, 0]);
        let mut removed = Vec::new();
        updates.apply(&mut grid, &mut removed);
        assert!(removed.contains(&([4, 64, 0], lower)), "lower half removed");
        assert!(removed.contains(&([4, 65, 0], upper)), "upper half removed");
        assert_eq!(grid.get([4, 64, 0]), state("air"));
        assert_eq!(grid.get([4, 65, 0]), state("air"));
    }

    #[test]
    fn dry_grass_and_berry_bushes_need_their_own_ground_tags() {
        let mut grid = Grid::new();
        grid.set([0, 63, 0], "sand");
        let dry = grid.set([0, 64, 0], "short_dry_grass");
        assert!(can_survive(dry, [0, 64, 0], &grid));
        // Dead bushes use the same dry ground tag and must stay on desert sand.
        let dead = grid.set([1, 64, 0], "dead_bush");
        grid.set([1, 63, 0], "sand");
        assert!(can_survive(dead, [1, 64, 0], &grid));
        grid.set([0, 63, 0], "stone");
        assert!(!can_survive(dry, [0, 64, 0], &grid));
        grid.set([1, 63, 0], "stone");
        assert!(!can_survive(dead, [1, 64, 0], &grid));

        grid.set([2, 63, 0], "grass_block");
        let berries = grid.set([2, 64, 0], "sweet_berry_bush");
        assert!(can_survive(berries, [2, 64, 0], &grid));
        grid.set([2, 63, 0], "air");
        assert!(!can_survive(berries, [2, 64, 0], &grid));
    }

    /// `FarmlandBlock.updateShape`: a solid block on top turns it to dirt a tick later.
    #[test]
    fn farmland_and_paths_do_not_stay_under_solid_blocks() {
        for (ground, above, stays) in [
            ("farmland", "stone", false),
            ("farmland", "oak_fence_gate", true),
            ("farmland", "torch", true),
            ("dirt_path", "stone", false),
            ("dirt_path", "oak_fence_gate", true),
            ("dirt_path", "air", true),
        ] {
            assert_eq!(
                stays_worked(ground, state(above)),
                stays,
                "{ground} {above}"
            );
        }
        assert_eq!(left_behind(state("farmland"), 0), state("dirt"));
    }

    #[test]
    fn flowers_need_dirt_or_farmland_but_doors_and_rails_need_any_sturdy_face() {
        let mut grid = Grid::new();
        let dirt = grid.set([0, 63, 0], "dirt");
        let poppy = grid.set([0, 64, 0], "poppy");
        assert!(can_survive(poppy, [0, 64, 0], &grid));
        grid.set_state([0, 63, 0], state("stone"));
        assert!(!can_survive(poppy, [0, 64, 0], &grid));
        grid.set_state([0, 63, 0], state("farmland"));
        assert!(can_survive(poppy, [0, 64, 0], &grid));

        grid.set_state([0, 63, 0], state("stone"));
        let door = state_with("oak_door", &[("half", "lower")]);
        let upper = state_with("oak_door", &[("half", "upper")]);
        assert!(can_survive(door, [0, 64, 0], &grid));
        assert!(!can_survive(upper, [0, 65, 0], &grid));
        grid.set_state([0, 64, 0], door);
        assert!(can_survive(upper, [0, 65, 0], &grid));

        let rail = state("rail");
        grid.set_state([0, 63, 0], state("stone"));
        assert!(can_survive(rail, [0, 64, 0], &grid));
        grid.set_state([0, 63, 0], state("air"));
        assert!(!can_survive(rail, [0, 64, 0], &grid));
        assert!(can_survive(dirt, [0, 63, 0], &grid));
    }

    #[test]
    fn attached_blocks_stay_on_glass_but_not_on_leaves() {
        // (block, properties, where its support is)
        const NORTH: (&str, &str) = ("facing", "north");
        let floor = [0, 63, 0];
        let (ceiling, wall) = ([0, 65, 0], [0, 64, 1]);
        type Case = (
            &'static str,
            &'static [(&'static str, &'static str)],
            [i32; 3],
        );
        // Rails are the redstone's: they look only when they are told.
        let cases: [Case; 13] = [
            ("torch", &[], floor),
            ("redstone_torch", &[], floor),
            ("wall_torch", &[NORTH], wall),
            ("redstone_wall_torch", &[NORTH], wall),
            ("stone_button", &[("face", "floor"), NORTH], floor),
            ("stone_button", &[("face", "ceiling"), NORTH], ceiling),
            ("stone_button", &[("face", "wall"), NORTH], wall),
            ("oak_door", &[("half", "lower")], floor),
            ("stone_pressure_plate", &[], floor),
            ("lantern", &[("hanging", "false")], floor),
            ("lantern", &[("hanging", "true")], ceiling),
            ("oak_sign", &[], floor),
            ("oak_wall_sign", &[NORTH], wall),
        ];
        for (name, props, support) in cases {
            for (block, stays) in [
                ("stone", true),
                ("glass", true),
                ("blue_stained_glass", true),
                ("oak_leaves", false),
                ("air", false),
            ] {
                // `BlockState.isSolid` is all a sign asks for, and leaves are solid.
                let stays = stays || name.ends_with("_sign") && block == "oak_leaves";
                let mut grid = Grid::new();
                grid.set(support, block);
                grid.set_state([0, 64, 0], state_with(name, props));
                grid.set([-1, 64, 0], "stone");
                let (mut updates, mut removed) = (Updates::default(), Vec::new());
                updates.block_changed(support);
                updates.apply(&mut grid, &mut removed);
                assert_eq!(removed.is_empty(), stays, "{name} {props:?} on {block}");
            }
        }
    }

    /// Compared with vanilla 26.3 for every block: these used to float.
    #[test]
    fn everything_that_needs_a_floor_falls_with_it() {
        for name in [
            "cake",
            "red_candle_cake",
            "white_carpet",
            "repeater",
            "comparator",
            "brown_mushroom",
            "tube_coral",
            "dead_fire_coral_fan",
            "snow",
            "amethyst_cluster",
            "sea_pickle",
            "bell",
            "nether_wart",
        ] {
            let mut grid = Grid::new();
            grid.set([0, 63, 0], "air");
            grid.set_state([0, 64, 0], state(name));
            let (mut updates, mut removed) = (Updates::default(), Vec::new());
            updates.block_changed([0, 63, 0]);
            updates.apply(&mut grid, &mut removed);
            assert_eq!(removed.len(), 1, "{name}");
        }
        // A sugar cane waits for its scheduled tick, also one just set down on nothing.
        for origin in [[0, 63, 0], [0, 64, 0]] {
            let mut grid = Grid::new();
            grid.set([0, 63, 0], "air");
            grid.set([0, 64, 0], "sugar_cane");
            let (mut updates, mut removed) = (Updates::default(), Vec::new());
            updates.block_changed(origin);
            updates.apply(&mut grid, &mut removed);
            assert!(removed.is_empty());
            assert_eq!(updates.take_deferred(), [([0, 64, 0], 1)]);
        }
        // So do these; a hanging spike takes two ticks.
        let hanging = state_with("pointed_dripstone", &[("vertical_direction", "down")]);
        for (block, holder, ticks) in [
            (state("scaffolding"), [0, 63, 0], 1),
            (state("pointed_dripstone"), [0, 63, 0], 1),
            (hanging, [0, 65, 0], 2),
        ] {
            let mut grid = Grid::new();
            grid.set(holder, "air");
            grid.set_state([0, 64, 0], block);
            let (mut updates, mut removed) = (Updates::default(), Vec::new());
            updates.block_changed(holder);
            updates.apply(&mut grid, &mut removed);
            assert!(removed.is_empty());
            assert_eq!(updates.take_deferred(), [([0, 64, 0], ticks)]);
        }
        // A change beside a wall torch is none of its business.
        let mut grid = Grid::new();
        grid.set_state([0, 64, 0], state_with("wall_torch", &[("facing", "north")]));
        grid.set([0, 64, 1], "air");
        let (mut updates, mut removed) = (Updates::default(), Vec::new());
        updates.block_changed([0, 63, 0]);
        updates.apply(&mut grid, &mut removed);
        assert!(removed.is_empty());
    }

    #[test]
    fn a_portal_goes_out_when_its_frame_breaks_and_dry_corals_die() {
        let portal = state_with("nether_portal", &[("axis", "x")]);
        let mut grid = Grid::new();
        for x in -1..=2 {
            for y in 63..=67 {
                let inside = (0..=1).contains(&x) && (64..=66).contains(&y);
                let state = if inside { portal } else { state("obsidian") };
                grid.set_state([x, y, 0], state);
            }
        }
        let (mut updates, mut removed) = (Updates::default(), Vec::new());
        // Something beside the frame is no reason.
        grid.set([0, 64, 1], "stone");
        updates.block_changed([0, 64, 1]);
        updates.apply(&mut grid, &mut removed);
        assert!(removed.is_empty());
        grid.set([0, 63, 0], "air");
        updates.block_changed([0, 63, 0]);
        updates.apply(&mut grid, &mut removed);
        assert_eq!(removed.len(), 6, "every portal block goes");

        let mut grid = Grid::new();
        let at = [0, 64, 0];
        for side in SHAPE_ORDER {
            let (dx, dy, dz) = side.step();
            grid.set([dx, 64 + dy, dz], "stone");
        }
        grid.set(at, "tube_coral_block");
        let mut updates = Updates::default();
        updates.block_placed(at);
        updates.apply(&mut grid, &mut Vec::new());
        assert_eq!(updates.take_dry(), [at]);
        assert_eq!(
            dies_dry(state("tube_coral_block"), at, &grid),
            Some(state("dead_tube_coral_block"))
        );
        grid.set([1, 64, 0], "water");
        updates.block_changed([1, 64, 0]);
        updates.apply(&mut grid, &mut Vec::new());
        assert!(updates.take_dry().is_empty());
    }

    /// `Block.updateFromNeighbourShapes`: `/setblock` gives the block the shape its place asks.
    #[test]
    fn a_block_set_by_a_command_takes_the_shape_of_its_place() {
        for (placed, below, becomes) in [
            ("kelp_plant", "stone", "kelp"),
            ("twisting_vines_plant", "stone", "twisting_vines"),
            ("torch", "air", "torch"),
        ] {
            let at = [0, 64, 0];
            let mut grid = Grid::new();
            grid.set(at, placed);
            grid.set([0, 63, 0], below);
            grid.set([0, 65, 0], "air");
            let mut updates = Updates::default();
            updates.block_placed(at);
            updates.apply(&mut grid, &mut Vec::new());
            assert_eq!(block_name(grid.get(at)), Some(becomes));
        }
    }

    /// Two commands of one tick: the later one is not undone by what the earlier one changed.
    #[test]
    fn a_block_set_after_the_one_below_it_stays() {
        let (stone, flower) = ([0, 63, 0], [0, 64, 0]);
        for (first, second, stays) in [(stone, flower, true), (flower, stone, false)] {
            let mut grid = Grid::new();
            grid.set(stone, "stone");
            grid.set(flower, "poppy");
            grid.set([0, 65, 0], "air");
            let mut updates = Updates::default();
            updates.block_placed(first);
            updates.block_placed(second);
            updates.apply(&mut grid, &mut Vec::new());
            assert_eq!(block_name(grid.get(flower)) == Some("poppy"), stays);
        }
    }

    /// `/setblock` can put a block where it could not stand. Most stay until something changes
    /// beside them; these look for their support at once.
    #[test]
    fn some_blocks_set_without_support_break_at_once_or_in_a_tick() {
        let wet_coral = state_with("tube_coral", &[("waterlogged", "true")]);
        let dry_coral = state_with("tube_coral", &[("waterlogged", "false")]);
        for (placed, breaks, later) in [
            (state("torch"), false, None),
            (state("rail"), false, None),
            (state("powered_rail"), true, None),
            (state("redstone_wire"), true, None),
            (state("fire"), true, None),
            (state("soul_fire"), true, None),
            (state("scaffolding"), false, Some(1)),
            (state("pointed_dripstone"), false, Some(1)),
            (state("sugar_cane"), false, Some(1)),
            (state("bubble_column"), false, Some(5)),
            (state("kelp"), false, Some(5)),
            (wet_coral, false, Some(5)),
            (dry_coral, false, None),
        ] {
            let at = [0, 64, 0];
            let mut grid = Grid::new();
            grid.set_state(at, placed);
            for side in SHAPE_ORDER {
                let (dx, dy, dz) = side.step();
                grid.set([dx, 64 + dy, dz], "air");
            }
            let (mut updates, mut removed) = (Updates::default(), Vec::new());
            updates.block_changed(at);
            updates.apply(&mut grid, &mut removed);
            let what = block_name(placed);
            assert_eq!(!removed.is_empty(), breaks, "{what:?}");
            assert_eq!(
                updates.take_deferred(),
                later
                    .map(|ticks| (at, ticks))
                    .into_iter()
                    .collect::<Vec<_>>(),
                "{what:?}"
            );
        }
    }

    #[test]
    fn redstone_wire_stays_on_glass_and_hoppers_but_not_on_leaves_or_air() {
        let wire = state("redstone_wire");
        for (below, stays) in [
            ("stone", true),
            ("glass", true),
            ("red_stained_glass", true),
            ("hopper", true),
            ("oak_leaves", false),
            ("torch", false),
            ("air", false),
        ] {
            let mut grid = Grid::new();
            grid.set([0, 63, 0], below);
            grid.set_state([0, 64, 0], wire);
            let (mut updates, mut removed) = (Updates::default(), Vec::new());
            updates.block_changed([0, 63, 0]);
            updates.apply(&mut grid, &mut removed);
            assert_eq!(removed.is_empty(), stays, "on {below}");
        }
    }

    #[test]
    fn fences_panes_and_walls_recompute_their_connections() {
        let mut grid = Grid::new();
        grid.set([0, 64, 0], "stone");
        grid.set([1, 64, 0], "oak_fence");
        let mut updates = Updates::default();
        updates.block_changed([1, 64, 0]);
        let mut removed = Vec::new();
        updates.apply(&mut grid, &mut removed);
        assert!(removed.is_empty());
        assert_eq!(property(grid.get([1, 64, 0]), "west"), Some("true"));

        // Breaking the support disconnects it again.
        grid.set([0, 64, 0], "air");
        updates.block_changed([0, 64, 0]);
        updates.apply(&mut grid, &mut removed);
        assert_eq!(property(grid.get([1, 64, 0]), "west"), Some("false"));

        // Panes connect to a sturdy face and to another pane.
        grid.set([3, 64, 0], "stone");
        grid.set([4, 64, 0], "glass_pane");
        updates.block_changed([4, 64, 0]);
        updates.apply(&mut grid, &mut removed);
        assert_eq!(property(grid.get([4, 64, 0]), "west"), Some("true"));

        // Walls are low beside a full block and beside another wall.
        grid.set([6, 64, 0], "cobblestone_wall");
        grid.set([7, 64, 0], "stone");
        updates.block_changed([6, 64, 0]);
        updates.apply(&mut grid, &mut removed);
        assert_eq!(property(grid.get([6, 64, 0]), "east"), Some("low"));
        grid.set([7, 64, 0], "cobblestone_wall");
        updates.block_changed([6, 64, 0]);
        updates.apply(&mut grid, &mut removed);
        assert_eq!(property(grid.get([6, 64, 0]), "east"), Some("low"));
    }

    /// The state of `block` at `[0, 64, 0]` after `east` was placed next to it.
    fn beside(block: &str, east: u16) -> u16 {
        let mut grid = Grid::new();
        grid.set([0, 64, 0], block);
        grid.set_state([1, 64, 0], east);
        let (mut updates, mut removed) = (Updates::default(), Vec::new());
        updates.block_changed([1, 64, 0]);
        updates.apply(&mut grid, &mut removed);
        let updated = grid.get([0, 64, 0]);
        // Placing the block itself next to an existing neighbour comes to the same.
        grid.set([0, 64, 0], block);
        updates.block_changed([0, 64, 0]);
        updates.apply(&mut grid, &mut removed);
        assert_eq!(grid.get([0, 64, 0]), updated, "{block}");
        updated
    }

    #[test]
    fn fences_panes_and_walls_join_what_vanilla_joins() {
        let gate = |facing| state_with("oak_fence_gate", &[("facing", facing)]);
        // (neighbour, joined by a fence, by a pane, by a wall)
        for (east, fence, pane, wall) in [
            (state("stone"), true, true, true),
            (state("glass"), true, true, true),
            (state("lime_stained_glass"), true, true, true),
            (
                state_with("oak_stairs", &[("facing", "west")]),
                true,
                true,
                true,
            ),
            (
                state_with("oak_stairs", &[("facing", "east")]),
                false,
                false,
                false,
            ),
            (state("stone_slab"), false, false, false),
            (state("oak_leaves"), false, false, false),
            (state("barrier"), false, false, false),
            (state("pumpkin"), false, false, false),
            (state("melon"), false, false, false),
            (state("shulker_box"), false, false, false),
            (state("spruce_fence"), true, false, false),
            (state("nether_brick_fence"), false, false, false),
            (state("red_stained_glass_pane"), false, true, true),
            (state("iron_bars"), false, true, true),
            (state("copper_bars"), false, true, true),
            (state("brick_wall"), false, true, true),
            (gate("north"), true, false, true),
            (gate("east"), false, false, false),
        ] {
            let what = ferrite_data::blocks::state(east);
            let joined = |block| property(beside(block, east), "east");
            assert_eq!(
                joined("oak_fence") == Some("true"),
                fence,
                "fence, {what:?}"
            );
            assert_eq!(joined("glass_pane") == Some("true"), pane, "pane, {what:?}");
            assert_eq!(
                joined("copper_bars") == Some("true"),
                pane,
                "bars, {what:?}"
            );
            assert_eq!(
                joined("cobblestone_wall") == Some("low"),
                wall,
                "wall, {what:?}"
            );
        }
    }

    #[test]
    fn walls_grow_and_drop_their_post_under_what_stands_on_them() {
        let shape = |above: u16| {
            let mut grid = Grid::new();
            for x in 0..3 {
                grid.set([x, 64, 0], "cobblestone_wall");
            }
            let (mut updates, mut removed) = (Updates::default(), Vec::new());
            updates.block_changed([1, 64, 0]);
            updates.apply(&mut grid, &mut removed);
            grid.set_state([1, 65, 0], above);
            updates.block_changed([1, 65, 0]);
            updates.apply(&mut grid, &mut removed);
            let wall = grid.get([1, 64, 0]);
            ["west", "east", "north", "up"].map(|key| property(wall, key).unwrap())
        };
        assert_eq!(shape(state("air")), ["low", "low", "none", "false"]);
        assert_eq!(shape(state("stone")), ["tall", "tall", "none", "false"]);
        assert_eq!(shape(state("glass")), ["tall", "tall", "none", "false"]);
        assert_eq!(shape(state("torch")), ["low", "low", "none", "true"]);
        assert_eq!(shape(state("oak_fence")), ["low", "low", "none", "true"]);
        assert_eq!(
            shape(state("cobblestone_wall")),
            ["low", "low", "none", "true"],
            "a post stands on a post"
        );
    }

    /// Every fence, pane and wall vanilla placed in the fixture world keeps its state when its
    /// neighbours update it. Skipped when `vanilla/` is absent.
    #[test]
    fn vanilla_fixture_connections_are_stable() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Ok(registry) =
            ferrite_world::RuntimeRegistry::load(root.join("vanilla/26.3/generated"))
        else {
            return;
        };
        let source = super::super::anvil::AnvilChunkSource::new(
            root.join("vanilla/26.3/fixture-world/world"),
            registry,
        );
        let connecting = |state: u16| {
            block_name(state).is_some_and(|name| is_fence(name) || is_pane(name) || is_wall(name))
        };
        let load = |x, z| {
            source.ensure_chunk_loaded(x, z, std::time::Duration::from_secs(10));
        };
        let mut checked = 0;
        for (cx, cz) in (-12..12).flat_map(|x| (-12..12).map(move |z| (x, z))) {
            load(cx, cz);
            let sections = source.with_loaded_chunk(cx, cz, |chunk| {
                let holds = |section: &ferrite_world::ChunkSection| {
                    let palette = section.blocks().palette();
                    palette.iter().any(|&raw| connecting(raw as u16))
                };
                let sections = chunk.sections().iter().enumerate();
                sections
                    .filter(|(_, section)| holds(section))
                    .map(|(i, _)| chunk.min_y() + 16 * i as i32)
                    .collect::<Vec<_>>()
            });
            for min_y in sections.unwrap_or_default() {
                for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    load(cx + dx, cz + dz);
                }
                for i in 0..4096 {
                    let pos = [cx * 16 + i % 16, min_y + i / 256, cz * 16 + i / 16 % 16];
                    let state = BlockWorld::block(&*source, pos[0], pos[1], pos[2]).unwrap();
                    if !connecting(state) {
                        continue;
                    }
                    let mut shaped = state;
                    for side in SIDES.into_iter().chain([Direction::Up]) {
                        let other = neighbor(&*source, pos, side).unwrap();
                        shaped = update_shape(shaped, side, other, pos, &*source).unwrap_or(shaped);
                    }
                    assert_eq!(
                        ferrite_data::blocks::state(shaped),
                        ferrite_data::blocks::state(state),
                        "{pos:?}"
                    );
                    checked += 1;
                }
            }
        }
        assert!(checked > 100, "only {checked} blocks to check");
    }

    #[test]
    fn unsupported_blocks_break_with_their_state_and_cascade() {
        let mut grid = Grid::new();
        grid.set([0, 62, 0], "stone");
        grid.set([0, 63, 0], "dirt");
        let torch = grid.set([0, 64, 0], "torch");
        assert!(can_survive(torch, [0, 64, 0], &grid));

        // Breaking the dirt under the torch removes the torch in one propagation.
        grid.set([0, 63, 0], "air");
        let mut updates = Updates::default();
        updates.block_changed([0, 63, 0]);
        let mut removed = Vec::new();
        updates.apply(&mut grid, &mut removed);
        assert_eq!(removed, vec![([0, 64, 0], torch)]);
        assert_eq!(grid.get([0, 64, 0]), state("air"));
    }

    /// Two regions over one block map: `west` owns x < 16, the other owns x >= 16.
    struct Border {
        grid: Grid,
        west: bool,
        sent: Vec<([i32; 3], [i32; 3])>,
    }
    impl BlockWorld for Border {
        fn block(&self, x: i32, y: i32, z: i32) -> Option<u16> {
            self.grid.block(x, y, z)
        }
    }
    impl NeighborWorld for Border {
        fn set_block(&mut self, x: i32, y: i32, z: i32, state: u16) {
            assert!(self.owns(x, z), "a region wrote a block it does not own");
            self.grid.set_block(x, y, z, state);
        }
        fn owns(&self, x: i32, _: i32) -> bool {
            (x.div_euclid(16) < 1) == self.west
        }
        fn notify_foreign(&mut self, origin: [i32; 3], target: [i32; 3]) {
            self.sent.push((origin, target));
        }
    }

    /// A wall torch on the east side of the border hangs on the stone block west of it.
    fn border_with_wall_torch(west: bool) -> (Border, u16) {
        let mut grid = Grid::new();
        grid.set([15, 64, 0], "stone");
        let wall = state_with("wall_torch", &[("facing", "east")]);
        grid.set_state([16, 64, 0], wall);
        (
            Border {
                grid,
                west,
                sent: Vec::new(),
            },
            wall,
        )
    }

    /// Same-region baseline: both blocks are owned, so the torch breaks at once.
    #[test]
    fn a_wall_torch_breaks_when_its_support_goes_in_the_same_region() {
        let mut grid = Grid::new();
        grid.set([15, 64, 0], "stone");
        let wall = state_with("wall_torch", &[("facing", "east")]);
        grid.set_state([16, 64, 0], wall);
        grid.set([15, 64, 0], "air");
        let mut updates = Updates::default();
        updates.block_changed([15, 64, 0]);
        let mut removed = Vec::new();
        updates.apply(&mut grid, &mut removed);
        assert_eq!(removed, vec![([16, 64, 0], wall)]);
    }

    /// Cross-region: the support breaks in the west region. It must not write the east block,
    /// and it must hand the change to the east region, which then removes the torch.
    #[test]
    fn a_change_on_a_region_border_is_handed_to_the_owner_not_ignored() {
        let (mut west, wall) = border_with_wall_torch(true);
        west.grid.blocks.insert([15, 64, 0], state("air"));
        let mut updates = Updates::default();
        updates.block_changed([15, 64, 0]);
        let mut removed = Vec::new();
        updates.apply(&mut west, &mut removed);
        assert!(
            removed.is_empty(),
            "the west region must not break an east block"
        );
        assert_eq!(west.grid.get([16, 64, 0]), wall);
        assert_eq!(west.sent, vec![([15, 64, 0], [16, 64, 0])]);

        // The east region receives the origin as a remote change.
        let mut east = Border {
            grid: west.grid,
            west: false,
            sent: Vec::new(),
        };
        let mut updates = Updates::default();
        updates.remote_changed([15, 64, 0]);
        updates.apply(&mut east, &mut removed);
        assert_eq!(removed, vec![([16, 64, 0], wall)]);
        assert_eq!(east.grid.get([16, 64, 0]), state("air"));
        // The remote origin itself is not forwarded again; only the torch removal, a new local
        // change, is announced to the west region.
        assert_eq!(east.sent, vec![([16, 64, 0], [15, 64, 0])]);
    }

    /// A removal that cascades out of a remote change is a local change: it is forwarded on.
    #[test]
    fn a_cascade_after_a_remote_change_is_forwarded_to_the_next_owner() {
        let (mut east, wall) = border_with_wall_torch(false);
        east.grid.blocks.insert([15, 64, 0], state("air"));
        let mut updates = Updates::default();
        updates.remote_changed([15, 64, 0]);
        let mut removed = Vec::new();
        updates.apply(&mut east, &mut removed);
        assert_eq!(removed, vec![([16, 64, 0], wall)]);
        // The removed torch is a local change whose west neighbour belongs to the other region.
        assert_eq!(east.sent, vec![([16, 64, 0], [15, 64, 0])]);
    }

    #[test]
    fn a_remote_change_never_touches_blocks_beyond_the_owned_side() {
        let (mut west, wall) = border_with_wall_torch(true);
        let mut updates = Updates::default();
        updates.remote_changed([16, 63, 0]);
        let mut removed = Vec::new();
        updates.apply(&mut west, &mut removed);
        assert!(removed.is_empty());
        assert_eq!(west.grid.get([16, 64, 0]), wall);
        assert!(west.sent.is_empty());
    }

    #[test]
    fn full_blocks_named_lantern_need_no_support() {
        // Regression: `ends_with("lantern")` matched `sea_lantern` and `jack_o_lantern`, so a
        // block update next to one with nothing underneath turned it into air.
        let grid = Grid::new();
        for name in ["sea_lantern", "jack_o_lantern"] {
            assert!(can_survive(state(name), [0, 5, 0], &grid), "{name}");
        }
        // A real lantern still needs its floor, or its ceiling when it hangs.
        assert!(!can_survive(state("lantern"), [0, 5, 0], &grid));
        let hanging = state_with("lantern", &[("hanging", "true")]);
        assert!(!can_survive(hanging, [0, 5, 0], &grid));
    }

    #[test]
    fn mangrove_propagule_hanging_requires_mangrove_leaves_above_while_planted_needs_soil() {
        let mut grid = Grid::new();
        let hanging = state_with(
            "mangrove_propagule",
            &[
                ("age", "0"),
                ("hanging", "true"),
                ("stage", "0"),
                ("waterlogged", "false"),
            ],
        );
        let planted = state_with(
            "mangrove_propagule",
            &[
                ("age", "0"),
                ("hanging", "false"),
                ("stage", "0"),
                ("waterlogged", "false"),
            ],
        );
        assert!(!can_survive(hanging, [0, 5, 0], &grid));
        grid.blocks.insert([0, 6, 0], state("mangrove_leaves"));
        assert!(can_survive(hanging, [0, 5, 0], &grid));

        assert!(!can_survive(planted, [2, 5, 0], &grid));
        grid.blocks.insert([2, 4, 0], state("dirt"));
        assert!(can_survive(planted, [2, 5, 0], &grid));
    }

    #[test]
    fn frogspawn_needs_water_below_and_no_fluid_in_its_own_cell() {
        let mut grid = Grid::new();
        let spawn = state("frogspawn");
        assert!(
            !can_survive(spawn, [0, 5, 0], &grid),
            "air has no water support"
        );
        grid.blocks.insert([0, 4, 0], state("water"));
        assert!(can_survive(spawn, [0, 5, 0], &grid));
        grid.blocks.insert([0, 5, 0], state("water"));
        assert!(
            !can_survive(spawn, [0, 5, 0], &grid),
            "vanilla requires an empty fluid state at the spawn's own position"
        );
        grid.blocks.remove(&[0, 5, 0]);
        grid.blocks
            .insert([0, 4, 0], state_with("water", &[("level", "3")]));
        assert!(can_survive(spawn, [0, 5, 0], &grid), "flowing water counts");
    }
}
