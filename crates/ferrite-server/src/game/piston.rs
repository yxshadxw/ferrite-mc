//! Piston movement planning.

use ferrite_data::{block_props, blocks, piston_props};
use ferrite_math::{AABB, Direction, Vec3};
use ferrite_nbt::{Compound, Tag};
use ferrite_world::BlockEntity;

/// Paper `unsupported-settings.allow-headless-pistons`, set once at startup. While false (the
/// default) removing a piston head also removes the extended base it belonged to, so no headless
/// piston is left standing; true keeps the base, which is what Paper's "allow" does.
pub static ALLOW_HEADLESS_PISTONS: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub fn allow_headless_pistons() -> bool {
    ALLOW_HEADLESS_PISTONS.load(std::sync::atomic::Ordering::Relaxed)
}

fn direction_of(props: &[(&str, &str)]) -> Option<Direction> {
    let facing = props.iter().find(|(key, _)| *key == "facing")?.1;
    Direction::ALL
        .into_iter()
        .find(|direction| facing_name(*direction) == facing)
}

/// The extended piston base a removed head leaves behind, if any (vanilla
/// `PistonHeadBlock` removes the base it was attached to). `old` is the state that stood at
/// `head_pos`, `new` the state that replaced it.
pub fn orphaned_base(
    block: impl Fn([i32; 3]) -> Option<u16>,
    head_pos: [i32; 3],
    old: u16,
    new: u16,
) -> Option<[i32; 3]> {
    let (old_name, old_props) = blocks::state(old)?;
    if old_name.strip_prefix("minecraft:").unwrap_or(old_name) != "piston_head" {
        return None;
    }
    let facing = direction_of(old_props)?;
    if let Some((new_name, new_props)) = blocks::state(new)
        && new_name.strip_prefix("minecraft:").unwrap_or(new_name) == "piston_head"
        && direction_of(new_props) == Some(facing)
    {
        return None;
    }
    let base = offset(head_pos, facing.opposite());
    let (name, props) = blocks::state(block(base)?)?;
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    (matches!(name, "piston" | "sticky_piston")
        && props.contains(&("extended", "true"))
        && direction_of(props) == Some(facing))
    .then_some(base)
}

/// Applies [`orphaned_base`] to a chunk source: clears the base (no drop, like vanilla's
/// `removeBlock`) unless headless pistons are allowed. Returns the cleared position.
pub fn remove_orphaned_base(
    source: &super::anvil::AnvilChunkSource,
    head_pos: [i32; 3],
    old: u16,
    new: u16,
    allow_headless: bool,
) -> Option<[i32; 3]> {
    if allow_headless {
        return None;
    }
    let read = |pos: [i32; 3]| {
        source
            .block(pos[0], pos[1], pos[2])
            .and_then(|state| u16::try_from(state).ok())
    };
    let base = orphaned_base(read, head_pos, old, new)?;
    let base_state = read(base)?;
    source
        .compare_set_block(base[0], base[1], base[2], Some(u32::from(base_state)), 0)
        .ok()?;
    Some(base)
}

/// Read-only view of blocks owned by the current region. None means unavailable.
pub trait PistonWorld {
    fn block(&self, pos: [i32; 3]) -> Option<u16>;
    fn has_block_entity(&self, pos: [i32; 3]) -> bool;
}

impl<H: std::hash::BuildHasher> PistonWorld for super::fluid::RegionFluidWorld<'_, H> {
    fn block(&self, pos: [i32; 3]) -> Option<u16> {
        super::redstone::RedstoneWorld::block(self, pos)
    }
    fn has_block_entity(&self, pos: [i32; 3]) -> bool {
        self.source.block_entity(pos[0], pos[1], pos[2]).is_some()
    }
}

/// A complete plan; no world mutation has happened when resolution returns.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub to_move: Vec<[i32; 3]>,
    pub to_destroy: Vec<[i32; 3]>,
}

fn offset([x, y, z]: [i32; 3], direction: Direction) -> [i32; 3] {
    let (dx, dy, dz) = direction.step();
    [x + dx, y + dy, z + dz]
}

fn facing_name(facing: Direction) -> &'static str {
    match facing {
        Direction::Down => "down",
        Direction::Up => "up",
        Direction::North => "north",
        Direction::South => "south",
        Direction::West => "west",
        Direction::East => "east",
    }
}

fn facing_id(facing: Direction) -> i8 {
    match facing {
        Direction::Down => 0,
        Direction::Up => 1,
        Direction::North => 2,
        Direction::South => 3,
        Direction::West => 4,
        Direction::East => 5,
    }
}

/// The block state a moving block entity is attached to (`MovingPistonBlock`).
pub fn moving_state(facing: Direction, sticky: bool) -> Option<u16> {
    blocks::state_id(
        "moving_piston",
        &[
            ("facing", facing_name(facing)),
            ("type", if sticky { "sticky" } else { "normal" }),
        ],
    )
}

/// Vanilla's `BlockState.CODEC` representation used by `PistonMovingBlockEntity.blockState`.
/// A default state is the block name; a state with property changes uses `id`/`properties`.
pub fn block_state_tag(state: u16) -> Option<Tag> {
    let (name, properties) = blocks::state(state)?;
    if blocks::default_state(name) == Some(state) {
        return Some(Tag::String(name.into()));
    }
    let mut tag = Compound::new();
    tag.insert("id".into(), Tag::String(name.into()));
    let mut values = Compound::new();
    for &(key, value) in properties {
        values.insert(key.into(), Tag::String(value.into()));
    }
    tag.insert("properties".into(), Tag::Compound(values));
    Some(Tag::Compound(tag))
}

/// The custom data of a `PistonMovingBlockEntity`, as sent by
/// `ClientboundBlockEntityDataPacket` for `minecraft:piston`.
pub fn moving_entity_nbt(
    moved_state: u16,
    facing: Direction,
    extending: bool,
    progress: f32,
    source_piston: bool,
) -> Option<Compound> {
    let mut data = Compound::new();
    data.insert("blockState".into(), block_state_tag(moved_state)?);
    data.insert("facing".into(), Tag::Byte(facing_id(facing)));
    data.insert("progress".into(), Tag::Float(progress.clamp(0.0, 1.0)));
    data.insert("extending".into(), Tag::Byte(i8::from(extending)));
    data.insert("source".into(), Tag::Byte(i8::from(source_piston)));
    Some(data)
}

pub(super) fn within_border(border: &super::world_border::WorldBorderState, pos: [i32; 3]) -> bool {
    border.contains(f64::from(pos[0]), f64::from(pos[2]))
}

/// Whether a block position lies inside the dimension's build height `[min_y, min_y + height)`.
pub(super) fn within_height(dimension: super::Dimension, pos: [i32; 3]) -> bool {
    pos[1] >= dimension.min_y() && pos[1] < dimension.min_y() + dimension.height()
}

/// Check direct and quasi-connected power using the redstone engine's directional signal.
pub fn powered(
    pos: [i32; 3],
    facing: Direction,
    mut signal: impl FnMut([i32; 3], Direction) -> bool,
) -> bool {
    Direction::ALL
        .into_iter()
        .any(|side| side != facing && signal(pos, side))
        || Direction::ALL
            .into_iter()
            .any(|side| side != Direction::Down && signal(offset(pos, Direction::Up), side))
}

#[derive(PartialEq, Eq)]
enum Reaction {
    Air,
    Move,
    Block,
    Destroy,
    PushOnly,
}

fn reaction(world: &impl PistonWorld, pos: [i32; 3], state: u16) -> Reaction {
    let Some((name, props)) = blocks::state(state) else {
        return Reaction::Block;
    };
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    let physical = block_props::get(state);
    if physical.is_air {
        return Reaction::Air;
    }
    let piston = piston_props::get(state);
    if physical.hardness < 0.0 {
        return Reaction::Block;
    }
    if matches!(name, "piston" | "sticky_piston") {
        return if props.iter().any(|&(k, v)| k == "extended" && v == "true") {
            Reaction::Block
        } else {
            Reaction::Move
        };
    }
    match piston.reaction {
        // Skulls, shulker boxes and pots break; what else keeps data stays where it is.
        piston_props::PushReaction::PushPull | piston_props::PushReaction::IgnoreEntity
            if piston.has_block_entity || world.has_block_entity(pos) =>
        {
            Reaction::Block
        }
        piston_props::PushReaction::PushPull | piston_props::PushReaction::IgnoreEntity => {
            Reaction::Move
        }
        piston_props::PushReaction::PushOnly => Reaction::PushOnly,
        piston_props::PushReaction::Destroy => Reaction::Destroy,
        piston_props::PushReaction::Immovable => Reaction::Block,
    }
}

/// The sticky material of a block (`SlimeBlock`/`HoneyBlock`).
fn sticky_kind(state: u16) -> Option<&'static str> {
    let (name, _) = blocks::state(state)?;
    match name.strip_prefix("minecraft:").unwrap_or(name) {
        "slime_block" => Some("slime"),
        "honey_block" => Some("honey"),
        _ => None,
    }
}

fn is_sticky(state: u16) -> bool {
    sticky_kind(state).is_some()
}

/// `PistonStructureResolver.canStickToEachOther`: slime and honey never stick to each other,
/// and a pair sticks when at least one side is sticky.
fn can_stick(first: u16, second: u16) -> bool {
    match (sticky_kind(first), sticky_kind(second)) {
        (Some("slime"), Some("honey")) | (Some("honey"), Some("slime")) => false,
        _ => is_sticky(first) || is_sticky(second),
    }
}

fn displaced([x, y, z]: [i32; 3], direction: Direction, distance: i32) -> [i32; 3] {
    let (dx, dy, dz) = direction.step();
    [x + dx * distance, y + dy * distance, z + dz * distance]
}

fn head_state(facing: Direction, sticky: bool) -> Option<u16> {
    head_of(facing, sticky, false)
}

fn head_of(facing: Direction, sticky: bool, short: bool) -> Option<u16> {
    blocks::state_id(
        "piston_head",
        &[
            ("facing", facing_name(facing)),
            ("type", if sticky { "sticky" } else { "normal" }),
            ("short", if short { "true" } else { "false" }),
        ],
    )
}

/// Resolve an extension or a sticky retraction without mutating the world.
///
/// This follows `PistonStructureResolver`: a sticky block pulls the contiguous line behind it,
/// branches only to its perpendicular sides, and a `PUSH` block is only pushable along the
/// piston's facing. The head cell reads as air during retraction because vanilla removes the
/// head before it builds the pull plan.
pub fn resolve(
    world: &impl PistonWorld,
    base: [i32; 3],
    facing: Direction,
    extending: bool,
) -> Option<Plan> {
    let mut resolver = Resolver {
        world,
        base,
        extending,
        piston_facing: facing,
        push_direction: if extending { facing } else { facing.opposite() },
        head_cell: offset(base, facing),
        air: blocks::default_state("air")?,
        plan: Plan::default(),
    };
    resolver.run().then_some(resolver.plan)
}

struct Resolver<'a, W: PistonWorld> {
    world: &'a W,
    base: [i32; 3],
    extending: bool,
    piston_facing: Direction,
    push_direction: Direction,
    head_cell: [i32; 3],
    air: u16,
    plan: Plan,
}

impl<W: PistonWorld> Resolver<'_, W> {
    fn run(&mut self) -> bool {
        let start = if self.extending {
            offset(self.base, self.piston_facing)
        } else {
            offset(self.head_cell, self.piston_facing)
        };
        let Some(state) = self.block(start) else {
            return false;
        };
        if !self.pushable(start, state, false, self.piston_facing) {
            if self.extending && reaction(self.world, start, state) == Reaction::Destroy {
                self.plan.to_destroy.push(start);
                return true;
            }
            return false;
        }
        if !self.add_block_line(start, self.push_direction) {
            return false;
        }
        let mut index = 0;
        while index < self.plan.to_move.len() {
            let pos = self.plan.to_move[index];
            let Some(state) = self.block(pos) else {
                return false;
            };
            if is_sticky(state) && !self.add_branching_blocks(pos) {
                return false;
            }
            index += 1;
        }
        true
    }

    /// Region-owned state, with the retracting head cell already treated as removed.
    fn block(&self, pos: [i32; 3]) -> Option<u16> {
        if !self.extending && pos == self.head_cell {
            return Some(self.air);
        }
        self.world.block(pos)
    }

    fn pushable(
        &self,
        pos: [i32; 3],
        state: u16,
        allow_destroy: bool,
        connection_direction: Direction,
    ) -> bool {
        match reaction(self.world, pos, state) {
            Reaction::Air | Reaction::Move => true,
            Reaction::PushOnly => self.push_direction == connection_direction,
            Reaction::Destroy => allow_destroy,
            Reaction::Block => false,
        }
    }

    /// One push line, including the contiguous sticky blocks behind its first block.
    fn add_block_line(&mut self, start: [i32; 3], connection: Direction) -> bool {
        let Some(state) = self.block(start) else {
            return false;
        };
        if reaction(self.world, start, state) == Reaction::Air {
            return true;
        }
        if !self.pushable(start, state, false, connection)
            || start == self.base
            || self.plan.to_move.contains(&start)
        {
            return true;
        }

        let mut line_added = 1usize;
        if line_added + self.plan.to_move.len() > 12 {
            return false;
        }

        let mut next_state = state;
        while is_sticky(next_state) {
            let pos = displaced(start, self.push_direction.opposite(), line_added as i32);
            let previous = next_state;
            let Some(state) = self.block(pos) else {
                return false;
            };
            next_state = state;
            if reaction(self.world, pos, state) == Reaction::Air
                || !can_stick(previous, state)
                || !self.pushable(pos, state, false, self.push_direction.opposite())
                || pos == self.base
            {
                break;
            }
            line_added += 1;
            if line_added + self.plan.to_move.len() > 12 {
                return false;
            }
        }

        for offset in (0..line_added).rev() {
            self.plan.to_move.push(displaced(
                start,
                self.push_direction.opposite(),
                offset as i32,
            ));
        }

        let mut distance = 1;
        loop {
            let pos = displaced(start, self.push_direction, distance);
            if let Some(collision) = self.plan.to_move.iter().position(|queued| *queued == pos) {
                self.reorder_list_at_collision(line_added, collision);
                let end = collision + line_added;
                for index in 0..=end {
                    let branch = self.plan.to_move[index];
                    let Some(state) = self.block(branch) else {
                        return false;
                    };
                    if is_sticky(state) && !self.add_branching_blocks(branch) {
                        return false;
                    }
                }
                return true;
            }
            let Some(state) = self.block(pos) else {
                return false;
            };
            if reaction(self.world, pos, state) == Reaction::Air {
                return true;
            }
            if !self.pushable(pos, state, true, self.push_direction) || pos == self.base {
                return false;
            }
            if reaction(self.world, pos, state) == Reaction::Destroy {
                if !self.plan.to_destroy.contains(&pos) {
                    self.plan.to_destroy.push(pos);
                }
                return true;
            }
            if self.plan.to_move.len() >= 12 {
                return false;
            }
            self.plan.to_move.push(pos);
            line_added += 1;
            distance += 1;
        }
    }

    /// Sticky blocks branch only to their perpendicular sides; the line along the push axis is
    /// already handled by [`Self::add_block_line`].
    fn add_branching_blocks(&mut self, from: [i32; 3]) -> bool {
        let Some(from_state) = self.block(from) else {
            return false;
        };
        for direction in Direction::ALL {
            if direction == self.push_direction || direction == self.push_direction.opposite() {
                continue;
            }
            let neighbour = offset(from, direction);
            let Some(state) = self.block(neighbour) else {
                return false;
            };
            if can_stick(state, from_state) && !self.add_block_line(neighbour, direction) {
                return false;
            }
        }
        true
    }

    /// `PistonStructureResolver.reorderListAtCollision`: keep the newly discovered line in front
    /// of the line it ran into so the later blocks move first.
    fn reorder_list_at_collision(&mut self, line_added: usize, collision: usize) {
        let last_line_start = self.plan.to_move.len() - line_added;
        let mut reordered = Vec::with_capacity(self.plan.to_move.len());
        reordered.extend_from_slice(&self.plan.to_move[..collision]);
        reordered.extend_from_slice(&self.plan.to_move[last_line_start..]);
        reordered.extend_from_slice(&self.plan.to_move[collision..last_line_start]);
        self.plan.to_move = reordered;
    }
}

/// One block on its way with a piston: vanilla's `PistonMovingBlockEntity`. The cell it goes to
/// holds a `moving_piston` block meanwhile, so nothing is powered, seen or stood on there but
/// what the block itself lends.
#[derive(Debug, Clone, PartialEq)]
pub struct MovingBlock {
    pub pos: [i32; 3],
    /// What is put down at the end.
    pub state: u16,
    /// Where the piston looks.
    pub facing: Direction,
    pub extending: bool,
    /// The piston's own part: the head going out, or the base while the head comes back.
    pub source: bool,
    pub progress: f32,
    /// `progress` before the last tick.
    pub before: f32,
}

impl MovingBlock {
    pub fn new(
        pos: [i32; 3],
        state: u16,
        facing: Direction,
        extending: bool,
        source: bool,
    ) -> Self {
        Self {
            pos,
            state,
            facing,
            extending,
            source,
            progress: 0.0,
            before: 0.0,
        }
    }

    /// Where the block goes.
    pub fn direction(&self) -> Direction {
        if self.extending {
            self.facing
        } else {
            self.facing.opposite()
        }
    }

    fn is_base(&self) -> bool {
        matches!(short_name(self.state), "piston" | "sticky_piston")
    }

    /// The `moving_piston` block in the cell.
    pub fn block(&self) -> Option<u16> {
        let sticky = match short_name(self.state) {
            "sticky_piston" => self.source,
            "piston_head" => blocks::state(self.state)?.1.contains(&("type", "sticky")),
            _ => false,
        };
        moving_state(self.facing, sticky)
    }

    pub fn entity(&self) -> Option<BlockEntity> {
        Some(BlockEntity {
            type_id: u32::try_from(ferrite_data::registries::id(
                "minecraft:block_entity_type",
                "minecraft:piston",
            )?)
            .ok()?,
            data: moving_entity_nbt(
                self.state,
                self.facing,
                self.extending,
                // The official server saves and sends the progress before the last tick.
                self.before,
                self.source,
            )?,
        })
    }

    pub fn of_entity(pos: [i32; 3], entity: &BlockEntity) -> Option<Self> {
        static KIND: std::sync::LazyLock<Option<u32>> = std::sync::LazyLock::new(|| {
            let id =
                ferrite_data::registries::id("minecraft:block_entity_type", "minecraft:piston");
            id.and_then(|id| u32::try_from(id).ok())
        });
        if Some(entity.type_id) != *KIND {
            return None;
        }
        let byte = |key: &str| match entity.data.get(key) {
            Some(Tag::Byte(value)) => *value,
            _ => 0,
        };
        let progress = match entity.data.get("progress") {
            Some(Tag::Float(progress)) => *progress,
            _ => 0.0,
        };
        Some(Self {
            pos,
            state: (entity.data.get("blockState"))
                .and_then(block_state_of)
                .unwrap_or(0),
            facing: (Direction::ALL.into_iter())
                .find(|&facing| facing_id(facing) == byte("facing"))
                .unwrap_or(Direction::Down),
            extending: byte("extending") != 0,
            source: byte("source") != 0,
            progress,
            before: progress,
        })
    }

    /// `getExtendedProgress`, along the piston's facing.
    fn offset(&self) -> Vec3 {
        let along = if self.extending {
            self.progress - 1.0
        } else {
            1.0 - self.progress
        };
        let (dx, dy, dz) = self.facing.step();
        let along = f64::from(along);
        let [x, y, z] = self.pos.map(f64::from);
        Vec3::new(
            x + f64::from(dx) * along,
            y + f64::from(dy) * along,
            z + f64::from(dz) * along,
        )
    }

    /// The block whose shape pushes entities (`getCollisionRelatedBlockState`), and its boxes
    /// where the block is now.
    fn pushing(&self) -> Vec<AABB> {
        let state = if !self.extending && self.source && self.is_base() {
            let sticky = short_name(self.state) == "sticky_piston";
            head_of(self.facing, sticky, self.progress > 0.25).unwrap_or(self.state)
        } else {
            self.state
        };
        boxes(state, self.offset()).collect()
    }

    /// What an entity bumps into (`getCollisionShape`); `pushed` is the way a piston is moving
    /// the entity right now, and what goes that way does not stop it.
    pub fn collision(&self, pushed: Option<Direction>, out: &mut Vec<AABB>) {
        let sticky = short_name(self.state) == "sticky_piston";
        if !self.extending && self.source && self.is_base() {
            let base = blocks::state_id(
                if sticky { "sticky_piston" } else { "piston" },
                &[("facing", facing_name(self.facing)), ("extended", "true")],
            );
            let [x, y, z] = self.pos.map(f64::from);
            out.extend(
                base.into_iter()
                    .flat_map(|base| boxes(base, Vec3::new(x, y, z))),
            );
        }
        if self.progress < 1.0 && pushed == Some(self.direction()) {
            return;
        }
        let state = if self.source {
            let short = self.extending != (1.0 - self.progress < 0.25);
            head_of(self.facing, false, short).unwrap_or(self.state)
        } else {
            self.state
        };
        out.extend(boxes(state, self.offset()));
    }

    /// How far this block, going on to `progress`, pushes an entity (`moveCollidedEntities`).
    pub fn push(&self, progress: f32, bounds: AABB) -> Option<f64> {
        let step = f64::from(progress - self.progress);
        let direction = self.direction();
        let mut most = 0.0_f64;
        for part in self.pushing() {
            let swept = swept(part, direction, step);
            if swept.intersects(bounds) {
                most = most.max(overlap(swept, direction, bounds));
                if most >= step {
                    break;
                }
            }
        }
        (most > 0.0).then(|| most.min(step) + 0.01)
    }

    /// The area an entity has to touch to be pushed at all.
    pub fn reach(&self, progress: f32) -> Option<AABB> {
        let whole = self.pushing().into_iter().reduce(join)?;
        let step = f64::from(progress - self.progress);
        Some(join(swept(whole, self.direction(), step), whole))
    }

    /// `fixEntityWithinPistonBase`: how far an entity is pushed out of the base a head comes
    /// back to.
    pub fn out_of_base(&self, progress: f32, bounds: AABB) -> Option<f64> {
        if self.extending || !self.source {
            return None;
        }
        let [x, y, z] = self.pos.map(f64::from);
        let base = AABB::new(x, y, z, x + 1.0, y + 1.0, z + 1.0);
        if !base.intersects(bounds) {
            return None;
        }
        let out = self.direction().opposite();
        let inside = AABB::new(
            bounds.min.x.max(base.min.x),
            bounds.min.y.max(base.min.y),
            bounds.min.z.max(base.min.z),
            bounds.max.x.min(base.max.x),
            bounds.max.y.min(base.max.y),
            bounds.max.z.min(base.max.z),
        );
        let whole = overlap(base, out, bounds) + 0.01;
        let part = overlap(base, out, inside) + 0.01;
        ((whole - part).abs() < 0.01).then(|| whole.min(f64::from(progress - self.progress)) + 0.01)
    }

    /// `SlimeBlock` on the move throws what it touches: the speed along its way is this.
    pub fn throws(&self) -> bool {
        short_name(self.state) == "slime_block"
    }

    /// The area on top of moving honey, whose top carries what stands on it sideways.
    pub fn carries(&self) -> Option<AABB> {
        let (_, dy, _) = self.facing.step();
        if short_name(self.state) != "honey_block" || dy != 0 {
            return None;
        }
        let top = (block_props::collision_shape(self.state).iter())
            .map(|b| b[4])
            .reduce(f64::max)?;
        Some(AABB::new(0.0, top, 0.0, 1.0, 1.500_001_000_000_000_1, 1.0).move_by(self.offset()))
    }
}

fn short_name(state: u16) -> &'static str {
    blocks::state(state).map_or("", |(name, _)| {
        name.strip_prefix("minecraft:").unwrap_or(name)
    })
}

/// The state a [`block_state_tag`] names.
fn block_state_of(tag: &Tag) -> Option<u16> {
    let tag = match tag {
        Tag::String(name) => return blocks::default_state(name),
        Tag::Compound(tag) => tag,
        _ => return None,
    };
    let text = |tag: Option<&Tag>| match tag {
        Some(Tag::String(text)) => Some(text.to_string()),
        _ => None,
    };
    let name = text(tag.get("id").or_else(|| tag.get("Name")))?;
    let properties = match tag.get("properties").or_else(|| tag.get("Properties")) {
        Some(Tag::Compound(properties)) => (properties.iter())
            .filter_map(|(key, value)| Some((key.to_string(), text(Some(value))?)))
            .collect(),
        _ => Vec::new(),
    };
    let properties: Vec<(&str, &str)> = (properties.iter())
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    blocks::state_id(&name, &properties)
}

fn boxes(state: u16, at: Vec3) -> impl Iterator<Item = AABB> {
    (block_props::collision_shape(state).iter())
        .map(move |b| AABB::new(b[0], b[1], b[2], b[3], b[4], b[5]).move_by(at))
}

fn join(a: AABB, b: AABB) -> AABB {
    AABB::new(
        a.min.x.min(b.min.x),
        a.min.y.min(b.min.y),
        a.min.z.min(b.min.z),
        a.max.x.max(b.max.x),
        a.max.y.max(b.max.y),
        a.max.z.max(b.max.z),
    )
}

/// `PistonMath.getMovementArea`: what the front of a box passes over in one step.
fn swept(area: AABB, direction: Direction, step: f64) -> AABB {
    let (mut min, mut max) = (area.min, area.max);
    match direction {
        Direction::West => (min.x, max.x) = (area.min.x - step, area.min.x),
        Direction::East => (min.x, max.x) = (area.max.x, area.max.x + step),
        Direction::Down => (min.y, max.y) = (area.min.y - step, area.min.y),
        Direction::Up => (min.y, max.y) = (area.max.y, area.max.y + step),
        Direction::North => (min.z, max.z) = (area.min.z - step, area.min.z),
        Direction::South => (min.z, max.z) = (area.max.z, area.max.z + step),
    }
    AABB::new(min.x, min.y, min.z, max.x, max.y, max.z)
}

/// How deep `bounds` is in front of the far side of `area` (`getMovement`).
fn overlap(area: AABB, direction: Direction, bounds: AABB) -> f64 {
    match direction {
        Direction::West => bounds.max.x - area.min.x,
        Direction::East => area.max.x - bounds.min.x,
        Direction::Down => bounds.max.y - area.min.y,
        Direction::Up => area.max.y - bounds.min.y,
        Direction::North => bounds.max.z - area.min.z,
        Direction::South => area.max.z - bounds.min.z,
    }
}

/// The blocks pistons are moving, in the order their block entities tick.
#[derive(Debug, Default)]
pub struct Moving {
    blocks: Vec<MovingBlock>,
}

impl Moving {
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// Adds a block; the cell holds no other.
    pub fn start(&mut self, block: MovingBlock) {
        self.blocks.retain(|old| old.pos != block.pos);
        self.blocks.push(block);
    }

    pub fn at(&self, pos: [i32; 3]) -> Option<&MovingBlock> {
        self.blocks.iter().find(|block| block.pos == pos)
    }

    pub fn at_mut(&mut self, pos: [i32; 3]) -> Option<&mut MovingBlock> {
        self.blocks.iter_mut().find(|block| block.pos == pos)
    }

    pub fn take(&mut self, pos: [i32; 3]) -> Option<MovingBlock> {
        let index = self.blocks.iter().position(|block| block.pos == pos)?;
        Some(self.blocks.remove(index))
    }

    pub fn positions(&self) -> Vec<[i32; 3]> {
        self.blocks.iter().map(|block| block.pos).collect()
    }

    pub fn merge(&mut self, other: Self) {
        for block in other.blocks {
            self.start(block);
        }
    }

    /// Takes out the blocks of the cells that go to another region.
    pub fn split(&mut self, goes: impl Fn([i32; 3]) -> bool) -> Self {
        let (blocks, stay) = std::mem::take(&mut self.blocks)
            .into_iter()
            .partition(|block| goes(block.pos));
        self.blocks = stay;
        Self { blocks }
    }
}

/// A block event of a piston (`PistonBaseBlock.triggerEvent`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Event {
    pub pos: [i32; 3],
    pub kind: EventKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    Extend,
    Retract,
    /// The block in front is still on its way out: the head leaves it there.
    Drop,
}

/// What a piston changes when it starts to move.
#[derive(Debug, Default)]
pub struct Operation {
    /// Every changed cell, with the state before and after.
    pub edits: Vec<([i32; 3], u32, u32)>,
    /// Blocks that broke, whose drops are still to come.
    pub destroyed: Vec<([i32; 3], u16)>,
    pub moving: Vec<MovingBlock>,
    /// Cells whose neighbours are told, with what was there.
    pub told: Vec<([i32; 3], u16)>,
    /// Cells the clients are told about. They work the moving blocks out from the block event.
    pub shown: Vec<[i32; 3]>,
}

impl Operation {
    /// Everything but the piston itself: what a plugin is asked about.
    pub fn touched(&self, base: [i32; 3]) -> Vec<[i32; 3]> {
        let destroyed = self.destroyed.iter().map(|&(at, _)| at);
        (self.moving.iter())
            .filter(|block| !block.source)
            .map(|block| offset(block.pos, block.direction().opposite()))
            .chain(destroyed)
            .filter(|&at| at != base)
            .collect()
    }
}

/// `PistonBaseBlock.moveBlocks`: the lines of `plan` leave their cells.
fn carry(
    world: &impl PistonWorld,
    plan: &Plan,
    facing: Direction,
    extending: bool,
    desired: &mut std::collections::BTreeMap<[i32; 3], u16>,
    operation: &mut Operation,
) -> Option<()> {
    let air = blocks::default_state("air")?;
    let direction = if extending { facing } else { facing.opposite() };
    for &pos in plan.to_destroy.iter().rev() {
        let state = world.block(pos)?;
        operation.destroyed.push((pos, state));
        operation.told.push((pos, state));
        operation.shown.push(pos);
        desired.insert(pos, air);
    }
    for &pos in plan.to_move.iter().rev() {
        desired.insert(pos, air);
    }
    for &pos in plan.to_move.iter().rev() {
        let state = world.block(pos)?;
        let block = MovingBlock::new(offset(pos, direction), state, facing, extending, false);
        desired.insert(block.pos, block.block()?);
        operation.told.push((pos, state));
        operation.moving.push(block);
    }
    (operation.shown).extend((plan.to_move.iter()).filter(|pos| desired.get(*pos) == Some(&air)));
    Some(())
}

/// The piston at `base` with its facing, whether it is sticky and whether it is extended.
pub fn piston(state: u16) -> Option<(Direction, bool, bool)> {
    let sticky = match short_name(state) {
        "piston" => false,
        "sticky_piston" => true,
        _ => return None,
    };
    let (_, properties) = blocks::state(state)?;
    let extended = properties.contains(&("extended", "true"));
    Some((direction_of(properties)?, sticky, extended))
}

fn base_state(facing: Direction, sticky: bool, extended: bool) -> Option<u16> {
    blocks::state_id(
        if sticky { "sticky_piston" } else { "piston" },
        &[
            ("facing", facing_name(facing)),
            ("extended", if extended { "true" } else { "false" }),
        ],
    )
}

fn finished(
    world: &impl PistonWorld,
    desired: std::collections::BTreeMap<[i32; 3], u16>,
    mut operation: Operation,
) -> Option<Operation> {
    operation.edits = (desired.into_iter())
        .map(|(pos, next)| Some((pos, u32::from(world.block(pos)?), u32::from(next))))
        .collect::<Option<_>>()?;
    Some(operation)
}

/// A piston pushes its head out, or `None` when something is in the way.
pub fn extension(world: &impl PistonWorld, base: [i32; 3]) -> Option<Operation> {
    let before = world.block(base)?;
    let (facing, sticky, _) = piston(before)?;
    let plan = resolve(world, base, facing, true)?;
    let mut desired = std::collections::BTreeMap::new();
    let mut operation = Operation::default();
    carry(world, &plan, facing, true, &mut desired, &mut operation)?;
    let front = offset(base, facing);
    let head = MovingBlock::new(front, head_state(facing, sticky)?, facing, true, true);
    desired.insert(front, head.block()?);
    if !operation.destroyed.iter().any(|&(at, _)| at == front) {
        operation.shown.retain(|&at| at != front);
    }
    if !operation.told.iter().any(|&(at, _)| at == front) {
        operation.told.push((front, world.block(front)?));
    }
    operation.moving.push(head);
    desired.insert(base, base_state(facing, sticky, true)?);
    operation.told.push((base, before));
    operation.shown.push(base);
    finished(world, desired, operation)
}

/// A piston takes its head back. A sticky one that still finds its last block on the way
/// leaves it (`dropped`).
pub fn retraction(
    world: &impl PistonWorld,
    base: [i32; 3],
    kind: EventKind,
    dropped: bool,
) -> Option<Operation> {
    let before = world.block(base)?;
    let (facing, sticky, _) = piston(before)?;
    let air = blocks::default_state("air")?;
    let front = offset(base, facing);
    let mut desired = std::collections::BTreeMap::new();
    let mut operation = Operation::default();
    let body = MovingBlock::new(
        base,
        base_state(facing, sticky, false)?,
        facing,
        false,
        true,
    );
    desired.insert(base, body.block()?);
    operation.told.push((base, before));
    operation.moving.push(body);
    if sticky && dropped {
        return finished(world, desired, operation);
    }
    let pulled = offset(front, facing);
    let pulls = sticky
        && kind == EventKind::Retract
        && world
            .block(pulled)
            .is_some_and(|state| reaction(world, pulled, state) == Reaction::Move);
    if pulls {
        desired.insert(front, air);
        if let Some(plan) = resolve(world, base, facing, false) {
            carry(world, &plan, facing, false, &mut desired, &mut operation)?;
        }
    } else {
        desired.insert(front, air);
        operation.told.push((front, world.block(front)?));
        operation.shown.push(front);
    }
    finished(world, desired, operation)
}

#[cfg(test)]
mod tests {
    #[test]
    fn blocks_cannot_be_pushed_out_of_the_build_height() {
        use super::within_height;
        use crate::game::Dimension;
        let (min, top) = (
            Dimension::Overworld.min_y(),
            Dimension::Overworld.min_y() + Dimension::Overworld.height(),
        );
        assert!(within_height(Dimension::Overworld, [0, min, 0]));
        assert!(within_height(Dimension::Overworld, [0, top - 1, 0]));
        assert!(!within_height(Dimension::Overworld, [0, min - 1, 0]));
        assert!(!within_height(Dimension::Overworld, [0, top, 0]));
        assert!(
            !within_height(Dimension::End, [0, -1, 0]),
            "the end starts at 0"
        );
    }

    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct Grid(HashMap<[i32; 3], u16>);
    impl PistonWorld for Grid {
        fn block(&self, pos: [i32; 3]) -> Option<u16> {
            Some(*self.0.get(&pos).unwrap_or(&0))
        }
        fn has_block_entity(&self, _: [i32; 3]) -> bool {
            false
        }
    }
    /// Carries `operation` out up to the moment its blocks arrive.
    fn finish(grid: &mut Grid, operation: &Operation) {
        for &(pos, before, next) in &operation.edits {
            assert_eq!(grid.block(pos), u16::try_from(before).ok());
            grid.0.insert(pos, u16::try_from(next).unwrap());
        }
        for block in &operation.moving {
            assert_eq!(
                grid.block(block.pos),
                block.block(),
                "a moving_piston is there"
            );
            grid.0.insert(block.pos, block.state);
        }
    }
    fn retract(grid: &Grid, base: [i32; 3]) -> Option<Operation> {
        retraction(grid, base, EventKind::Retract, false)
    }
    fn state(name: &str) -> u16 {
        ferrite_data::blocks::default_state(name).unwrap()
    }

    #[test]
    fn twelve_blocks_move_but_thirteen_do_not() {
        let mut grid = Grid::default();
        for x in 1..=12 {
            grid.0.insert([x, 64, 0], state("stone"));
        }
        assert_eq!(
            resolve(&grid, [0, 64, 0], Direction::East, true)
                .unwrap()
                .to_move
                .len(),
            12
        );
        grid.0.insert([13, 64, 0], state("stone"));
        assert!(resolve(&grid, [0, 64, 0], Direction::East, true).is_none());
    }

    #[test]
    fn immovable_blocks_stop_and_breakable_blocks_are_destroyed() {
        let mut grid = Grid::default();
        grid.0.insert([1, 64, 0], state("obsidian"));
        assert!(resolve(&grid, [0, 64, 0], Direction::East, true).is_none());
        grid.0.insert([1, 64, 0], state("redstone_wire"));
        let plan = resolve(&grid, [0, 64, 0], Direction::East, true).unwrap();
        assert_eq!(plan.to_destroy, vec![[1, 64, 0]]);
    }

    #[test]
    fn state_metadata_prevents_moving_an_uninitialized_chest_and_pops_water() {
        let mut grid = Grid::default();
        grid.0.insert([1, 64, 0], state("chest"));
        assert!(resolve(&grid, [0, 64, 0], Direction::East, true).is_none());
        grid.0.insert([1, 64, 0], state("water"));
        assert_eq!(
            resolve(&grid, [0, 64, 0], Direction::East, true)
                .unwrap()
                .to_destroy,
            vec![[1, 64, 0]]
        );
    }

    #[test]
    fn an_unextended_piston_can_move_but_an_extended_one_cannot() {
        let mut grid = Grid::default();
        let target = [1, 64, 0];
        grid.0.insert(
            target,
            blocks::state_id("piston", &[("facing", "east"), ("extended", "false")]).unwrap(),
        );
        assert_eq!(
            resolve(&grid, [0, 64, 0], Direction::East, true)
                .unwrap()
                .to_move,
            vec![target]
        );
        grid.0.insert(
            target,
            blocks::state_id("piston", &[("facing", "east"), ("extended", "true")]).unwrap(),
        );
        assert!(resolve(&grid, [0, 64, 0], Direction::East, true).is_none());
    }

    #[test]
    fn slime_moves_a_side_block_but_not_honey() {
        let mut grid = Grid::default();
        grid.0.insert([1, 64, 0], state("slime_block"));
        grid.0.insert([1, 65, 0], state("stone"));
        grid.0.insert([1, 63, 0], state("honey_block"));
        let plan = resolve(&grid, [0, 64, 0], Direction::East, true).unwrap();
        assert!(plan.to_move.contains(&[1, 65, 0]));
        assert!(!plan.to_move.contains(&[1, 63, 0]));
    }

    #[test]
    fn slime_does_not_drag_glazed_terracotta_or_immovable_side_blocks() {
        let mut grid = Grid::default();
        grid.0.insert([1, 64, 0], state("slime_block"));
        grid.0.insert([1, 65, 0], state("white_glazed_terracotta"));
        grid.0.insert([1, 63, 0], state("obsidian"));
        let plan = resolve(&grid, [0, 64, 0], Direction::East, true).unwrap();
        assert_eq!(plan.to_move, vec![[1, 64, 0]]);
    }

    #[test]
    fn sticky_branches_share_the_twelve_block_limit() {
        let mut grid = Grid::default();
        grid.0.insert([1, 64, 0], state("slime_block"));
        for x in 2..=12 {
            grid.0.insert([x, 64, 0], state("stone"));
        }
        assert_eq!(
            resolve(&grid, [0, 64, 0], Direction::East, true)
                .unwrap()
                .to_move
                .len(),
            12
        );
        grid.0.insert([1, 65, 0], state("stone"));
        assert!(resolve(&grid, [0, 64, 0], Direction::East, true).is_none());
    }

    #[test]
    fn sticky_retraction_moves_the_block_into_the_head_cell() {
        let mut grid = Grid::default();
        grid.0.insert([1, 64, 0], state("piston_head"));
        grid.0.insert([2, 64, 0], state("stone"));
        let plan = resolve(&grid, [0, 64, 0], Direction::East, false).unwrap();
        assert_eq!(plan.to_move, vec![[2, 64, 0]]);
    }

    #[test]
    fn unloaded_destination_rejects_the_entire_plan() {
        struct Boundary;
        impl PistonWorld for Boundary {
            fn block(&self, pos: [i32; 3]) -> Option<u16> {
                match pos[0] {
                    1 => Some(state("stone")),
                    _ => None,
                }
            }
            fn has_block_entity(&self, _: [i32; 3]) -> bool {
                false
            }
        }
        assert!(resolve(&Boundary, [0, 64, 0], Direction::East, true).is_none());
    }

    #[tokio::test]
    async fn region_refuses_a_push_into_an_unowned_loaded_chunk() {
        use std::sync::Arc;
        let source = super::super::anvil::AnvilChunkSource::new_memory();
        for x in [0, 1] {
            loop {
                if let Some(result) = source.get(x, 0, 0) {
                    result.unwrap();
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        }
        let piston =
            blocks::state_id("piston", &[("facing", "east"), ("extended", "false")]).unwrap();
        let stone = state("stone");
        source.set_block(14, 70, 0, u32::from(piston)).unwrap();
        source.set_block(15, 70, 0, u32::from(stone)).unwrap();
        let held = HashMap::from([(ferrite_region::ChunkPos(0, 0), 1)]);
        let tracking = Arc::default();
        let world = super::super::fluid::RegionFluidWorld::new(&source, &held, &tracking);
        assert!(extension(&world, [14, 70, 0]).is_none());
        assert_eq!(source.block(14, 70, 0), Some(u32::from(piston)));
        assert_eq!(source.block(15, 70, 0), Some(u32::from(stone)));
    }

    #[test]
    fn world_border_includes_minimum_and_excludes_maximum() {
        let border = super::super::world_border::WorldBorderState {
            center_x: 0.0,
            center_z: 0.0,
            diameter: 10.0,
            ..Default::default()
        };
        assert!(within_border(&border, [-5, 64, 0]));
        assert!(within_border(&border, [4, 64, 0]));
        assert!(!within_border(&border, [5, 64, 0]));
        assert!(!within_border(&border, [-6, 64, 0]));
    }

    #[test]
    fn extension_changes_move_a_line_and_create_a_head() {
        let mut grid = Grid::default();
        let base = [0, 64, 0];
        let piston =
            blocks::state_id("piston", &[("facing", "east"), ("extended", "false")]).unwrap();
        let stone = state("stone");
        grid.0.insert(base, piston);
        grid.0.insert([1, 64, 0], stone);
        let operation = extension(&grid, base).unwrap();
        assert_eq!(operation.touched(base), [[1, 64, 0]]);
        assert_eq!(
            operation.shown,
            [base],
            "clients move the blocks by themselves"
        );
        finish(&mut grid, &operation);
        assert_eq!(grid.block([2, 64, 0]), Some(stone));
        assert_eq!(
            grid.block([1, 64, 0]),
            blocks::state_id(
                "piston_head",
                &[("facing", "east"), ("type", "normal"), ("short", "false")]
            )
        );
        assert_eq!(
            grid.block(base),
            blocks::state_id("piston", &[("facing", "east"), ("extended", "true")])
        );
    }

    #[test]
    fn retraction_removes_head_and_pulls_a_block() {
        let mut grid = Grid::default();
        let base = [0, 64, 0];
        let piston =
            blocks::state_id("sticky_piston", &[("facing", "east"), ("extended", "true")]).unwrap();
        let head =
            blocks::state_id("piston_head", &[("facing", "east"), ("type", "sticky")]).unwrap();
        let stone = state("stone");
        grid.0.insert(base, piston);
        grid.0.insert([1, 64, 0], head);
        grid.0.insert([2, 64, 0], stone);
        let operation = retract(&grid, base).unwrap();
        finish(&mut grid, &operation);
        assert_eq!(grid.block([1, 64, 0]), Some(stone));
        assert_eq!(grid.block([2, 64, 0]), Some(state("air")));
        assert_eq!(
            grid.block(base),
            blocks::state_id(
                "sticky_piston",
                &[("facing", "east"), ("extended", "false")]
            )
        );
    }

    #[test]
    fn sticky_retracts_even_when_its_target_cannot_be_pulled() {
        let mut grid = Grid::default();
        let base = [0, 64, 0];
        grid.0.insert(
            base,
            blocks::state_id("sticky_piston", &[("facing", "east"), ("extended", "true")]).unwrap(),
        );
        grid.0.insert(
            [1, 64, 0],
            blocks::state_id("piston_head", &[("facing", "east"), ("type", "sticky")]).unwrap(),
        );
        grid.0.insert([2, 64, 0], state("obsidian"));
        let operation = retract(&grid, base).unwrap();
        finish(&mut grid, &operation);
        assert_eq!(grid.block([1, 64, 0]), Some(state("air")));
        assert_eq!(grid.block([2, 64, 0]), Some(state("obsidian")));
    }

    #[test]
    fn a_plain_piston_leaves_the_block_behind_the_head_when_it_retracts() {
        let mut grid = Grid::default();
        let base = [0, 64, 0];
        grid.0.insert(
            base,
            blocks::state_id("piston", &[("facing", "east"), ("extended", "true")]).unwrap(),
        );
        grid.0.insert(
            [1, 64, 0],
            blocks::state_id("piston_head", &[("facing", "east"), ("type", "normal")]).unwrap(),
        );
        grid.0.insert([2, 64, 0], state("stone"));
        let operation = retract(&grid, base).unwrap();
        finish(&mut grid, &operation);
        assert_eq!(grid.block([1, 64, 0]), Some(state("air")));
        assert_eq!(grid.block([2, 64, 0]), Some(state("stone")));
    }

    #[test]
    fn a_single_block_with_air_behind_it_moves_one_cell() {
        let mut grid = Grid::default();
        grid.0.insert([1, 64, 0], state("stone"));
        let plan = resolve(&grid, [0, 64, 0], Direction::East, true).unwrap();
        assert_eq!(plan.to_move.len(), 1);
        assert!(plan.to_destroy.is_empty());
    }

    #[test]
    fn moving_entity_nbt_uses_vanilla_fields_and_state_encoding() {
        let nbt = moving_entity_nbt(state("stone"), Direction::East, true, 0.0, true).unwrap();
        assert!(matches!(
            nbt.get("blockState"),
            Some(Tag::String(name)) if name == "minecraft:stone"
        ));
        assert!(matches!(nbt.get("facing"), Some(Tag::Byte(5))));
        assert!(matches!(nbt.get("progress"), Some(Tag::Float(progress)) if *progress == 0.0));
        assert!(matches!(nbt.get("extending"), Some(Tag::Byte(1))));
        assert!(matches!(nbt.get("source"), Some(Tag::Byte(1))));

        let stairs = blocks::state_id("oak_stairs", &[("facing", "east")]).unwrap();
        let Some(Tag::Compound(encoded)) = block_state_tag(stairs) else {
            panic!("non-default state must use the id/properties encoding");
        };
        assert!(matches!(
            encoded.get("id"),
            Some(Tag::String(name)) if name == "minecraft:oak_stairs"
        ));
        assert!(matches!(encoded.get("properties"), Some(Tag::Compound(_))));
    }

    #[test]
    fn moving_head_keeps_the_sticky_type() {
        let head = blocks::state_id(
            "piston_head",
            &[("facing", "east"), ("type", "sticky"), ("short", "false")],
        )
        .unwrap();
        let block = MovingBlock::new([1, 64, 0], head, Direction::East, true, true);
        let state = block.block().unwrap();
        let (name, properties) = blocks::state(state).unwrap();
        assert_eq!(name, "minecraft:moving_piston");
        assert!(properties.contains(&("facing", "east")));
        assert!(properties.contains(&("type", "sticky")));
        assert!(moving_state(Direction::East, false).is_some());
    }

    #[test]
    fn extension_then_retraction_restores_the_world_state() {
        let mut grid = Grid::default();
        let base = [0, 64, 0];
        let sticky = blocks::state_id(
            "sticky_piston",
            &[("facing", "east"), ("extended", "false")],
        )
        .unwrap();
        let stone = state("stone");
        grid.0.insert(base, sticky);
        grid.0.insert([1, 64, 0], stone);

        let out = extension(&grid, base).unwrap();
        let cells = |operation: &Operation| {
            (operation.moving.iter())
                .map(|block| (block.pos, block.source))
                .collect::<Vec<_>>()
        };
        assert_eq!(cells(&out), [([2, 64, 0], false), ([1, 64, 0], true)]);
        finish(&mut grid, &out);

        let back = retract(&grid, base).unwrap();
        assert_eq!(cells(&back), [(base, true), ([1, 64, 0], false)]);
        finish(&mut grid, &back);
        assert_eq!(grid.block([1, 64, 0]), Some(stone));
        assert_eq!(grid.block([2, 64, 0]), Some(state("air")));
        assert_eq!(
            grid.block(base),
            blocks::state_id(
                "sticky_piston",
                &[("facing", "east"), ("extended", "false")]
            )
        );
    }

    #[test]
    fn glazed_terracotta_is_pushed_but_never_pulled() {
        let mut grid = Grid::default();
        let base = [0, 64, 0];
        let glazed = state("white_glazed_terracotta");
        grid.0.insert([1, 64, 0], glazed);
        let extension = resolve(&grid, base, Direction::East, true).unwrap();
        assert_eq!(extension.to_move, vec![[1, 64, 0]]);

        grid.0.insert(
            base,
            blocks::state_id("sticky_piston", &[("facing", "east"), ("extended", "true")]).unwrap(),
        );
        grid.0.insert(
            [1, 64, 0],
            blocks::state_id("piston_head", &[("facing", "east"), ("type", "sticky")]).unwrap(),
        );
        grid.0.insert([2, 64, 0], glazed);
        let back = retract(&grid, base).unwrap();
        assert_eq!(back.moving.len(), 1, "only the base itself");
        assert_eq!(grid.block([2, 64, 0]), Some(glazed));
    }

    #[test]
    fn a_dropped_block_stays_where_the_head_left_it() {
        let mut grid = Grid::default();
        let base = [0, 64, 0];
        grid.0.insert(
            base,
            blocks::state_id("sticky_piston", &[("facing", "east"), ("extended", "true")]).unwrap(),
        );
        grid.0.insert([2, 64, 0], state("stone"));
        for (kind, dropped) in [(EventKind::Drop, false), (EventKind::Retract, true)] {
            let operation = retraction(&grid, base, kind, dropped).unwrap();
            assert_eq!(operation.moving.len(), 1, "only the base itself");
            let mut after = Grid(grid.0.clone());
            finish(&mut after, &operation);
            assert_eq!(after.block([2, 64, 0]), Some(state("stone")));
        }
    }

    #[test]
    fn a_moving_block_survives_its_block_entity() {
        let stairs = blocks::state_id("oak_stairs", &[("facing", "east")]).unwrap();
        for (state, extending, source) in [
            (state("stone"), true, false),
            (stairs, false, false),
            (state("sticky_piston"), false, true),
        ] {
            let mut block =
                MovingBlock::new([5, 64, -3], state, Direction::North, extending, source);
            block.progress = 0.5;
            block.before = 0.5;
            let entity = block.entity().unwrap();
            assert_eq!(MovingBlock::of_entity(block.pos, &entity), Some(block));
        }
    }

    #[test]
    fn a_moving_block_pushes_what_is_in_its_way_only() {
        let block = MovingBlock::new([2, 64, 0], state("stone"), Direction::East, true, false);
        let at = |x: f64| AABB::new(x, 64.0, 0.4, x + 0.25, 64.25, 0.65);
        // The block starts a cell back, so its front is at x = 2 and goes on to 2.5.
        assert_eq!(block.push(0.5, at(2.0)), Some(0.51));
        assert_eq!(block.push(0.5, at(2.25)), Some(0.26));
        assert_eq!(block.push(0.5, at(2.5)), None);
        let mut boxes = Vec::new();
        block.collision(Some(Direction::East), &mut boxes);
        assert!(boxes.is_empty(), "what goes along does not bump into it");
        block.collision(None, &mut boxes);
        assert_eq!(boxes, [AABB::new(1.0, 64.0, 0.0, 2.0, 65.0, 1.0)]);
    }

    #[test]
    fn moving_blocks_split_and_merge_with_a_region() {
        let stone = |x| MovingBlock::new([x, 64, 0], state("stone"), Direction::East, true, false);
        let mut moving = Moving::default();
        moving.start(stone(2));
        moving.start(stone(21));
        moving.start(stone(2));
        assert_eq!(
            moving.positions(),
            [[21, 64, 0], [2, 64, 0]],
            "one block a cell"
        );
        let mut gone = moving.split(|pos| pos[0] < 16);
        assert_eq!(gone.positions(), [[2, 64, 0]]);
        assert_eq!(moving.positions(), [[21, 64, 0]]);
        moving.merge(std::mem::take(&mut gone));
        assert_eq!(moving.positions(), [[21, 64, 0], [2, 64, 0]]);
    }

    #[test]
    fn a_sticky_line_stops_at_the_other_sticky_material() {
        let mut grid = Grid::default();
        grid.0.insert([1, 64, 0], state("slime_block"));
        grid.0.insert([1, 65, 0], state("slime_block"));
        grid.0.insert([0, 65, 0], state("slime_block"));
        grid.0.insert([-1, 65, 0], state("honey_block"));
        let plan = resolve(&grid, [0, 64, 0], Direction::East, true).unwrap();
        assert!(plan.to_move.contains(&[0, 65, 0]));
        assert!(plan.to_move.contains(&[1, 65, 0]));
        assert!(!plan.to_move.contains(&[-1, 65, 0]));
    }

    #[test]
    fn a_line_that_runs_into_a_queued_block_moves_before_it() {
        let grid = Grid::default();
        let mut resolver = Resolver {
            world: &grid,
            base: [0, 64, 0],
            extending: true,
            piston_facing: Direction::East,
            push_direction: Direction::East,
            head_cell: [1, 64, 0],
            air: state("air"),
            plan: Plan {
                to_move: vec![[1, 64, 0], [2, 64, 0], [3, 64, 0], [4, 64, 0]],
                to_destroy: Vec::new(),
            },
        };
        resolver.reorder_list_at_collision(2, 1);
        assert_eq!(
            resolver.plan.to_move,
            vec![[1, 64, 0], [3, 64, 0], [4, 64, 0], [2, 64, 0]]
        );
    }

    #[tokio::test]
    async fn a_sticky_side_branch_into_an_unowned_chunk_rejects_the_plan() {
        use std::sync::Arc;
        let source = super::super::anvil::AnvilChunkSource::new_memory();
        loop {
            if let Some(result) = source.get(0, 0, 0) {
                result.unwrap();
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let piston =
            blocks::state_id("piston", &[("facing", "east"), ("extended", "false")]).unwrap();
        let slime = state("slime_block");
        let stone = state("stone");
        source.set_block(13, 70, 14, u32::from(piston)).unwrap();
        source.set_block(14, 70, 14, u32::from(slime)).unwrap();
        source.set_block(14, 70, 15, u32::from(stone)).unwrap();
        source.set_block(15, 70, 15, u32::from(stone)).unwrap();
        let held = HashMap::from([(ferrite_region::ChunkPos(0, 0), 1)]);
        let tracking = Arc::default();
        let world = super::super::fluid::RegionFluidWorld::new(&source, &held, &tracking);
        assert!(extension(&world, [13, 70, 14]).is_none());
    }

    #[tokio::test]
    async fn a_sticky_retraction_across_an_unowned_chunk_retracts_without_a_pull() {
        use std::sync::Arc;
        let source = super::super::anvil::AnvilChunkSource::new_memory();
        loop {
            if let Some(result) = source.get(0, 0, 0) {
                result.unwrap();
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let sticky =
            blocks::state_id("sticky_piston", &[("facing", "east"), ("extended", "true")]).unwrap();
        let head =
            blocks::state_id("piston_head", &[("facing", "east"), ("type", "sticky")]).unwrap();
        source.set_block(14, 70, 0, u32::from(sticky)).unwrap();
        source.set_block(15, 70, 0, u32::from(head)).unwrap();
        let held = HashMap::from([(ferrite_region::ChunkPos(0, 0), 1)]);
        let tracking = Arc::default();
        let world = super::super::fluid::RegionFluidWorld::new(&source, &held, &tracking);
        let operation = retraction(&world, [14, 70, 0], EventKind::Retract, false).unwrap();
        assert_eq!(operation.moving.len(), 1, "only the base itself");
        let edited: Vec<_> = operation.edits.iter().map(|&(pos, _, _)| pos).collect();
        assert_eq!(edited, [[14, 70, 0], [15, 70, 0]]);
    }
}

/// Pins the behaviour behind Paper's `unsupported-settings` piston keys.
#[cfg(test)]
mod unsupported_settings_tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct Grid(HashMap<[i32; 3], u16>);
    impl PistonWorld for Grid {
        fn block(&self, pos: [i32; 3]) -> Option<u16> {
            Some(*self.0.get(&pos).unwrap_or(&0))
        }
        fn has_block_entity(&self, _: [i32; 3]) -> bool {
            false
        }
    }
    fn state(name: &str) -> u16 {
        blocks::default_state(name).unwrap_or_else(|| panic!("no block {name}"))
    }
    fn base(facing: &str, extended: &str) -> u16 {
        blocks::state_id("piston", &[("facing", facing), ("extended", extended)]).unwrap()
    }
    fn head(facing: &str) -> u16 {
        blocks::state_id("piston_head", &[("facing", facing), ("type", "normal")]).unwrap()
    }

    #[test]
    fn removing_a_head_orphans_exactly_its_extended_base() {
        let mut grid = Grid::default();
        grid.0.insert([0, 64, 0], base("east", "true"));
        grid.0.insert([1, 64, 0], head("east"));
        let read = |pos| grid.block(pos);
        let air = state("air");
        assert_eq!(
            orphaned_base(read, [1, 64, 0], head("east"), air),
            Some([0, 64, 0])
        );
        // The same head replaced by a head of the same facing is not a removal.
        assert_eq!(
            orphaned_base(read, [1, 64, 0], head("east"), head("east")),
            None
        );
        // Other blocks are not heads.
        assert_eq!(orphaned_base(read, [1, 64, 0], state("stone"), air), None);
        // A retracted base, a base facing another way, or no base at all leaves nothing.
        grid.0.insert([0, 64, 0], base("east", "false"));
        assert_eq!(
            orphaned_base(|p| grid.block(p), [1, 64, 0], head("east"), air),
            None
        );
        grid.0.insert([0, 64, 0], base("north", "true"));
        assert_eq!(
            orphaned_base(|p| grid.block(p), [1, 64, 0], head("east"), air),
            None
        );
        grid.0.insert([0, 64, 0], state("stone"));
        assert_eq!(
            orphaned_base(|p| grid.block(p), [1, 64, 0], head("east"), air),
            None
        );
    }

    #[tokio::test]
    async fn a_broken_head_removes_the_base_unless_headless_pistons_are_allowed() {
        for allow in [false, true] {
            let source = crate::game::anvil::AnvilChunkSource::new_memory();
            source.prefetch(0, 0, 0);
            for _ in 0..2000 {
                if source.block(1, 64, 1).is_some() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
            assert!(source.block(1, 64, 1).is_some(), "chunk never loaded");
            let (base_state, head_state) = (base("east", "true"), head("east"));
            source.set_block(1, 64, 1, u32::from(base_state)).unwrap();
            source.set_block(2, 64, 1, u32::from(head_state)).unwrap();
            // The caller has already replaced the head with air.
            source.set_block(2, 64, 1, 0).unwrap();
            let removed =
                remove_orphaned_base(&source, [2, 64, 1], head_state, state("air"), allow);
            let left = source.block(1, 64, 1).unwrap();
            if allow {
                assert_eq!(removed, None);
                assert_eq!(left, u32::from(base_state), "headless piston is kept");
            } else {
                assert_eq!(removed, Some([1, 64, 1]));
                assert_eq!(left, 0, "no headless piston is left standing");
            }
        }
    }

    #[test]
    fn permanent_blocks_cannot_be_pushed_or_destroyed_by_a_piston() {
        for name in [
            "bedrock",
            "end_portal_frame",
            "end_portal",
            "end_gateway",
            "barrier",
            "command_block",
            "reinforced_deepslate",
        ] {
            let mut grid = Grid::default();
            // Directly in front of the piston.
            grid.0.insert([1, 64, 0], state(name));
            assert!(
                resolve(&grid, [0, 64, 0], Direction::East, true).is_none(),
                "{name} in front must stop the piston"
            );
            // Behind a pushed block: the push is refused, nothing is destroyed.
            grid.0.insert([1, 64, 0], state("stone"));
            grid.0.insert([2, 64, 0], state(name));
            assert!(
                resolve(&grid, [0, 64, 0], Direction::East, true).is_none(),
                "{name} behind a pushed block must stop the push"
            );
        }
    }

    #[test]
    fn skulls_and_pots_break_but_chests_stop_a_piston() {
        for (name, moves) in [
            ("skeleton_skull", true),
            ("shulker_box", true),
            ("decorated_pot", true),
            ("chest", false),
            ("beacon", false),
        ] {
            let mut grid = Grid::default();
            grid.0.insert([1, 64, 0], state(name));
            let push = resolve(&grid, [0, 64, 0], Direction::East, true);
            assert_eq!(push.is_some(), moves, "{name}");
        }
    }

    #[test]
    fn tnt_carpets_and_rails_move_without_leaving_a_copy() {
        for name in ["tnt", "white_carpet", "rail"] {
            let mut grid = Grid::default();
            let moved = state(name);
            grid.0.insert([0, 64, 0], base("east", "false"));
            grid.0.insert([1, 64, 0], moved);
            let operation =
                extension(&grid, [0, 64, 0]).unwrap_or_else(|| panic!("{name} can be pushed"));
            for &(pos, _, next) in &operation.edits {
                grid.0.insert(pos, u16::try_from(next).unwrap());
            }
            assert!(
                !grid.0.values().any(|&s| s == moved),
                "{name}: it is on the move"
            );
            for block in operation.moving {
                grid.0.insert(block.pos, block.state);
            }
            let copies = grid.0.values().filter(|&&s| s == moved).count();
            assert_eq!(copies, 1, "{name}: pushing must not duplicate the block");
            assert_eq!(
                grid.block([2, 64, 0]),
                Some(moved),
                "{name} advanced one cell"
            );
        }
    }
}
