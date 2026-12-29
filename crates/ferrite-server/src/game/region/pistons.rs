//! Pistons at work: the block events that start them (`PistonBaseBlock.triggerEvent`) and the
//! blocks on the move (`PistonMovingBlockEntity.tick`), with the entities they push.

use super::super::{
    anvil::AnvilChunkSource,
    fluid::RegionFluidWorld,
    neighbors,
    piston::{self, EventKind, MovingBlock},
    redstone::RedstoneWorld,
};
use super::*;
use ferrite_entity::{EntityKey, Flags, physics};
use ferrite_math::{AABB, Direction, Vec3};

type Pos = [i32; 3];

/// Block events that follow each other in one tick; pistons cannot go on for longer.
const ROUNDS: usize = 64;
/// How far pistons move an entity along an axis in one tick (`Entity.limitPistonMovement`).
const MOST: f64 = 0.51;

/// The boxes of the block on its way through `pos`, for [`BlockGetter::moving_boxes`].
pub(super) fn moving_boxes(
    source: Option<&AnvilChunkSource>,
    pos: Pos,
    pushed: Option<Direction>,
    out: &mut Vec<AABB>,
) {
    let moving = source
        .and_then(|source| source.block_entity(pos[0], pos[1], pos[2]))
        .and_then(|entity| MovingBlock::of_entity(pos, &entity));
    if let Some(moving) = moving {
        moving.collision(pushed, out);
    }
}

/// The blocks around an entity that a piston moves in one direction: what goes the same way
/// does not hold it up.
struct Pushed<'a, 'b> {
    blocks: &'a TickBlocks<'b>,
    direction: Direction,
}

impl BlockGetter for Pushed<'_, '_> {
    fn block_state(&self, x: i32, y: i32, z: i32) -> Option<u16> {
        self.blocks.block_state(x, y, z)
    }

    fn moving_boxes(&self, x: i32, y: i32, z: i32, out: &mut Vec<AABB>) {
        moving_boxes(self.blocks.source, [x, y, z], Some(self.direction), out);
    }
}

/// How far each entity was pushed this tick.
#[derive(Default)]
struct Shoves {
    entities: HashMap<EntityKey, [f64; 3]>,
    players: HashMap<Uuid, [f64; 3]>,
}

/// `Entity.limitPistonMovement` of a push along one axis.
fn limited(moved: &mut [f64; 3], direction: Direction, distance: f64) -> Vec3 {
    let (dx, dy, dz) = direction.step();
    let step = [dx, dy, dz].map(f64::from);
    let axis = step.iter().position(|&step| step != 0.0).unwrap_or(1);
    let total = (moved[axis] + step[axis] * distance).clamp(-MOST, MOST);
    let along = total - moved[axis];
    moved[axis] = total;
    if along.abs() <= f64::from(1.0E-5_f32) {
        return Vec3::ZERO;
    }
    let mut delta = [0.0; 3];
    delta[axis] = along;
    Vec3::new(delta[0], delta[1], delta[2])
}

fn state_at(source: &AnvilChunkSource, pos: Pos) -> Option<u16> {
    source
        .block(pos[0], pos[1], pos[2])
        .and_then(|state| u16::try_from(state).ok())
}

fn chunk_of(pos: Pos) -> (i32, i32) {
    (pos[0].div_euclid(16), pos[2].div_euclid(16))
}

impl Region {
    fn piston_world<'a>(
        &'a self,
        ctx: &'a TickContext,
        source: &'a AnvilChunkSource,
    ) -> RegionFluidWorld<'a, impl std::hash::BuildHasher + use<'a>> {
        RegionFluidWorld::new(source, &self.held_chunks, &ctx.tracking)
            .with_signals(&ctx.signals)
            .with_ticking(&self.ticking)
            .with_plugins(self.natural.as_ref())
    }

    /// Blocks that were on the move when their chunk was saved go on.
    pub(in super::super) fn resume_pistons(
        &mut self,
        source: &AnvilChunkSource,
        chunk: (i32, i32),
    ) {
        let found = source.with_loaded_chunk(chunk.0, chunk.1, |loaded| {
            (loaded.block_entities.iter())
                .filter_map(|(&(x, y, z), entity)| {
                    let pos = [chunk.0 * 16 + i32::from(x), y, chunk.1 * 16 + i32::from(z)];
                    MovingBlock::of_entity(pos, entity)
                })
                .collect::<Vec<_>>()
        });
        for block in found.unwrap_or_default() {
            if self.moving.at(block.pos).is_none() {
                self.moving.start(block);
            }
        }
    }

    /// `ServerLevel.runBlockEvents` for pistons. Whether any block changed.
    pub(super) fn run_block_events(
        &mut self,
        ctx: &TickContext,
        source: &AnvilChunkSource,
    ) -> bool {
        let mut moved = false;
        for _ in 0..ROUNDS {
            if !self.redstone.has_told_pistons() {
                break;
            }
            let mut redstone = std::mem::take(&mut self.redstone);
            let events = redstone.take_piston_events(&self.piston_world(ctx, source), |pos| {
                let block = self.moving.at(pos)?;
                block.extending.then_some(block.facing)
            });
            self.redstone = redstone;
            for event in events {
                moved |= self.run_piston(ctx, source, event);
            }
        }
        if moved {
            self.redstone_outcome(ctx, source);
        }
        moved
    }

    fn run_piston(
        &mut self,
        ctx: &TickContext,
        source: &AnvilChunkSource,
        event: piston::Event,
    ) -> bool {
        let pos = event.pos;
        let Some(before) = state_at(source, pos) else {
            return false;
        };
        let Some((facing, sticky, extended)) = piston::piston(before) else {
            return false;
        };
        let extending = event.kind == EventKind::Extend;
        let powered = (self.redstone).piston_powered(&self.piston_world(ctx, source), pos, facing);
        if extending == extended || powered != extending {
            return false;
        }
        let front = beside(pos, facing);
        let last = beside(front, facing);
        let mut dropped = false;
        if !extending {
            // A head that is still on its way out arrives at once, as does what it pushes.
            if self.moving.at(front).is_some() {
                self.finish_moving(ctx, source, front, true);
            }
            if sticky
                && (self.moving.at(last))
                    .is_some_and(|block| block.extending && block.facing == facing)
            {
                self.finish_moving(ctx, source, last, true);
                dropped = true;
            }
        }
        let operation = {
            let world = self.piston_world(ctx, source);
            if extending {
                piston::extension(&world, pos)
            } else {
                piston::retraction(&world, pos, event.kind, dropped)
            }
        };
        let Some(operation) = operation else {
            return dropped;
        };
        let border = lock_game_state(&ctx.state, ctx.profiler.as_deref())
            .borders
            .of(source.dimension())
            .clone();
        if operation.edits.iter().any(|&(at, _, _)| {
            !piston::within_border(&border, at) || !piston::within_height(source.dimension(), at)
        }) {
            return dropped;
        }
        if let Some(plugins) = &self.natural
            && !plugins.piston(pos, facing, extending, &operation.touched(pos))
        {
            return dropped;
        }
        if let Err(error) = source.compare_set_blocks(&operation.edits) {
            tracing::warn!(?pos, %error, "piston movement rejected");
            return dropped;
        }
        self.show_piston(ctx, pos, before, facing, event.kind);
        for block in operation.moving {
            let entity = block.entity();
            let [x, y, z] = block.pos;
            let stored = source.update_block_entity_data(x, y, z, |slot| {
                *slot = entity;
                (true, ())
            });
            if let Err(error) = stored {
                tracing::warn!(?pos, %error, "a moving block was not stored");
            }
            self.moving.start(block);
        }
        for &at in &operation.shown {
            self.show_block(ctx, source, at);
        }
        for &(at, state) in &operation.destroyed {
            game_event::post_block(Event::BlockDestroy, at, None, Some(state));
            self.spawn_block_drops(source, at, state);
        }
        let seen: Vec<Pos> = operation.edits.iter().map(|&(at, _, _)| at).collect();
        self.blocks_moved(ctx, source, operation.told, &seen);
        if extending {
            // It counts as extended only after all of them have heard of it.
            self.redstone.piston_answered(pos);
        }
        let (sound, spread) = if extending {
            ("minecraft:block.piston.extend", 0.25)
        } else {
            ("minecraft:block.piston.contract", 0.15)
        };
        events::post_sound(pos, sound, state_at(source, pos));
        let pitch = self.rng.next_f32() * spread + 0.6;
        self.play_sound_near_with_source(block_sound_center(pos), sound, 0.5, pitch, 4);
        true
    }

    /// The block event: clients move the head and the blocks by themselves.
    fn show_piston(
        &self,
        ctx: &TickContext,
        pos: Pos,
        state: u16,
        facing: Direction,
        kind: EventKind,
    ) {
        let block = ferrite_data::blocks::state(state)
            .and_then(|(name, _)| ferrite_data::registries::id("minecraft:block", name));
        let Some(block) = block else {
            return;
        };
        let event = BlockEvent {
            pos: ferrite_protocol::types::BlockPos::new(pos[0], pos[1], pos[2]),
            block: VarInt(block),
            param_a: match kind {
                EventKind::Extend => 0,
                EventKind::Retract => 1,
                EventKind::Drop => 2,
            },
            param_b: match facing {
                Direction::Down => 0,
                Direction::Up => 1,
                Direction::North => 2,
                Direction::South => 3,
                Direction::West => 4,
                Direction::East => 5,
            },
        };
        broadcast_tracked_chunk(
            &ctx.tracking.lock().unwrap(),
            ctx.dimension,
            chunk_of(pos),
            &packet(&event),
        );
    }

    fn show_block(&self, ctx: &TickContext, source: &AnvilChunkSource, pos: Pos) {
        let Some(state) = state_at(source, pos) else {
            return;
        };
        let update = BlockUpdate {
            location: ferrite_protocol::types::BlockPos::new(pos[0], pos[1], pos[2]).pack(),
            block_state: VarInt(i32::from(state)),
        };
        broadcast_tracked_chunk(
            &ctx.tracking.lock().unwrap(),
            ctx.dimension,
            chunk_of(pos),
            &packet(&update),
        );
    }

    /// What is around blocks that a piston took away or put down notices: the shapes around
    /// `seen`, and the neighbours of `told`, which names what was there before.
    pub(super) fn blocks_moved(
        &mut self,
        ctx: &TickContext,
        source: &AnvilChunkSource,
        mut told: Vec<(Pos, u16)>,
        seen: &[Pos],
    ) {
        for &at in seen {
            // A body drawing its head back has the shape of an extended piston until it is done.
            let body = (self.moving.at(at)).is_some_and(|block| block.source && !block.extending);
            if !body {
                self.updates.block_changed(at);
            }
        }
        let mut broken = Vec::new();
        self.apply_neighbor_updates(source, ctx, &mut broken);
        for &(at, state) in &broken {
            self.spawn_block_drops(source, at, state);
        }
        told.extend(broken);
        let changed: Vec<Pos> = told.iter().map(|&(at, _)| at).collect();
        let mut redstone = std::mem::take(&mut self.redstone);
        let mut dispensers = std::mem::take(&mut self.dispensers);
        let triggered = {
            let mut world = self.piston_world(ctx, source);
            redstone.settle_moved(&mut world, &told, seen);
            dispensers.blocks_changed(source, &changed);
            dispensers.tell(source, &redstone.take_told_dispensers());
            dispensers.notice(source, &redstone, &world)
        };
        self.redstone = redstone;
        self.dispensers = dispensers;
        if !triggered.is_empty() {
            self.place_blocks(ctx, &triggered);
        }
        self.schedule_placed(source, seen);
        self.solidify_powder(ctx, seen);
        self.schedule_gravity(source, seen);
        for at in changed {
            self.wake_fluids(&ctx.signals, source.dimension(), at);
        }
    }

    /// A block arrives where a piston moved it: when its time is over, or at once when the
    /// piston turns around (`forced`, `PistonMovingBlockEntity.finalTick`).
    fn finish_moving(
        &mut self,
        ctx: &TickContext,
        source: &AnvilChunkSource,
        pos: Pos,
        forced: bool,
    ) {
        let Some(block) = self.moving.take(pos) else {
            return;
        };
        let [x, y, z] = pos;
        let _ = source.update_block_entity_data(x, y, z, |slot| {
            let mine =
                (slot.as_ref()).is_some_and(|entity| MovingBlock::of_entity(pos, entity).is_some());
            if mine {
                *slot = None;
            }
            (mine, ())
        });
        let Some(here) = state_at(source, pos).filter(|&here| physics::is_moving(Some(here)))
        else {
            return;
        };
        let air = ferrite_data::blocks::default_state("air").unwrap_or(0);
        let mut next = if forced && block.source {
            air
        } else {
            neighbors::settled_shape(block.state, pos, source)
        };
        let breaks = next == air && block.state != air && !(forced && block.source);
        if !forced && neighbors::property(next, "waterlogged") == Some("true") {
            next = neighbors::with_property(next, "waterlogged", "false").unwrap_or(next);
        }
        let set = source.compare_set_block(x, y, z, Some(u32::from(here)), u32::from(next));
        if let Err(error) = set {
            tracing::warn!(?pos, %error, "a moving block was not put down");
            return;
        }
        self.show_block(ctx, source, pos);
        if breaks {
            self.block_break_effect(ctx, pos, block.state);
            self.spawn_block_drops(source, pos, block.state);
        }
        let mut redstone = std::mem::take(&mut self.redstone);
        redstone.observer_arrived(&mut self.piston_world(ctx, source), pos);
        self.redstone = redstone;
        self.blocks_moved(ctx, source, vec![(pos, here)], &[pos]);
        if super::super::golem::is_pumpkin_state(next) {
            self.construct_golem(ctx, pos);
        }
    }

    /// The block entity tick of the blocks on the move: they carry entities along and, two
    /// ticks after they left, turn into blocks again.
    pub(super) fn tick_moving(
        &mut self,
        ctx: &TickContext,
        source: &AnvilChunkSource,
        blocks: &TickBlocks,
    ) {
        if self.moving.is_empty() {
            return;
        }
        let mut shoves = Shoves::default();
        let mut arrived = false;
        for pos in self.moving.positions() {
            if !RedstoneWorld::ticking(&self.piston_world(ctx, source), pos) {
                continue;
            }
            let Some(block) = self.moving.at_mut(pos) else {
                continue;
            };
            block.before = block.progress;
            if block.before >= 1.0 {
                self.finish_moving(ctx, source, pos, false);
                blocks.seen.borrow_mut().clear();
                arrived = true;
                continue;
            }
            let progress = block.progress + 0.5;
            let block = block.clone();
            self.push_entities(&block, progress, blocks, &mut shoves);
            let Some(block) = self.moving.at_mut(pos) else {
                continue;
            };
            block.progress = progress.min(1.0);
            let entity = block.entity();
            let [x, y, z] = pos;
            let _ = source.update_block_entity_data(x, y, z, |slot| {
                let there = slot.is_some();
                if there {
                    *slot = entity;
                }
                (there, ())
            });
            blocks.seen.borrow_mut().clear();
        }
        if arrived {
            self.redstone_outcome(ctx, source);
        }
    }

    /// `moveCollidedEntities` and `moveStuckEntities`.
    fn push_entities(
        &mut self,
        block: &MovingBlock,
        progress: f32,
        blocks: &TickBlocks,
        shoves: &mut Shoves,
    ) {
        let direction = block.direction();
        let blocks = Pushed { blocks, direction };
        if let Some(reach) = block.reach(progress) {
            for key in self.entities.query_vec(reach) {
                let Some(bounds) = self.pushable(key).filter(|b| b.intersects(reach)) else {
                    continue;
                };
                if block.throws() {
                    let mut speed = self.entities.vel(key).unwrap_or_default();
                    let (dx, dy, dz) = direction.step();
                    match direction {
                        Direction::West | Direction::East => speed.x = f64::from(dx),
                        Direction::Down | Direction::Up => speed.y = f64::from(dy),
                        Direction::North | Direction::South => speed.z = f64::from(dz),
                    }
                    self.entities.set_vel(key, speed);
                }
                let Some(distance) = block.push(progress, bounds) else {
                    continue;
                };
                self.shove(key, direction, distance, &blocks, shoves);
                let bounds = self.entities.bbox(key).unwrap_or(bounds);
                if let Some(distance) = block.out_of_base(progress, bounds) {
                    self.shove(key, direction.opposite(), distance, &blocks, shoves);
                }
            }
            // The clients move their own players; here they only keep up. What slime throws is
            // left to them altogether.
            if !block.throws() {
                for player in self.players.values_mut().filter(|p| p.gamemode != 3) {
                    let bounds = player_box(player);
                    let Some(distance) = (bounds.intersects(reach))
                        .then(|| block.push(progress, bounds))
                        .flatten()
                    else {
                        continue;
                    };
                    shove_player(player, direction, distance, &blocks, shoves);
                    if let Some(distance) = block.out_of_base(progress, player_box(player)) {
                        shove_player(player, direction.opposite(), distance, &blocks, shoves);
                    }
                }
            }
        }
        if let Some(top) = block.carries() {
            let distance = f64::from(progress - block.progress);
            let on_top = |at: Vec3| {
                at.x >= top.min.x && at.x <= top.max.x && at.z >= top.min.z && at.z <= top.max.z
            };
            for key in self.entities.query_vec(top) {
                let stands = self.pushable(key).is_some_and(|b| b.intersects(top))
                    && (self.entities.flags(key)).is_some_and(|f| f.has(Flags::ON_GROUND))
                    && self.entities.pos(key).is_some_and(on_top);
                if stands {
                    self.shove(key, direction, distance, &blocks, shoves);
                }
            }
            for player in self.players.values_mut().filter(|p| p.gamemode != 3) {
                let at = Vec3::new(player.pos[0], player.pos[1], player.pos[2]);
                if player.ground && player_box(player).intersects(top) && on_top(at) {
                    shove_player(player, direction, distance, &blocks, shoves);
                }
            }
        }
    }

    /// The box of an entity that pistons push (`getPistonPushReaction`).
    fn pushable(&self, key: EntityKey) -> Option<AABB> {
        let data = self.entities.data(key)?;
        let gone = self.entities.flags(key)?.has(Flags::REMOVED);
        let kind = ferrite_data::entity_props::get(data.kind).key;
        let ignores = match kind {
            "minecraft:armor_stand" => data.width == 0.0,
            "minecraft:marker"
            | "minecraft:interaction"
            | "minecraft:item_display"
            | "minecraft:block_display"
            | "minecraft:text_display"
            | "minecraft:area_effect_cloud"
            | "minecraft:item_frame"
            | "minecraft:glow_item_frame"
            | "minecraft:painting"
            | "minecraft:leash_knot" => true,
            _ => false,
        };
        (!gone && !ignores).then(|| self.entities.bbox(key))?
    }

    /// `moveEntityByPiston`.
    fn shove(
        &mut self,
        key: EntityKey,
        direction: Direction,
        distance: f64,
        blocks: &Pushed,
        shoves: &mut Shoves,
    ) {
        let delta = limited(shoves.entities.entry(key).or_default(), direction, distance);
        if delta == Vec3::ZERO {
            return;
        }
        physics::move_entity(&mut self.entities, key, delta, blocks);
        if let Some(flags) = self.entities.flags_mut(key) {
            flags.set(Flags::NEEDS_SYNC, true);
        }
    }
}

fn beside(pos: Pos, direction: Direction) -> Pos {
    let (dx, dy, dz) = direction.step();
    [pos[0] + dx, pos[1] + dy, pos[2] + dz]
}

fn player_box(player: &Player) -> AABB {
    let [x, y, z] = player.pos;
    let height = if player.sleeping.is_some() {
        0.2
    } else if player.sneaking {
        1.5
    } else {
        1.8
    };
    AABB::new(x - 0.3, y, z - 0.3, x + 0.3, y + height, z + 0.3)
}

fn shove_player(
    player: &mut Player,
    direction: Direction,
    distance: f64,
    blocks: &Pushed,
    shoves: &mut Shoves,
) {
    let moved = shoves.players.entry(player.uuid).or_default();
    let delta = limited(moved, direction, distance);
    let delta = physics::collide(blocks, player_box(player), delta);
    player.pos[0] += delta.x;
    player.pos[1] += delta.y;
    player.pos[2] += delta.z;
    (player.positions.lock().unwrap_or_else(|e| e.into_inner())).insert(player.uuid, player.pos);
    let _ = player.signals.send(Signal::Update {
        uuid: player.uuid,
        pos: player.pos,
        yaw: player.yaw,
        pitch: player.pitch,
        ground: player.ground,
    });
}
