//! `BlockItem.place`: which state a held block takes for the way it was clicked and for what
//! stands around it (`Block.getStateForPlacement`), and the second half of tall blocks and beds.

use ferrite_data::block_props::{self, FluidKind};
use ferrite_math::Direction;

use super::blocks::{property, with_props};
use super::neighbors::{
    BlockWorld, SIDES, block_name, can_survive, clockwise, direction_key, direction_of,
    face_supports_multiface, full_block, full_face, placed_shape, sturdy, tagged, tip_shape,
};

/// `UseOnContext`: the click on a block and the player behind it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Click {
    pub pos: [i32; 3],
    pub face: Direction,
    pub cursor: [f32; 3],
    /// The click hit the block from inside its shape.
    pub inside: bool,
    pub yaw: f32,
    pub pitch: f32,
    pub sneaking: bool,
    /// Random bits for what grows to a random shape.
    pub random: u32,
}

/// Where a block goes and what it becomes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Placement {
    pub pos: [i32; 3],
    pub state: u16,
    /// The upper half of a door or a tall plant, the head of a bed.
    pub other: Option<([i32; 3], u16)>,
}

/// `BlockItem.getBlock` of an item, without the namespace: only for items that place a block.
pub(super) fn block_of(item: &str) -> Option<&str> {
    let item = item.strip_prefix("minecraft:").unwrap_or(item);
    let block = match item {
        "redstone" => "redstone_wire",
        "string" => "tripwire",
        "wheat_seeds" => "wheat",
        "beetroot_seeds" => "beetroots",
        "pumpkin_seeds" => "pumpkin_stem",
        "melon_seeds" => "melon_stem",
        "carrot" => "carrots",
        "potato" => "potatoes",
        "torchflower_seeds" => "torchflower_crop",
        "pitcher_pod" => "pitcher_crop",
        "cocoa_beans" => "cocoa",
        "sweet_berries" => "sweet_berry_bush",
        "glow_berries" => "cave_vines",
        "powder_snow_bucket" => "powder_snow",
        // The harvest shares its name with the crop.
        "wheat" | "air" => return None,
        _ => item,
    };
    ferrite_data::blocks::default_state(block).map(|_| block)
}

/// `GameMasterBlockItem`: only an operator in creative mode places these.
pub(super) fn is_game_master(block: &str) -> bool {
    matches!(
        block,
        "command_block"
            | "chain_command_block"
            | "repeating_command_block"
            | "structure_block"
            | "jigsaw"
            | "test_block"
            | "test_instance_block"
    )
}

/// The wall block of a `StandingAndWallBlockItem`, and whether the item's other block hangs
/// from a ceiling (`HangingSignItem`) instead of standing on the floor.
fn wall_variant(block: &str) -> Option<(String, bool)> {
    let wall = if let Some(kind) = block.strip_suffix("_hanging_sign") {
        return Some((format!("{kind}_wall_hanging_sign"), true));
    } else if block == "torch" {
        "wall_torch".to_owned()
    } else if let Some(kind) = block.strip_suffix("_coral_fan") {
        format!("{kind}_coral_wall_fan")
    } else {
        let part = ["_torch", "_sign", "_banner", "_skull", "_head"]
            .into_iter()
            .find(|part| block.ends_with(part))?;
        format!("{}_wall{part}", block.strip_suffix(part)?)
    };
    ferrite_data::blocks::default_state(&wall).map(|_| (wall, false))
}

/// `Direction.fromYRot`.
fn horizontal(yaw: f32) -> Direction {
    [
        Direction::South,
        Direction::West,
        Direction::North,
        Direction::East,
    ][((f64::from(yaw) / 90.0 + 0.5).floor() as i64).rem_euclid(4) as usize]
}

/// `Mth.sin` and `Mth.cos`: a table of 65536 steps, so a look straight along an axis has the
/// signs vanilla gives it.
fn sin_cos(radians: f32) -> (f32, f32) {
    let at = |offset: f64| {
        let index = (f64::from(radians) * 10_430.378_350_470_453 + offset) as i64 & 65_535;
        (index as f64 / 10_430.378_350_470_453).sin() as f32
    };
    (at(0.0), at(16_384.0))
}

/// `Direction.orderedByNearest`.
fn by_look(yaw: f32, pitch: f32) -> [Direction; 6] {
    let (pitch_sin, pitch_cos) = sin_cos(pitch * (std::f32::consts::PI / 180.0));
    let (yaw_sin, yaw_cos) = sin_cos(-yaw * (std::f32::consts::PI / 180.0));
    let (x, y, z) = (
        yaw_sin.abs() * pitch_cos,
        pitch_sin.abs(),
        yaw_cos.abs() * pitch_cos,
    );
    let pick = |first, a, b| if first { a } else { b };
    let along_x = pick(yaw_sin > 0.0, Direction::East, Direction::West);
    let along_y = pick(pitch_sin < 0.0, Direction::Up, Direction::Down);
    let along_z = pick(yaw_cos > 0.0, Direction::South, Direction::North);
    let [a, b, c] = if yaw_sin.abs() > yaw_cos.abs() {
        if y > x {
            [along_y, along_x, along_z]
        } else if z > y {
            [along_x, along_z, along_y]
        } else {
            [along_x, along_y, along_z]
        }
    } else if y > z {
        [along_y, along_z, along_x]
    } else if x > y {
        [along_z, along_x, along_y]
    } else {
        [along_z, along_y, along_x]
    };
    [a, b, c, c.opposite(), b.opposite(), a.opposite()]
}

/// `RotationSegment.convertToSegment`.
fn segment(degrees: f32) -> i32 {
    ((f64::from(degrees) * 16.0 / 360.0 + 0.5).floor() as i64).rem_euclid(16) as i32
}

fn is_horizontal(direction: Direction) -> bool {
    !matches!(direction, Direction::Up | Direction::Down)
}

fn same_axis(a: Direction, b: Direction) -> bool {
    a == b || a == b.opposite()
}

fn axis(direction: Direction) -> &'static str {
    match direction {
        Direction::East | Direction::West => "x",
        Direction::Up | Direction::Down => "y",
        Direction::North | Direction::South => "z",
    }
}

fn step(pos: [i32; 3], direction: Direction) -> [i32; 3] {
    let (x, y, z) = direction.step();
    [pos[0] + x, pos[1] + y, pos[2] + z]
}

fn set(state: u16, key: &str, value: &str) -> u16 {
    with_props(state, &[(key, value)]).unwrap_or(state)
}

fn flag(state: u16, key: &str, value: bool) -> u16 {
    set(state, key, if value { "true" } else { "false" })
}

fn number(state: u16, key: &str) -> i32 {
    property(state, key)
        .and_then(|value| value.parse().ok())
        .unwrap_or(0)
}

/// `FluidState.is(FluidTags.WATER)` with the amount of water.
fn water_amount(state: u16) -> Option<u8> {
    match block_props::get(state).fluid {
        Some((FluidKind::Water | FluidKind::FlowingWater, amount, _)) => Some(amount),
        _ => None,
    }
}

/// `FluidState.is(Fluids.WATER)`: a source.
fn water_source(state: u16) -> bool {
    matches!(
        block_props::get(state).fluid,
        Some((FluidKind::Water, _, _))
    )
}

/// The counted property of blocks that pile up in one cell, and its highest value.
fn pile(block: &str) -> Option<(&'static str, i32)> {
    match block {
        "sea_pickle" => Some(("pickles", 4)),
        "turtle_egg" => Some(("eggs", 4)),
        "leaf_litter" => Some(("segment_amount", 4)),
        "pink_petals" | "wildflowers" => Some(("flower_amount", 4)),
        _ if is_candle(block) => Some(("candles", 4)),
        _ => None,
    }
}

fn is_candle(block: &str) -> bool {
    block == "candle" || block.ends_with("_candle")
}

fn is_multiface(block: &str) -> bool {
    matches!(block, "glow_lichen" | "sculk_vein" | "resin_clump")
}

/// The base of a door, plant or slab that has a second cell above it.
fn is_tall(block: &str) -> bool {
    tagged("doors", block)
        || matches!(
            block,
            "sunflower"
                | "lilac"
                | "rose_bush"
                | "peony"
                | "tall_grass"
                | "large_fern"
                | "pitcher_plant"
                | "small_dripleaf"
        )
}

/// The head and stem of a growing plant, and the way it grows.
fn growing(block: &str) -> Option<(&'static str, Direction)> {
    match block {
        "kelp" => Some(("kelp_plant", Direction::Up)),
        "twisting_vines" => Some(("twisting_vines_plant", Direction::Up)),
        "weeping_vines" => Some(("weeping_vines_plant", Direction::Down)),
        "cave_vines" => Some(("cave_vines_plant", Direction::Down)),
        _ => None,
    }
}

/// `BlockPlaceContext`.
struct Context<'a, W> {
    world: &'a W,
    block: &'a str,
    click: Click,
    /// The cell the block goes into.
    pos: [i32; 3],
    old: u16,
    /// The clicked block itself is replaced.
    replacing: bool,
    /// The click, seen from the corner of `pos`.
    at: [f64; 3],
}

impl<W: BlockWorld> Context<'_, W> {
    fn state(&self, pos: [i32; 3]) -> u16 {
        self.world.block(pos[0], pos[1], pos[2]).unwrap_or(0)
    }

    fn beside(&self, direction: Direction) -> u16 {
        self.state(step(self.pos, direction))
    }

    fn look(&self) -> Direction {
        horizontal(self.click.yaw)
    }

    /// `getNearestLookingDirections`: the clicked block first, then by the look.
    fn looks(&self) -> [Direction; 6] {
        let mut looks = by_look(self.click.yaw, self.click.pitch);
        if !self.replacing {
            let behind = self.click.face.opposite();
            let at = looks.iter().position(|&look| look == behind).unwrap_or(0);
            looks[..=at].rotate_right(1);
        }
        looks
    }

    fn survives(&self, state: u16) -> bool {
        can_survive(state, self.pos, self.world)
    }

    /// The upper half of a slab, stair or trapdoor was clicked.
    fn upper(&self) -> bool {
        match self.click.face {
            Direction::Down => true,
            Direction::Up => false,
            _ => self.at[1] > 0.5,
        }
    }

    /// The first horizontal look that holds the block: its `facing` is that look or, for
    /// everything hung on a wall, the way back.
    fn against_wall(&self, state: u16, toward: bool, holds: impl Fn(u16) -> bool) -> Option<u16> {
        self.looks()
            .into_iter()
            .filter(|&look| is_horizontal(look))
            .map(|look| {
                let facing = if toward { look } else { look.opposite() };
                set(state, "facing", direction_key(facing))
            })
            .find(|&state| holds(state))
    }

    /// `WallHangingSignBlock.canPlace`.
    fn sign_bracket(&self, state: u16) -> bool {
        let Some(facing) = property(state, "facing").and_then(direction_of) else {
            return false;
        };
        let side = clockwise(facing);
        [side, side.opposite()].into_iter().any(|side| {
            let beside = self.beside(side);
            if block_name(beside).is_some_and(|name| tagged("wall_hanging_signs", name)) {
                property(beside, "facing")
                    .and_then(direction_of)
                    .is_some_and(|other| same_axis(other, facing))
            } else {
                sturdy(beside, side.opposite())
            }
        })
    }

    /// `getStateForPlacement` of the wall block of a `StandingAndWallBlockItem`.
    fn wall_state(&self, wall: &str) -> Option<u16> {
        let state = flag(
            ferrite_data::blocks::default_state(wall)?,
            "waterlogged",
            water_source(self.old),
        );
        if wall.ends_with("_wall_hanging_sign") {
            return self
                .looks()
                .into_iter()
                .filter(|&look| is_horizontal(look) && !same_axis(look, self.click.face))
                .map(|look| set(state, "facing", direction_key(look.opposite())))
                .find(|&state| self.survives(state) && self.sign_bracket(state));
        }
        if wall.ends_with("_skull") || wall.ends_with("_head") {
            return self.against_wall(state, false, |state| {
                let behind = property(state, "facing").and_then(direction_of);
                behind.is_some_and(|facing| {
                    !can_be_replaced(self, self.beside(facing.opposite()), false)
                })
            });
        }
        self.against_wall(state, false, |state| self.survives(state))
    }

    /// `StandingAndWallBlockItem.getPlacementState`.
    fn standing_or_wall(&self, standing: u16, wall: &str, hangs: bool) -> Option<u16> {
        let on = if hangs {
            Direction::Up
        } else {
            Direction::Down
        };
        let wall = self.wall_state(wall);
        self.looks()
            .into_iter()
            .filter(|&look| look != on.opposite())
            .filter_map(|look| if look == on { Some(standing) } else { wall })
            .find(|&state| self.survives(state))
    }

    /// `CeilingHangingSignBlock.getStateForPlacement`.
    fn ceiling_sign(&self, state: u16) -> u16 {
        let above = self.beside(Direction::Up);
        let look = self.look();
        let mut middle = !full_face(above, Direction::Down) || self.click.sneaking;
        if !self.click.sneaking
            && block_name(above).is_some_and(|name| tagged("all_hanging_signs", name))
        {
            let along = match property(above, "facing").and_then(direction_of) {
                Some(facing) => same_axis(facing, look),
                None => match number(above, "rotation") {
                    0 | 8 => same_axis(look, Direction::North),
                    4 | 12 => same_axis(look, Direction::East),
                    _ => false,
                },
            };
            middle &= !along;
        }
        let rotation = if middle {
            segment(self.click.yaw + 180.0)
        } else {
            match look.opposite() {
                Direction::South => 0,
                Direction::West => 4,
                Direction::North => 8,
                _ => 12,
            }
        };
        set(
            flag(state, "attached", middle),
            "rotation",
            &rotation.to_string(),
        )
    }

    /// `FaceAttachedHorizontalDirectionalBlock.getStateForPlacement`.
    fn face_attached(&self, state: u16) -> Option<u16> {
        self.looks()
            .into_iter()
            .map(|look| {
                let (face, facing) = match look {
                    Direction::Up => ("ceiling", self.look()),
                    Direction::Down => ("floor", self.look()),
                    _ => ("wall", look.opposite()),
                };
                set(set(state, "face", face), "facing", direction_key(facing))
            })
            .find(|&state| self.survives(state))
    }

    /// `BellBlock.getStateForPlacement`.
    fn bell(&self, state: u16) -> Option<u16> {
        let face = self.click.face;
        let hung = |state, attachment| {
            let state = set(state, "attachment", attachment);
            Some(state).filter(|&state| self.survives(state))
        };
        if !is_horizontal(face) {
            let state = set(state, "facing", direction_key(self.look()));
            return hung(
                state,
                if face == Direction::Down {
                    "ceiling"
                } else {
                    "floor"
                },
            );
        }
        let held = |side: Direction| sturdy(self.beside(side), side.opposite());
        let state = set(state, "facing", direction_key(face.opposite()));
        let walls = if held(face) && held(face.opposite()) {
            "double_wall"
        } else {
            "single_wall"
        };
        hung(state, walls).or_else(|| {
            let floor = held(Direction::Down);
            hung(state, if floor { "floor" } else { "ceiling" })
        })
    }

    /// `ChestBlock.getStateForPlacement` and `CopperChestBlock.getStateForPlacement`.
    fn chest(&self, state: u16) -> u16 {
        let copper = |name: &str| tagged("copper_chests", name);
        let partner = |side: Direction| {
            let beside = self.beside(side);
            let name = block_name(beside)?;
            (name == self.block || copper(name) && copper(self.block))
                .then(|| property(beside, "type") == Some("single"))
                .filter(|&single| single)
                .and_then(|_| property(beside, "facing"))
                .and_then(direction_of)
        };
        let mut facing = self.look().opposite();
        let mut half = "single";
        let face = self.click.face;
        if self.click.sneaking {
            if is_horizontal(face)
                && let Some(other) = partner(face.opposite())
                && !same_axis(other, face)
            {
                facing = other;
                half = if clockwise(other).opposite() == face.opposite() {
                    "right"
                } else {
                    "left"
                };
            }
        } else if partner(clockwise(facing)) == Some(facing) {
            half = "left";
        } else if partner(clockwise(facing).opposite()) == Some(facing) {
            half = "right";
        }
        let state = set(set(state, "facing", direction_key(facing)), "type", half);
        if half == "single" || !copper(self.block) {
            return state;
        }
        let toward = if half == "left" {
            clockwise(facing)
        } else {
            clockwise(facing).opposite()
        };
        // The pair takes the less weathered copper, and loses its wax unless both have it.
        let Some(other) = block_name(self.beside(toward)) else {
            return state;
        };
        let age = |name: &str| {
            ["exposed_", "weathered_", "oxidized_"]
                .iter()
                .position(|stage| name.contains(stage))
                .map_or(0, |at| at + 1)
        };
        let waxed = |name: &str| name.starts_with("waxed_");
        let mut name = if age(self.block) <= age(other) {
            self.block
        } else {
            other
        };
        if waxed(self.block) != waxed(other) {
            name = name.trim_start_matches("waxed_");
        }
        like(name, state)
    }

    /// `DoorBlock.getHinge`.
    fn hinge(&self) -> &'static str {
        let look = self.look();
        let right = clockwise(look);
        let left = right.opposite();
        let above = step(self.pos, Direction::Up);
        let full = |side| {
            i32::from(full_block(self.beside(side)))
                + i32::from(full_block(self.state(step(above, side))))
        };
        let door = |side| {
            let beside = self.beside(side);
            block_name(beside).is_some_and(|name| tagged("doors", name))
                && property(beside, "half") == Some("lower")
        };
        let balance = full(right) - full(left);
        if door(left) && !door(right) || balance > 0 {
            return "right";
        }
        if door(right) && !door(left) || balance < 0 {
            return "left";
        }
        let [x, _, z] = self.at;
        let right_side = match look {
            Direction::West => z < 0.5,
            Direction::East => z > 0.5,
            Direction::North => x > 0.5,
            _ => x < 0.5,
        };
        if right_side { "right" } else { "left" }
    }

    /// `BambooStalkBlock.getStateForPlacement`.
    fn bamboo(&self, state: u16) -> Option<u16> {
        if block_props::get(self.old).fluid.is_some() {
            return None;
        }
        let below = self.beside(Direction::Down);
        match block_name(below)? {
            "bamboo_sapling" => Some(set(state, "age", "0")),
            "bamboo" => Some(set(
                state,
                "age",
                if number(below, "age") > 0 { "1" } else { "0" },
            )),
            name if tagged("supports_bamboo", name) => {
                let above = self.beside(Direction::Up);
                if block_name(above) == Some("bamboo") {
                    Some(set(state, "age", property(above, "age")?))
                } else {
                    ferrite_data::blocks::default_state("bamboo_sapling")
                }
            }
            _ => None,
        }
    }

    /// `ConcretePowderBlock.shouldSolidify`.
    fn hardens(&self) -> bool {
        let wet = |state| water_amount(state).is_some();
        wet(self.old)
            || [
                Direction::Up,
                Direction::North,
                Direction::South,
                Direction::West,
                Direction::East,
            ]
            .into_iter()
            .any(|side| {
                let beside = self.beside(side);
                wet(beside) && !sturdy(beside, side.opposite())
            })
    }

    /// `MultifaceBlock.getStateForPlacement`.
    fn multiface(&self, state: u16) -> Option<u16> {
        let again = block_name(self.old) == Some(self.block);
        let state = if again {
            self.old
        } else {
            flag(state, "waterlogged", water_source(self.old))
        };
        self.looks()
            .into_iter()
            .filter(|&look| !again || property(self.old, direction_key(look)) != Some("true"))
            .find(|&look| face_supports_multiface(self.beside(look), look))
            .map(|look| flag(state, direction_key(look), true))
    }

    /// `VineBlock.getStateForPlacement`.
    fn vine(&self, state: u16) -> Option<u16> {
        let again = block_name(self.old) == Some("vine");
        let state = if again { self.old } else { state };
        let above = self.beside(Direction::Up);
        self.looks()
            .into_iter()
            .filter(|&look| look != Direction::Down)
            .filter(|&look| !again || property(self.old, direction_key(look)) != Some("true"))
            .find(|&look| {
                face_supports_multiface(self.beside(look), look)
                    || is_horizontal(look)
                        && block_name(above) == Some("vine")
                        && property(above, direction_key(look)) == Some("true")
            })
            .map(|look| flag(state, direction_key(look), true))
            .or(again.then_some(self.old))
    }

    /// `SpeleothemBlock.getStateForPlacement`.
    fn speleothem(&self, state: u16) -> Option<u16> {
        let tip = if self.click.pitch < 0.0 {
            Direction::Down
        } else {
            Direction::Up
        };
        let state = [tip, tip.opposite()]
            .into_iter()
            .map(|tip| set(state, "vertical_direction", direction_key(tip)))
            .find(|&state| self.survives(state))?;
        Some(tip_shape(state, self.pos, self.world, !self.click.sneaking))
    }

    /// `Block.getStateForPlacement` of the block, the wall variant aside.
    fn placed(&self) -> Option<u16> {
        let block = self.block;
        let default = ferrite_data::blocks::default_state(block)?;
        let look = self.look();
        let back = look.opposite();
        let face = self.click.face;
        let facing = |state, direction| set(state, "facing", direction_key(direction));
        let again = block_name(self.old) == Some(block);
        if again {
            if let Some((key, most)) = pile(block) {
                let count = (number(self.old, key) + 1).min(most);
                return Some(set(self.old, key, &count.to_string()));
            }
            if block == "snow" {
                let layers = (number(self.old, "layers") + 1).min(8);
                return Some(set(self.old, "layers", &layers.to_string()));
            }
            if block.ends_with("_slab") {
                return with_props(self.old, &[("type", "double"), ("waterlogged", "false")]);
            }
        }
        // The full amount is what `isFull` asks of coral and conduits.
        let full = water_amount(self.old) == Some(8);
        let wet = if block.contains("coral") || block == "conduit" {
            full
        } else {
            block != "light" && water_source(self.old)
        };
        let state = flag(default, "waterlogged", wet);
        let state = if property(state, "axis").is_some() {
            set(state, "axis", axis(face))
        } else {
            state
        };
        Some(match block {
            "bamboo" => return self.bamboo(state),
            "bell" => return self.bell(state),
            "vine" => return self.vine(state),
            _ if is_multiface(block) => return self.multiface(state),
            _ if tagged("speleothems", block) => return self.speleothem(state),
            _ if growing(block).is_some() => {
                let (stem, way) = growing(block)?;
                if block == "kelp" && !full {
                    return None;
                }
                let ahead = block_name(self.beside(way));
                if ahead == Some(block) || ahead == Some(stem) {
                    ferrite_data::blocks::default_state(stem)?
                } else {
                    let age = self.click.random % 25;
                    set(state, "age", &age.to_string())
                }
            }
            "seagrass" if !full => return None,
            "ladder" => {
                let behind = self.beside(face.opposite());
                if !self.replacing
                    && block_name(behind) == Some(block)
                    && property(behind, "facing") == Some(direction_key(face))
                {
                    return None;
                }
                return self.against_wall(state, false, |state| self.survives(state));
            }
            "tripwire_hook" | "shelf_mushroom" => {
                return self.against_wall(state, false, |state| self.survives(state));
            }
            "cocoa" => return self.against_wall(state, true, |state| self.survives(state)),
            _ if block.ends_with("_hanging_sign") => self.ceiling_sign(state),
            _ if property(state, "hanging").is_some() && block.ends_with("lantern") => {
                return self
                    .looks()
                    .into_iter()
                    .filter(|&look| !is_horizontal(look))
                    .map(|look| flag(state, "hanging", look == Direction::Up))
                    .find(|&state| self.survives(state));
            }
            "mangrove_propagule" => set(state, "age", "4"),
            "lever" | "grindstone" => return self.face_attached(state),
            _ if tagged("buttons", block) => return self.face_attached(state),
            _ if block.ends_with("_banner") || tagged("standing_signs", block) => set(
                state,
                "rotation",
                &segment(self.click.yaw + 180.0).to_string(),
            ),
            _ if block.ends_with("_skull") || block.ends_with("_head") => {
                set(state, "rotation", &segment(self.click.yaw).to_string())
            }
            _ if tagged("rails", block) => {
                let shape = if axis(look) == "x" {
                    "east_west"
                } else {
                    "north_south"
                };
                set(state, "shape", shape)
            }
            _ if tagged("anvil", block) => facing(state, clockwise(look)),
            "barrel"
            | "dispenser"
            | "dropper"
            | "piston"
            | "sticky_piston"
            | "command_block"
            | "chain_command_block"
            | "repeating_command_block" => facing(
                state,
                by_look(self.click.yaw, self.click.pitch)[0].opposite(),
            ),
            "observer" => facing(state, by_look(self.click.yaw, self.click.pitch)[0]),
            "crafter" => {
                let front = by_look(self.click.yaw, self.click.pitch)[0].opposite();
                let top = match front {
                    Direction::Down => back,
                    Direction::Up => look,
                    _ => Direction::Up,
                };
                orientation(state, front, top)
            }
            "jigsaw" => orientation(
                state,
                face,
                if is_horizontal(face) {
                    Direction::Up
                } else {
                    back
                },
            ),
            "hopper" => facing(
                state,
                if is_horizontal(face) {
                    face.opposite()
                } else {
                    Direction::Down
                },
            ),
            "end_rod" => {
                let behind = self.beside(face.opposite());
                let turned = block_name(behind) == Some(block)
                    && property(behind, "facing") == Some(direction_key(face));
                facing(state, if turned { face.opposite() } else { face })
            }
            "amethyst_cluster"
            | "large_amethyst_bud"
            | "medium_amethyst_bud"
            | "small_amethyst_bud" => facing(state, face),
            _ if block.ends_with("lightning_rod") || tagged("shulker_boxes", block) => {
                facing(state, face)
            }
            "campfire" | "soul_campfire" => {
                let smokes = block_name(self.beside(Direction::Down)) == Some("hay_block");
                let state = flag(state, "signal_fire", smokes);
                facing(flag(state, "lit", !wet), look)
            }
            "decorated_pot" | "calibrated_sculk_sensor" => facing(state, look),
            "big_dripleaf" => {
                let below = self.beside(Direction::Down);
                match block_name(below) {
                    Some("big_dripleaf" | "big_dripleaf_stem") => {
                        set(state, "facing", property(below, "facing")?)
                    }
                    _ => facing(state, back),
                }
            }
            "farmland" | "dirt_path" => {
                let above = self.beside(Direction::Up);
                let covered = super::neighbors::is_solid(above)
                    && !block_name(above).is_some_and(|name| {
                        if block == "farmland" {
                            tagged("maintains_farmland", name)
                        } else {
                            tagged("fence_gates", name)
                        }
                    });
                if covered {
                    ferrite_data::blocks::default_state("dirt")?
                } else {
                    state
                }
            }
            "potent_sulfur" => self.potent_sulfur(state),
            _ if block.ends_with("_concrete_powder") => {
                if self.hardens() {
                    ferrite_data::blocks::default_state(block.strip_suffix("_powder")?)?
                } else {
                    state
                }
            }
            _ if tagged("leaves", block) => flag(state, "persistent", true),
            _ if block.ends_with("_slab") => {
                set(state, "type", if self.upper() { "top" } else { "bottom" })
            }
            _ if block.ends_with("_stairs") => facing(
                set(state, "half", if self.upper() { "top" } else { "bottom" }),
                look,
            ),
            _ if tagged("trapdoors", block) => {
                let beside = !self.replacing && is_horizontal(face);
                let top = if beside {
                    self.at[1] > 0.5
                } else {
                    face != Direction::Up
                };
                facing(
                    set(state, "half", if top { "top" } else { "bottom" }),
                    if beside { face } else { back },
                )
            }
            _ if tagged("doors", block) => facing(set(state, "hinge", self.hinge()), look),
            _ if tagged("fence_gates", block) || tagged("beds", block) => facing(state, look),
            _ if block.ends_with("chest") && property(state, "type").is_some() => self.chest(state),
            // Furnaces, diodes, carved pumpkins, looms, glazed terracotta and all the others
            // that turn to the player.
            _ if property(state, "facing").is_some() => facing(state, back),
            _ => state,
        })
    }

    /// `MossyCarpetBlock.createTopperWithSideChance`: the carpet climbs the blocks beside it.
    fn carpet_side(&self, above: [i32; 3]) -> Option<u16> {
        let there = self.state(above);
        let carpet = block_name(there) == Some("pale_moss_carpet");
        if carpet && property(there, "bottom") == Some("true")
            || !carpet && !block_props::get(there).replaceable
        {
            return None;
        }
        let empty = with_props(
            ferrite_data::blocks::default_state("pale_moss_carpet")?,
            &[("bottom", "false")],
        )?;
        let mut state = empty;
        for (at, side) in SIDES.into_iter().enumerate() {
            let held = face_supports_multiface(self.state(step(above, side)), side);
            if held && self.click.random >> (8 + at) & 1 != 0 {
                state = set(state, direction_key(side), "low");
            }
        }
        (state != empty && state != there).then_some(state)
    }

    /// `PotentSulfurBlock.validBlockState` of a new block.
    fn potent_sulfur(&self, state: u16) -> u16 {
        let below = self.beside(Direction::Down);
        let still = match block_props::get(below).fluid {
            None | Some((FluidKind::Water | FluidKind::Lava, ..)) => true,
            Some(_) => false,
        };
        let erupts = |tag| still && block_name(below).is_some_and(|name| tagged(tag, name));
        let mode = if !water_source(self.beside(Direction::Up)) {
            "dry"
        } else if erupts("causes_continuous_geyser_eruptions") {
            "continuous"
        } else if erupts("causes_periodic_geyser_eruptions") {
            "dormant"
        } else {
            "wet"
        };
        set(state, "potent_sulfur_state", mode)
    }
}

/// `FrontAndTop.fromFrontAndTop`.
fn orientation(state: u16, front: Direction, top: Direction) -> u16 {
    let name = format!("{}_{}", direction_key(front), direction_key(top));
    set(state, "orientation", &name)
}

/// `Block.withPropertiesOf`.
fn like(block: &str, state: u16) -> u16 {
    let Some((_, props)) = ferrite_data::blocks::state(state) else {
        return state;
    };
    ferrite_data::blocks::state_id(block, props).unwrap_or(state)
}

/// `Block.canBeReplaced(BlockState, BlockPlaceContext)` with the held block; `clicked` is
/// `replacingClickedOnBlock`.
fn can_be_replaced<W: BlockWorld>(context: &Context<'_, W>, state: u16, clicked: bool) -> bool {
    let Some(name) = block_name(state) else {
        return false;
    };
    let mine = name == context.block;
    if let Some((key, most)) = pile(name)
        && mine
        && !context.click.sneaking
        && number(state, key) < most
    {
        return true;
    }
    let face = context.click.face;
    match name {
        "pitcher_crop" => false,
        "scaffolding" => mine,
        "vine" => {
            let faces = ["up", "north", "east", "south", "west"];
            faces
                .iter()
                .any(|side| property(state, side) != Some("true"))
        }
        "snow" => match number(state, "layers") {
            layers if mine && layers < 8 => !clicked || face == Direction::Up,
            layers => layers == 1,
        },
        _ if is_multiface(name) => {
            !mine
                || SIDES
                    .into_iter()
                    .chain([Direction::Up, Direction::Down])
                    .any(|side| property(state, direction_key(side)) != Some("true"))
        }
        _ if name.ends_with("_slab") => {
            if !mine || property(state, "type") == Some("double") {
                return false;
            }
            if !clicked {
                return true;
            }
            let above = f64::from(context.click.cursor[1]) > 0.5;
            if property(state, "type") == Some("bottom") {
                face == Direction::Up || above && is_horizontal(face)
            } else {
                face == Direction::Down || !above && is_horizontal(face)
            }
        }
        _ => block_props::get(state).replaceable && !mine,
    }
}

/// `ScaffoldingBlockItem.updatePlacementContext`: scaffolding clicked with scaffolding grows at
/// its far end.
fn scaffolding_end<W: BlockWorld>(context: &Context<'_, W>) -> Option<[i32; 3]> {
    let click = context.click;
    if block_name(context.old) != Some("scaffolding") {
        return Some(context.pos)
            .filter(|&pos| super::neighbors::scaffolding_distance(pos, context.world) < 7);
    }
    let way = if click.sneaking {
        if click.inside {
            click.face.opposite()
        } else {
            click.face
        }
    } else if click.face == Direction::Up {
        horizontal(click.yaw)
    } else {
        Direction::Up
    };
    let mut pos = step(context.pos, way);
    let mut across = 0;
    while across < 7 {
        let state = context.world.block(pos[0], pos[1], pos[2])?;
        if block_name(state) != Some("scaffolding") {
            return can_be_replaced(context, state, true).then_some(pos);
        }
        pos = step(pos, way);
        across += i32::from(is_horizontal(way));
    }
    None
}

/// `BlockItem.place` up to `setBlock`: the cell and the state of `block` (see [`block_of`]) for
/// `click`, or `None` when it cannot go there.
pub(super) fn place(world: &impl BlockWorld, block: &str, click: Click) -> Option<Placement> {
    let clicked = world.block(click.pos[0], click.pos[1], click.pos[2])?;
    let mut context = Context {
        world,
        block,
        click,
        pos: click.pos,
        old: clicked,
        replacing: true,
        at: click.cursor.map(f64::from),
    };
    if !can_be_replaced(&context, clicked, true) {
        context.replacing = false;
        context.pos = step(click.pos, click.face);
        context.old = world.block(context.pos[0], context.pos[1], context.pos[2])?;
        for axis in 0..3 {
            context.at[axis] -= f64::from(context.pos[axis] - click.pos[axis]);
        }
        if !can_be_replaced(&context, context.old, false) {
            return None;
        }
    }
    if block == "scaffolding" {
        context.pos = scaffolding_end(&context)?;
        context.old = context.state(context.pos);
    }
    let above = step(context.pos, Direction::Up);
    let free = |pos: [i32; 3]| {
        world
            .block(pos[0], pos[1], pos[2])
            .is_some_and(|state| can_be_replaced(&context, state, context.replacing))
    };
    if is_tall(block) && !free(above) {
        return None;
    }
    let mut state = context.placed()?;
    if let Some((wall, hangs)) = wall_variant(block) {
        state = context.standing_or_wall(state, &wall, hangs)?;
    } else if block != "scaffolding" && !can_survive(state, context.pos, world) {
        return None;
    }
    let state = placed_shape(state, context.pos, world);
    let other = if is_tall(block) {
        let upper = set(state, "half", "upper");
        let wet = water_amount(context.state(above)).is_some();
        Some((above, flag(upper, "waterlogged", wet)))
    } else if tagged("beds", block) {
        let head = step(context.pos, context.look());
        if !free(head) {
            return None;
        }
        Some((head, set(state, "part", "head")))
    } else if block == "pale_moss_carpet" {
        context.carpet_side(above).map(|side| (above, side))
    } else {
        None
    };
    Some(Placement {
        pos: context.pos,
        state,
        other,
    })
}

/// `CropBlock.hasSufficientLight` and the shade of `MushroomBlock.canSurvive`, at the raw
/// brightness of the block's cell.
pub(super) fn has_light(state: u16, light: Option<u8>, ground: u16) -> bool {
    let (Some(name), Some(light)) = (block_name(state), light) else {
        return true;
    };
    match name {
        "wheat" | "carrots" | "potatoes" | "beetroots" | "torchflower_crop" | "pitcher_crop" => {
            light >= 8
        }
        "brown_mushroom" | "red_mushroom" => {
            light < 13
                || block_name(ground)
                    .is_some_and(|name| tagged("overrides_mushroom_light_requirement", name))
        }
        _ => true,
    }
}

/// `BlockItem.updateBlockStateFromTag`: the item's `minecraft:block_state` component.
pub(super) fn with_item_state(state: u16, item: &ferrite_item::ItemStack) -> u16 {
    let Some(ferrite_nbt::Tag::Compound(wanted)) =
        ferrite_item::component_id("minecraft:block_state")
            .and_then(|id| item.effective_component(id))
            .and_then(|component| component.to_nbt().ok())
    else {
        return state;
    };
    wanted
        .iter()
        .fold(state, |state, (key, value)| match value {
            ferrite_nbt::Tag::String(value) => set(state, key, value),
            _ => state,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct Grid(HashMap<[i32; 3], u16>);

    impl BlockWorld for Grid {
        fn block(&self, x: i32, y: i32, z: i32) -> Option<u16> {
            Some(self.get([x, y, z]))
        }
    }

    impl Grid {
        /// A stone floor at y 0 around the origin.
        fn floor() -> Self {
            Self::floor_of("stone")
        }

        fn floor_of(block: &str) -> Self {
            Self(
                (-3..=3)
                    .flat_map(|x| (-3..=3).map(move |z| [x, 0, z]))
                    .map(|pos| (pos, state(block)))
                    .collect(),
            )
        }

        fn get(&self, pos: [i32; 3]) -> u16 {
            *self.0.get(&pos).unwrap_or(&state("air"))
        }

        fn with(mut self, pos: [i32; 3], state: u16) -> Self {
            self.0.insert(pos, state);
            self
        }
    }

    fn state(name: &str) -> u16 {
        ferrite_data::blocks::default_state(name).unwrap()
    }

    fn click(pos: [i32; 3], face: Direction) -> Click {
        let mut cursor = [0.5; 3];
        match face {
            Direction::Down => cursor[1] = 0.0,
            Direction::Up => cursor[1] = 1.0,
            Direction::North => cursor[2] = 0.0,
            Direction::South => cursor[2] = 1.0,
            Direction::West => cursor[0] = 0.0,
            Direction::East => cursor[0] = 1.0,
        }
        Click {
            pos,
            face,
            cursor,
            inside: false,
            yaw: 0.0,
            pitch: 0.0,
            sneaking: false,
            random: 0,
        }
    }

    /// The properties of `state` that `props` names, checked one by one.
    fn check(state: u16, block: &str, props: &[(&str, &str)]) {
        assert_eq!(block_name(state), Some(block));
        for (key, value) in props {
            assert_eq!(property(state, key), Some(*value), "{block} {key}");
        }
    }

    const TOP: Click = Click {
        pos: [0, 0, 0],
        face: Direction::Up,
        cursor: [0.5, 1.0, 0.5],
        inside: false,
        yaw: 0.0,
        pitch: 0.0,
        sneaking: false,
        random: 0,
    };

    #[test]
    fn a_door_gets_its_upper_half() {
        let world = Grid::floor();
        let door = place(&world, "oak_door", TOP).unwrap();
        assert_eq!(door.pos, [0, 1, 0]);
        check(
            door.state,
            "oak_door",
            &[("half", "lower"), ("facing", "south"), ("open", "false")],
        );
        let (above, upper) = door.other.unwrap();
        assert_eq!(above, [0, 2, 0]);
        assert_eq!(upper, set(door.state, "half", "upper"));
        // No room above.
        let low = Grid::floor().with([0, 2, 0], state("stone"));
        assert_eq!(place(&low, "oak_door", TOP), None);
    }

    #[test]
    fn a_door_hinge_follows_the_click_and_the_neighbours() {
        // Looking south, east is on the left.
        let at = |x: f32| Click {
            cursor: [x, 1.0, 0.5],
            ..TOP
        };
        let hinge = |world: &Grid, x| {
            let door = place(world, "oak_door", at(x)).unwrap();
            property(door.state, "hinge").unwrap().to_owned()
        };
        let world = Grid::floor();
        assert_ne!(hinge(&world, 0.2), hinge(&world, 0.8));
        // The second door of a pair takes the other hinge wherever it is clicked.
        let first = place(&world, "oak_door", at(0.8)).unwrap();
        let first_hinge = property(first.state, "hinge").unwrap().to_owned();
        let side = if first_hinge == "left" { 1 } else { -1 };
        let mut pair = Grid::floor().with([side, 1, 0], first.state);
        pair = pair.with([side, 2, 0], first.other.unwrap().1);
        assert_ne!(hinge(&pair, 0.2), first_hinge);
        assert_ne!(hinge(&pair, 0.8), first_hinge);
    }

    #[test]
    fn a_bed_gets_its_head_in_front() {
        let bed = place(&Grid::floor(), "red_bed", TOP).unwrap();
        check(
            bed.state,
            "red_bed",
            &[("part", "foot"), ("facing", "south")],
        );
        let (head, state_) = bed.other.unwrap();
        assert_eq!(head, [0, 1, 1]);
        check(state_, "red_bed", &[("part", "head"), ("facing", "south")]);
        let blocked = Grid::floor().with([0, 1, 1], state("stone"));
        assert_eq!(place(&blocked, "red_bed", TOP), None);
    }

    #[test]
    fn a_tall_plant_needs_soil_and_gets_its_upper_half() {
        assert_eq!(place(&Grid::floor(), "sunflower", TOP), None);
        let flower = place(&Grid::floor_of("grass_block"), "sunflower", TOP).unwrap();
        check(flower.state, "sunflower", &[("half", "lower")]);
        check(flower.other.unwrap().1, "sunflower", &[("half", "upper")]);
    }

    #[test]
    fn slabs_join_into_a_double_one() {
        let bottom = place(&Grid::floor(), "oak_slab", TOP).unwrap();
        check(bottom.state, "oak_slab", &[("type", "bottom")]);
        let world = Grid::floor().with([0, 1, 0], bottom.state);
        let mut on_top = click([0, 1, 0], Direction::Up);
        on_top.cursor[1] = 0.5;
        let double = place(&world, "oak_slab", on_top).unwrap();
        assert_eq!(double.pos, [0, 1, 0]);
        check(double.state, "oak_slab", &[("type", "double")]);
        // Another kind of slab goes above it.
        assert_eq!(place(&world, "stone_slab", on_top).unwrap().pos, [0, 2, 0]);
    }

    #[test]
    fn the_clicked_face_and_height_turn_logs_stairs_and_trapdoors() {
        let world = Grid::floor().with([0, 1, 0], state("stone"));
        for (face, axis) in [
            (Direction::Up, "y"),
            (Direction::East, "x"),
            (Direction::South, "z"),
        ] {
            let log = place(&world, "oak_log", click([0, 1, 0], face)).unwrap();
            check(log.state, "oak_log", &[("axis", axis)]);
        }
        let mut side = click([0, 1, 0], Direction::North);
        for (height, half) in [(0.2, "bottom"), (0.8, "top")] {
            side.cursor[1] = height;
            let stairs = place(&world, "oak_stairs", side).unwrap();
            check(
                stairs.state,
                "oak_stairs",
                &[
                    ("half", half),
                    ("facing", "south"),
                    ("waterlogged", "false"),
                ],
            );
            let trapdoor = place(&world, "oak_trapdoor", side).unwrap();
            check(
                trapdoor.state,
                "oak_trapdoor",
                &[("half", half), ("facing", "north")],
            );
        }
    }

    #[test]
    fn a_block_placed_in_water_is_waterlogged() {
        let world = Grid::floor().with([0, 1, 0], state("water"));
        let stairs = place(&world, "oak_stairs", TOP).unwrap();
        check(stairs.state, "oak_stairs", &[("waterlogged", "true")]);
    }

    #[test]
    fn gates_follow_the_look_and_repeaters_turn_against_it() {
        let world = Grid::floor();
        let gate = place(&world, "oak_fence_gate", TOP).unwrap();
        check(gate.state, "oak_fence_gate", &[("facing", "south")]);
        let repeater = place(&world, "repeater", TOP).unwrap();
        check(repeater.state, "repeater", &[("facing", "north")]);
    }

    #[test]
    fn a_torch_on_a_wall_and_a_button_take_the_face() {
        let world = Grid::floor().with([0, 1, 0], state("stone"));
        let east = click([0, 1, 0], Direction::East);
        let torch = place(&world, "soul_torch", east).unwrap();
        assert_eq!(torch.pos, [1, 1, 0]);
        // Looking south, the wall to the west is the only one.
        check(torch.state, "soul_wall_torch", &[("facing", "east")]);
        let button = place(&world, "stone_button", east).unwrap();
        check(
            button.state,
            "stone_button",
            &[("face", "wall"), ("facing", "east")],
        );
        let standing = place(&world, "soul_torch", TOP);
        assert!(standing.is_none_or(|torch| block_name(torch.state) == Some("soul_torch")));
    }

    #[test]
    fn a_wall_hanging_sign_straight_ahead_turns_like_vanilla() {
        // Looking north along the axis: `Mth.sin` of half a turn is not quite zero, and its
        // sign picks the side.
        let world = Grid::floor()
            .with([1, 1, 0], state("stone"))
            .with([-1, 1, 0], state("stone"))
            .with([0, 1, -1], state("stone"));
        let mut face = click([0, 1, -1], Direction::South);
        face.yaw = 180.0;
        face.pitch = 10.0;
        let sign = place(&world, "oak_hanging_sign", face).unwrap();
        check(sign.state, "oak_wall_hanging_sign", &[("facing", "west")]);
    }

    #[test]
    fn seeds_need_farmland_and_become_their_crop() {
        assert_eq!(block_of("minecraft:wheat_seeds"), Some("wheat"));
        assert_eq!(block_of("minecraft:wheat"), None);
        assert_eq!(block_of("minecraft:diamond"), None);
        assert_eq!(place(&Grid::floor(), "wheat", TOP), None);
        let farm = Grid::floor_of("farmland");
        let crop = place(&farm, "wheat", TOP).unwrap();
        check(crop.state, "wheat", &[("age", "0")]);
        assert!(has_light(crop.state, Some(8), state("farmland")));
        assert!(!has_light(crop.state, Some(7), state("farmland")));
    }

    #[test]
    fn candles_and_snow_pile_up() {
        let mut world = Grid::floor();
        for candles in ["1", "2", "3", "4"] {
            let mut at = TOP;
            if candles != "1" {
                at.pos = [0, 1, 0];
            }
            let candle = place(&world, "candle", at).unwrap();
            assert_eq!(candle.pos, [0, 1, 0]);
            check(candle.state, "candle", &[("candles", candles)]);
            world = world.with([0, 1, 0], candle.state);
        }
        let snow = Grid::floor().with([0, 1, 0], state("snow"));
        let more = place(&snow, "snow", click([0, 1, 0], Direction::Up)).unwrap();
        assert_eq!(more.pos, [0, 1, 0]);
        check(more.state, "snow", &[("layers", "2")]);
    }
}
