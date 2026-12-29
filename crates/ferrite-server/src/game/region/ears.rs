//! What sculk sensors, shriekers, catalysts and wardens of a region hear and do about it
//! (vanilla 26.3 `GameEventDispatcher`, `VibrationSystem.Ticker` and the sculk blocks).
use super::{Region, Signal, TickContext, block_sound_center, lock_game_state, mob};
use crate::game::{
    anvil::AnvilChunkSource,
    block_ticks::BlockTick,
    blocks::{property, with_props},
    fluid::RegionFluidWorld,
    fx::FxMap,
    recipe_unlock::PlainEvent,
    rust_gen::sculk_spread::{self, SculkCursor, SculkWorld},
    sculk::{self, Kind, Memory},
    vibrations::{self, Hearing, Progress, Vibration},
};
use ferrite_entity::{
    EntityKey,
    game_event::{self, Event, Posted, Source},
    mob::MobKind,
};
use ferrite_math::{AABB, Direction, Vec3};
use ferrite_protocol::particle::{ParticleData, VibrationTarget};
use ferrite_region::ChunkPos;
use uuid::Uuid;

type Pos = [i32; 3];

const BLOCKS: i32 = 4;
const HOSTILE: i32 = 5;
const WARDEN_RADIUS: i32 = 16;
const MAX_WARNING: u8 = 4;

/// One sculk block that listens.
#[derive(Debug)]
struct Listener {
    kind: Kind,
    memory: Memory,
    /// An active sensor or a shrieking shrieker, which leaves something behind when it breaks.
    busy: bool,
}

/// Everything in a region that hears game events.
#[derive(Debug, Default)]
pub(super) struct Ears {
    blocks: FxMap<Pos, Listener>,
    wardens: FxMap<Uuid, Hearing>,
    /// How far carts and boats went since their last step.
    pub(super) rides: FxMap<Uuid, super::events::Ride>,
    /// What commands did since the last tick.
    between: Vec<Posted>,
    /// The cached block list these were made from.
    list_rev: (u64, u64),
    clock: i64,
}

impl Ears {
    pub(super) fn split(&mut self, keep: impl Fn(i32, i32) -> bool) -> Self {
        Self {
            blocks: (self.blocks)
                .extract_if(|pos, _| keep(pos[0], pos[2]))
                .collect(),
            wardens: self.wardens.clone(),
            rides: self.rides.clone(),
            between: self.between.clone(),
            list_rev: (0, 0),
            clock: self.clock,
        }
    }

    pub(super) fn merge(&mut self, other: Self) {
        // A vibration is chosen in the tick after it was heard, whatever the clock says.
        self.blocks.extend(other.blocks);
        self.wardens.extend(other.wardens);
        self.rides.extend(other.rides);
        self.between.extend(other.between);
        self.clock = self.clock.max(other.clock);
        self.list_rev = (0, 0);
    }

    fn anyone(&self) -> bool {
        !self.blocks.is_empty() || !self.wardens.is_empty()
    }
}

/// The blocks a catalyst's charge spreads over.
struct Spreading<'a, H> {
    world: RegionFluidWorld<'a, H>,
    changed: Vec<Pos>,
    sounds: Vec<(Pos, String)>,
}

impl<H: std::hash::BuildHasher> SculkWorld for Spreading<'_, H> {
    const RULES: sculk_spread::Rules = sculk_spread::LEVEL;

    fn at(&self, pos: Pos) -> u16 {
        crate::game::redstone::RedstoneWorld::block(&self.world, pos).unwrap_or_else(|| {
            // Nothing grows on what this region does not hold.
            ferrite_data::blocks::default_state("bedrock").unwrap_or(0)
        })
    }

    fn put(&mut self, pos: Pos, state: u16) {
        crate::game::redstone::RedstoneWorld::set_block(&mut self.world, pos, state);
        if let Some((name, _)) = ferrite_data::blocks::state(state) {
            sculk::ensure(self.world.source, pos, name);
        }
        self.changed.push(pos);
    }

    fn sound(&mut self, pos: Pos, name: &str) {
        self.sounds.push((pos, name.to_owned()));
    }
}

fn below(pos: Pos) -> Pos {
    [pos[0], pos[1] - 1, pos[2]]
}

fn block_of(at: Vec3) -> Pos {
    [at.x, at.y, at.z].map(|axis| axis.floor() as i32)
}

fn chunk_of(pos: Pos) -> ChunkPos {
    ChunkPos(pos[0].div_euclid(16), pos[2].div_euclid(16))
}

fn read(source: &AnvilChunkSource, [x, y, z]: Pos) -> Option<u16> {
    source
        .block(x, y, z)
        .and_then(|state| state.try_into().ok())
}

fn is(state: u16, key: &str, value: &str) -> bool {
    property(state, key) == Some(value)
}

fn is_busy(state: u16) -> bool {
    is(state, "sculk_sensor_phase", "active") || is(state, "shrieking", "true")
}

impl Region {
    /// Starts collecting what happens this tick, if anything here can hear it.
    pub(super) fn open_ears(&mut self) {
        self.ears.clock += 1;
        game_event::listen(self.ears.anyone());
    }

    /// Commands and plugins act on a region between two of its ticks: what they do is heard in
    /// the next one.
    pub(super) fn open_task_ears(&mut self) {
        game_event::listen(self.ears.anyone());
    }

    pub(super) fn close_task_ears(&mut self) {
        self.emit_rides();
        self.ears.between.extend(game_event::take());
        game_event::listen(false);
    }

    /// Hands what was posted since the last call to the listeners. What players did before this
    /// tick (`early`) is as old as the last one.
    pub(super) fn hear_events(&mut self, ctx: &TickContext, early: bool) {
        let mut posted = std::mem::take(&mut self.ears.between);
        posted.append(&mut game_event::take());
        let Some(source) = ctx.source.as_deref() else {
            return;
        };
        let now = self.ears.clock - i64::from(early);
        for event in &posted {
            self.hear(source, event, now);
        }
    }

    /// `GameEventDispatcher.post` for everything that waits for a vibration.
    fn hear(&mut self, source: &AnvilChunkSource, posted: &Posted, now: i64) {
        let from = block_of(posted.at);
        let near: Vec<(Pos, Kind)> = (self.ears.blocks.iter())
            .filter(|(pos, ear)| {
                ear.kind != Kind::Catalyst
                    && ear.memory.hearing.current.is_none()
                    && within(from, **pos, ear.kind.radius())
            })
            .map(|(pos, ear)| (*pos, ear.kind))
            .collect();
        for (pos, kind) in near {
            let center = block_sound_center(pos);
            let tag = if kind == Kind::Shrieker {
                "minecraft:shrieker_can_listen"
            } else {
                "minecraft:vibrations"
            };
            let avoidable = kind.is_sensor();
            if !self.can_hear(tag, posted, avoidable)
                || !self.block_receives(source, pos, kind, posted)
                || vibrations::occluded(|at| read(source, at), posted.at, center)
            {
                continue;
            }
            if let Some(ear) = self.ears.blocks.get_mut(&pos) {
                ear.memory.hearing.hear(vibration(posted, center), now);
            }
        }
        if self.ears.wardens.is_empty() {
            return;
        }
        let wardens: Vec<Uuid> = self.ears.wardens.keys().copied().collect();
        for uuid in wardens {
            let Some((key, eyes)) = self.warden_ears(uuid) else {
                continue;
            };
            if !within(from, block_of(eyes), WARDEN_RADIUS)
                || self.ears.wardens[&uuid].current.is_some()
                || !self.can_hear("minecraft:warden_can_listen", posted, true)
                || !self.warden_receives(key, posted)
                || vibrations::occluded(|at| read(source, at), posted.at, eyes)
            {
                continue;
            }
            if let Some(hearing) = self.ears.wardens.get_mut(&uuid) {
                hearing.hear(vibration(posted, eyes), now);
            }
        }
    }

    /// `VibrationSystem.User.isValidVibration` with the advancement for a careful step.
    fn can_hear(&self, tag: &'static str, posted: &Posted, avoidable: bool) -> bool {
        match vibrations::audible(tag, posted) {
            Ok(()) => (posted.source)
                .and_then(|source| self.players.get(&source.uuid))
                .is_none_or(|player| player.gamemode != 3),
            Err(careful) => {
                if careful
                    && avoidable
                    && let Some(player) = posted.source.and_then(|s| self.players.get(&s.uuid))
                {
                    player.note_plain(PlainEvent {
                        trigger: "minecraft:avoid_vibration",
                        ..Default::default()
                    });
                }
                false
            }
        }
    }

    /// `canReceiveVibration` of the sculk blocks.
    fn block_receives(
        &self,
        source: &AnvilChunkSource,
        pos: Pos,
        kind: Kind,
        posted: &Posted,
    ) -> bool {
        let Some(state) = read(source, pos).filter(|state| Kind::of(*state) == Some(kind)) else {
            return false;
        };
        if kind == Kind::Shrieker {
            return is(state, "shrieking", "false") && self.player_behind(posted.source).is_some();
        }
        let itself = matches!(posted.event, Event::BlockPlace | Event::BlockDestroy)
            && block_of(posted.at) == pos;
        !itself && self.sensor_accepts(source, pos, state, posted.event)
    }

    fn sensor_accepts(
        &self,
        source: &AnvilChunkSource,
        pos: Pos,
        state: u16,
        event: Event,
    ) -> bool {
        if event.frequency() == 0 || !is(state, "sculk_sensor_phase", "inactive") {
            return false;
        }
        let Some(back) = property(state, "facing").and_then(|facing| match facing {
            "north" => Some(Direction::South),
            "south" => Some(Direction::North),
            "west" => Some(Direction::East),
            "east" => Some(Direction::West),
            _ => None,
        }) else {
            return true;
        };
        // `CalibratedSculkSensorBlockEntity.getBackSignal`: the only frequency it wants.
        let tracking = Default::default();
        let world = RegionFluidWorld::new(source, &self.held_chunks, &tracking);
        let wanted = self.redstone.power_from(&world, pos, back);
        wanted == 0 || wanted == event.frequency()
    }

    /// `SculkShriekerBlockEntity.tryGetPlayer`.
    fn player_behind(&self, source: Option<Source>) -> Option<Uuid> {
        let source = source?;
        self.player_of(source.uuid).or_else(|| {
            source
                .shooter
                .filter(|uuid| self.players.contains_key(uuid))
        })
    }

    fn player_of(&self, uuid: Uuid) -> Option<Uuid> {
        if self.players.contains_key(&uuid) {
            return Some(uuid);
        }
        let rider = super::super::ride::passengers_of(uuid).into_iter().next();
        let thrower = || {
            let data = self.entities.data(self.entity_key(uuid)?)?;
            data.item.as_ref()?.thrower
        };
        rider
            .filter(|uuid| self.players.contains_key(uuid))
            .or_else(|| thrower().filter(|uuid| self.players.contains_key(uuid)))
    }

    fn warden_ears(&self, uuid: Uuid) -> Option<(EntityKey, Vec3)> {
        let key = self.entity_key(uuid)?;
        let at = self.entities.pos(key)?;
        Some((key, Vec3::new(at.x, at.y + WARDEN_EYES, at.z)))
    }

    /// `Warden$VibrationUser.canReceiveVibration`.
    fn warden_receives(&self, key: EntityKey, posted: &Posted) -> bool {
        mob::state(&self.entities, key)
            .is_some_and(|state| !state.no_ai && !state.is_dead() && state.warden.listens())
            && posted.source.is_none_or(|source| {
                self.is_living(source.uuid)
                    .is_none_or(|_| self.warden_target(source.uuid))
            })
    }

    /// Whether the entity lives, if it is one that can (`LivingEntity`).
    fn is_living(&self, uuid: Uuid) -> Option<bool> {
        if let Some(player) = self.players.get(&uuid) {
            return Some(!player.survival.dead);
        }
        let data = self.entities.data(self.entity_key(uuid)?)?;
        data.mob.as_ref().map(|mob| !mob.is_dead())
    }

    /// `Warden.canTargetEntity`.
    fn warden_target(&self, uuid: Uuid) -> bool {
        if let Some(player) = self.players.get(&uuid) {
            return matches!(player.gamemode, 0 | 2) && !player.survival.dead;
        }
        (self.entity_key(uuid))
            .and_then(|key| mob::state(&self.entities, key))
            .is_some_and(|mob| !mob.is_dead() && mob.kind != MobKind::Warden)
    }

    /// The vibrations on their way to wardens, before the wardens move (`Warden.tick`).
    pub(super) fn tick_warden_ears(&mut self) {
        let listening = self.has_warden();
        if !listening && self.ears.wardens.is_empty() {
            return;
        }
        let present: Vec<Uuid> = (self.entities.keys().iter())
            .filter_map(|&key| self.entities.data(key))
            .filter(|data| data.mob.is_some_and(|mob| mob.kind == MobKind::Warden))
            .map(|data| data.uuid)
            .collect();
        self.ears.wardens.retain(|uuid, _| present.contains(uuid));
        let now = self.ears.clock;
        for uuid in present {
            let progress = self.ears.wardens.entry(uuid).or_default().tick(now);
            let Some((key, eyes)) = self.warden_ears(uuid) else {
                continue;
            };
            if let Progress::Chosen { at, ticks, .. } = progress
                && let Some(id) = self.entities.data(key).map(|data| data.id)
            {
                let target = VibrationTarget::Entity {
                    id,
                    y_offset: WARDEN_EYES as f32,
                };
                self.show_vibration(at, target, ticks);
            }
            if !progress.arrives() {
                continue;
            }
            let hearing = self.ears.wardens.get_mut(&uuid);
            if let Some(heard) = hearing.and_then(Hearing::receive) {
                self.warden_heard(key, eyes, &heard);
            }
        }
    }

    fn has_warden(&self) -> bool {
        (self.entities.keys().iter()).any(|&key| {
            mob::state(&self.entities, key).is_some_and(|mob| mob.kind == MobKind::Warden)
        })
    }

    fn warden_heard(&mut self, key: EntityKey, eyes: Vec3, heard: &Vibration) {
        let target = |uuid: &Uuid| self.warden_target(*uuid);
        let shooter = heard.projectile_owner.and_then(|uuid| {
            let at = match self.players.get(&uuid) {
                Some(player) => Vec3::new(player.pos[0], player.pos[1], player.pos[2]),
                None => self.entities.pos(self.entity_key(uuid)?)?,
            };
            let feet = Vec3::new(eyes.x, eyes.y - WARDEN_EYES, eyes.z);
            let near = target(&uuid) && at.distance_to_sqr(feet) < 900.0;
            Some((uuid, near.then_some(at)))
        });
        let [x, y, z] = block_of(heard.at).map(f64::from);
        let heard = ferrite_entity::warden::Heard {
            at: Vec3::new(x + 0.5, y, z + 0.5),
            source: heard.source.filter(target),
            shooter,
        };
        if let Some(state) = mob::state_mut(&mut self.entities, key) {
            state.warden.heard = Some(heard);
        }
    }

    fn show_vibration(&self, at: Vec3, target: VibrationTarget, ticks: i32) {
        let data = ParticleData::Vibration {
            target,
            arrival_ticks: ticks,
        };
        self.data_particles("minecraft:vibration", &data, at, 1, [0.0; 3], false);
    }

    /// The sculk part of the block entity tick.
    pub(super) fn tick_sculk(&mut self, ctx: &TickContext) {
        let Some(source) = ctx.source.as_deref() else {
            return;
        };
        self.refresh_block_entity_cache(source);
        self.sync_sculk(ctx, source);
        if self.ears.blocks.is_empty() {
            return;
        }
        self.step_on_sculk(ctx, source);
        let now = self.ears.clock;
        let ticking = |pos: Pos| self.ticking.block_ticking(chunk_of(pos));
        let mut due: Vec<Pos> = (self.ears.blocks.iter())
            .filter(|(pos, ear)| {
                (!ear.memory.hearing.is_idle() || !ear.memory.cursors.is_empty()) && ticking(**pos)
            })
            .map(|(pos, _)| *pos)
            .collect();
        due.sort_unstable();
        for pos in due {
            let Some(ear) = self.ears.blocks.get_mut(&pos) else {
                continue;
            };
            let kind = ear.kind;
            if kind == Kind::Catalyst {
                self.spread(ctx, source, pos);
                continue;
            }
            let progress = ear.memory.hearing.tick(now);
            if let Progress::Chosen { at, ticks, .. } = progress {
                let packed = ferrite_protocol::types::BlockPos::new(pos[0], pos[1], pos[2]).pack();
                self.show_vibration(at, VibrationTarget::Block(packed), ticks);
            }
            if progress.arrives() && self.surroundings_tick(chunk_of(pos)) {
                let ear = self.ears.blocks.get_mut(&pos);
                if let Some(heard) = ear.and_then(|ear| ear.memory.hearing.receive()) {
                    self.sculk_heard(ctx, source, pos, kind, &heard);
                }
            }
            if let Some(ear) = self.ears.blocks.get(&pos)
                && (ear.memory.hearing.current.is_some() || progress != Progress::Nothing)
            {
                sculk::save(source, kind, pos, &ear.memory);
            }
        }
    }

    /// `VibrationSystem.Ticker.areAdjacentChunksTicking`.
    fn surroundings_tick(&self, ChunkPos(x, z): ChunkPos) -> bool {
        (-1..=1).all(|dx| {
            (-1..=1).all(|dz| {
                let chunk = ChunkPos(x + dx, z + dz);
                self.held_chunks.contains_key(&chunk) && self.ticking.block_ticking(chunk)
            })
        })
    }

    /// Follows the sculk blocks that came and went.
    fn sync_sculk(&mut self, ctx: &TickContext, source: &AnvilChunkSource) {
        let gone: Vec<Pos> = (self.ears.blocks.iter())
            .filter(|(pos, ear)| {
                ear.busy && read(source, **pos).and_then(Kind::of) != Some(ear.kind)
            })
            .map(|(pos, _)| *pos)
            .collect();
        for pos in gone {
            let Some(ear) = self.ears.blocks.remove(&pos) else {
                continue;
            };
            if ear.kind == Kind::Shrieker {
                // `SculkShriekerBlockEntity.preRemoveSideEffects`.
                let can_summon = ear.memory.warning_level > 0;
                self.warden_responds(ctx, source, pos, ear.memory.warning_level, can_summon);
            } else {
                self.settle_redstone(ctx, source, &[pos, below(pos)]);
            }
        }
        let cache = &self.block_entity_cache;
        let rev = (cache.source_rev, cache.held_epoch);
        if self.ears.list_rev == rev {
            return;
        }
        self.ears.list_rev = rev;
        let listed: FxMap<Pos, Kind> = (cache.sculk_blocks.iter())
            .filter_map(|&pos| Some((pos, read(source, pos).and_then(Kind::of)?)))
            .collect();
        (self.ears.blocks).retain(|pos, ear| listed.get(pos) == Some(&ear.kind));
        for (pos, kind) in listed {
            if let Some((name, _)) = read(source, pos).and_then(ferrite_data::blocks::state) {
                sculk::ensure(source, pos, name);
            }
            self.ears.blocks.entry(pos).or_insert_with(|| Listener {
                kind,
                memory: sculk::load(source, kind, pos),
                busy: read(source, pos).is_some_and(is_busy),
            });
        }
    }

    /// `SculkSensorBlock.stepOn` and `SculkShriekerBlock.stepOn`.
    fn step_on_sculk(&mut self, ctx: &TickContext, source: &AnvilChunkSource) {
        let mut standing: Vec<(Pos, Source, Vec3)> = Vec::new();
        let mut stands = |at: Vec3, who: &dyn Fn() -> Source| {
            let pos = block_of(Vec3::new(at.x, at.y - 0.2, at.z));
            if (at.y - f64::from(pos[1]) - 0.5).abs() < 1.0e-3
                && self.ears.blocks.contains_key(&pos)
            {
                standing.push((pos, who(), at));
            }
        };
        for player in self.players.values_mut() {
            if player.look.pace.take_tread() && !player.survival.dead {
                let at = Vec3::new(player.pos[0], player.pos[1], player.pos[2]);
                stands(at, &|| player.event_source());
            }
        }
        for &key in self.entities.keys() {
            if let Some(at) = self.entities.pos(key)
                && let Some(data) = self.entities.data(key)
                && !data.mob.is_some_and(|mob| mob.kind == MobKind::Warden)
            {
                stands(at, &|| Source::of(data));
            }
        }
        let now = self.ears.clock;
        for (pos, who, at) in standing {
            let Some(state) = read(source, pos) else {
                continue;
            };
            match Kind::of(state) {
                Some(Kind::Shrieker) => {
                    if let Some(player) = self.player_behind(Some(who)) {
                        self.try_shriek(ctx, source, pos, player);
                    }
                }
                Some(Kind::Sensor | Kind::Calibrated)
                    if self.sensor_accepts(source, pos, state, Event::Step) =>
                {
                    let posted = Posted {
                        event: Event::Step,
                        at,
                        source: Some(who),
                        state: None,
                    };
                    if let Some(ear) = self.ears.blocks.get_mut(&pos) {
                        let vibration = vibration(&posted, block_sound_center(pos));
                        ear.memory.hearing.hear(vibration, now);
                    }
                }
                _ => {}
            }
        }
    }

    /// `onReceiveVibration` of the sculk blocks.
    fn sculk_heard(
        &mut self,
        ctx: &TickContext,
        source: &AnvilChunkSource,
        pos: Pos,
        kind: Kind,
        heard: &Vibration,
    ) {
        if kind == Kind::Shrieker {
            let who = heard.projectile_owner.or(heard.source);
            if let Some(player) = who.and_then(|uuid| self.player_of(uuid)) {
                self.try_shriek(ctx, source, pos, player);
            }
            return;
        }
        let Some(state) = read(source, pos).filter(|s| is(*s, "sculk_sensor_phase", "inactive"))
        else {
            return;
        };
        let frequency = heard.event.frequency();
        let distance = vibrations::blocks_between(block_of(heard.at), pos);
        let power = vibrations::strength(distance, kind.radius());
        if let Some(ear) = self.ears.blocks.get_mut(&pos) {
            ear.memory.last_frequency = frequency;
            ear.busy = true;
            sculk::save(source, kind, pos, &ear.memory);
        }
        // `SculkSensorBlock.activate`.
        let active = [
            ("sculk_sensor_phase", "active"),
            ("power", &*power.to_string()),
        ];
        if let Some(active) = with_props(state, &active) {
            self.place_blocks(ctx, &[(pos, active)]);
        }
        let ticks = if kind == Kind::Calibrated { 10 } else { 30 };
        self.block_ticks.schedule(pos, BlockTick::Sculk, ticks);
        self.settle_redstone(ctx, source, &[pos, below(pos)]);
        let who = heard.source.map(Source::new);
        let now = self.ears.clock;
        for direction in Direction::ALL {
            let (dx, dy, dz) = direction.step();
            let at = [pos[0] + dx, pos[1] + dy, pos[2] + dz];
            let Some(resonator) = read(source, at).filter(|&state| {
                ferrite_data::blocks::state(state).is_some_and(|(name, _)| {
                    ferrite_data::tags::contains("block", "minecraft:vibration_resonators", name)
                })
            }) else {
                continue;
            };
            let echo = Posted {
                event: Event::Resonate(frequency),
                at: block_sound_center(at),
                source: who,
                state: Some(resonator),
            };
            self.hear(source, &echo, now);
            self.play_sound_near_with_source(
                block_sound_center(at),
                "minecraft:block.amethyst_block.resonate",
                1.0,
                resonance_pitch(frequency),
                BLOCKS,
            );
        }
        let clicking = Posted {
            event: Event::TendrilsClicking,
            at: block_sound_center(pos),
            source: who,
            state: None,
        };
        self.hear(source, &clicking, now);
        if !is(state, "waterlogged", "true") {
            self.click(pos, "minecraft:block.sculk_sensor.clicking");
        }
    }

    fn click(&mut self, pos: Pos, sound: &str) {
        let pitch = self.rng.next_f32() * 0.2 + 0.8;
        self.play_sound_near_with_source(block_sound_center(pos), sound, 1.0, pitch, BLOCKS);
    }

    /// Lets gates and wires follow a change made after their part of the tick.
    fn settle_redstone(&mut self, ctx: &TickContext, source: &AnvilChunkSource, changed: &[Pos]) {
        let mut world = RegionFluidWorld::new(source, &self.held_chunks, &ctx.tracking)
            .with_signals(&ctx.signals)
            .with_ticking(&self.ticking)
            .with_plugins(self.natural.as_ref());
        self.redstone.settle(&mut world, changed);
    }

    /// `Block.tick` of the sculk blocks: what follows after the ticks they waited.
    pub(super) fn sculk_tick(
        &mut self,
        ctx: &TickContext,
        source: &AnvilChunkSource,
        pos: Pos,
        state: u16,
        changed: &mut Vec<Pos>,
    ) {
        let Some(kind) = Kind::of(state) else {
            return;
        };
        let next: &[(&str, &str)] = match kind {
            Kind::Catalyst if is(state, "bloom", "true") => &[("bloom", "false")],
            Kind::Shrieker if is(state, "shrieking", "true") => &[("shrieking", "false")],
            Kind::Sensor | Kind::Calibrated => match property(state, "sculk_sensor_phase") {
                Some("active") => &[("sculk_sensor_phase", "cooldown"), ("power", "0")],
                Some("cooldown") => &[("sculk_sensor_phase", "inactive")],
                _ => return,
            },
            _ => return,
        };
        if let Some(next) = with_props(state, next) {
            self.place_blocks(ctx, &[(pos, next)]);
            changed.push(pos);
        }
        let ear = self.ears.blocks.get_mut(&pos);
        let warning = ear.map_or(0, |ear| {
            ear.busy = false;
            ear.memory.warning_level
        });
        if kind == Kind::Shrieker {
            let can_summon = is(state, "can_summon", "true");
            self.warden_responds(ctx, source, pos, warning, can_summon);
        } else if is(state, "sculk_sensor_phase", "active") {
            self.block_ticks.schedule(pos, BlockTick::Sculk, 10);
            changed.push(below(pos));
        } else if is(state, "sculk_sensor_phase", "cooldown") && !is(state, "waterlogged", "true") {
            self.click(pos, "minecraft:block.sculk_sensor.clicking_stop");
        }
    }

    /// `SculkSensorBlock.onPlace`: one that was not set off by anything has no power.
    pub(super) fn sculk_placed(&mut self, source: &AnvilChunkSource, pos: Pos, state: u16) {
        if Kind::of(state).is_some_and(Kind::is_sensor)
            && !is(state, "power", "0")
            && !self.block_ticks.waits(pos, BlockTick::Sculk)
            && let Some(state) = with_props(state, &[("power", "0")])
        {
            let _ = source.set_block(pos[0], pos[1], pos[2], state.into());
        }
    }

    /// `SculkShriekerBlockEntity.canRespond` without the block's own part.
    fn wardens_may_come(&self, ctx: &TickContext) -> bool {
        let peaceful = lock_game_state(&ctx.state, ctx.profiler.as_deref()).difficulty == 0;
        let rules = ctx.rules.lock().unwrap_or_else(|e| e.into_inner());
        !peaceful && super::SurvivalRules::from(&rules).spawn_wardens
    }

    /// `SculkShriekerBlockEntity.tryShriek`.
    fn try_shriek(&mut self, ctx: &TickContext, source: &AnvilChunkSource, pos: Pos, player: Uuid) {
        let Some(state) = read(source, pos).filter(|state| is(*state, "shrieking", "false")) else {
            return;
        };
        let responds = is(state, "can_summon", "true") && self.wardens_may_come(ctx);
        let warning = if responds {
            self.warn(pos, player)
        } else {
            None
        };
        if let Some(ear) = self.ears.blocks.get_mut(&pos) {
            ear.memory.warning_level = warning.unwrap_or(0);
            ear.busy |= warning.is_some() || !responds;
            sculk::save(source, Kind::Shrieker, pos, &ear.memory);
        }
        if responds && warning.is_none() {
            return;
        }
        if let Some(shrieking) = with_props(state, &[("shrieking", "true")]) {
            self.place_blocks(ctx, &[(pos, shrieking)]);
        }
        self.block_ticks.schedule(pos, BlockTick::Sculk, 90);
        self.sculk_event(ctx, 3007, pos, 0);
        let shriek = Posted {
            event: Event::Shriek,
            at: block_sound_center(pos),
            source: Some(Source::new(player)),
            state: None,
        };
        self.hear(source, &shriek, self.ears.clock);
    }

    fn sculk_event(&self, ctx: &TickContext, event: i32, at: Pos, data: i32) {
        let _ = ctx.signals.send(Signal::LevelEvent {
            dimension: ctx.dimension,
            event,
            at,
            data,
            global: false,
        });
    }

    /// `WardenSpawnTracker.tryWarn`: everyone near shares the highest warning, one higher.
    fn warn(&mut self, pos: Pos, trigger: Uuid) -> Option<u8> {
        let center = block_sound_center(pos);
        let area = AABB::new(
            center.x - 24.0,
            center.y - 24.0,
            center.z - 24.0,
            center.x + 24.0,
            center.y + 24.0,
            center.z + 24.0,
        );
        let warden_near = (self.entities.query_vec(area).into_iter()).any(|key| {
            mob::state(&self.entities, key).is_some_and(|mob| mob.kind == MobKind::Warden)
        });
        if warden_near {
            return None;
        }
        let mut warned: Vec<_> = (self.players.values_mut())
            .filter(|player| {
                let at = Vec3::new(player.pos[0], player.pos[1], player.pos[2]);
                let near = player.gamemode != 3
                    && !player.survival.dead
                    && at.distance_to_sqr(center) < 256.0;
                near || player.uuid == trigger
            })
            .map(|player| &mut player.survival)
            .collect();
        if warned.iter().any(|player| player.shrieker_cooldown > 0) {
            return None;
        }
        let highest = warned.iter().map(|player| player.shrieker_warning).max()?;
        let level = (highest + 1).min(MAX_WARNING);
        for player in &mut warned {
            player.shrieker_warning = level;
            player.shrieker_cooldown = 200;
            player.since_warning = 0;
        }
        Some(level)
    }

    /// `SculkShriekerBlockEntity.tryRespond`.
    fn warden_responds(
        &mut self,
        ctx: &TickContext,
        source: &AnvilChunkSource,
        pos: Pos,
        warning: u8,
        can_summon: bool,
    ) {
        if warning == 0 || !can_summon || !self.wardens_may_come(ctx) {
            return;
        }
        if warning < MAX_WARNING || !self.summon_warden(ctx, source, pos) {
            let sound = match warning {
                1 => "minecraft:entity.warden.nearby_close",
                2 => "minecraft:entity.warden.nearby_closer",
                3 => "minecraft:entity.warden.nearby_closest",
                _ => "minecraft:entity.warden.listening_angry",
            };
            let [x, y, z] = pos.map(|axis| f64::from(axis + self.rng.next_int(21) - 10));
            self.play_sound_near_with_source(Vec3::new(x, y, z), sound, 5.0, 1.0, HOSTILE);
        }
        // `Warden.applyDarknessAround`.
        let center = block_sound_center(pos);
        let darkness = ferrite_entity::effect::Effect::Darkness;
        for player in self.players.values_mut() {
            let at = Vec3::new(player.pos[0], player.pos[1], player.pos[2]);
            let wears_off = (player.effects.get(darkness))
                .is_none_or(|now| !now.is_infinite() && now.duration < 200);
            if matches!(player.gamemode, 0 | 2)
                && !player.survival.dead
                && at.distance_to_sqr(center) < 1600.0
                && wears_off
            {
                player.apply_effect(ferrite_entity::effect::MobEffectInstance {
                    visible: false,
                    show_icon: false,
                    ..ferrite_entity::effect::MobEffectInstance::new(darkness.id(), 260, 0)
                });
            }
        }
    }

    /// `SpawnUtil.trySpawnMob` for a warden, on top of a collider.
    fn summon_warden(&mut self, ctx: &TickContext, source: &AnvilChunkSource, pos: Pos) -> bool {
        let border = lock_game_state(&ctx.state, ctx.profiler.as_deref())
            .borders
            .of(source.dimension())
            .clone();
        let shape = |at: Pos| read(source, at).map(ferrite_data::block_props::collision_shape);
        for _ in 0..20 {
            let x = pos[0] + self.rng.next_int(11) - 5;
            let z = pos[2] + self.rng.next_int(11) - 5;
            if !border.contains(x.into(), z.into()) {
                continue;
            }
            let ground = (pos[1] - 7..pos[1] + 6).rev().find(|&y| {
                shape([x, y + 1, z]).is_some_and(|above| above.is_empty())
                    && read(source, [x, y, z]).is_some_and(|state| {
                        crate::game::neighbors::full_face(state, Direction::Up)
                    })
            });
            let Some(ground) = ground else {
                continue;
            };
            let at = Vec3::new(
                f64::from(x) + 0.5,
                f64::from(ground + 1),
                f64::from(z) + 0.5,
            );
            let record = mob::new_mob(MobKind::Warden, at, &mut self.rng);
            let (half, height) = (record.data.width / 2.0, record.data.height);
            let body = AABB::new(
                at.x - half,
                at.y,
                at.z - half,
                at.x + half,
                at.y + height,
                at.z + half,
            );
            if !self.warden_fits(source, body) {
                continue;
            }
            let warden = self.entities.insert(record);
            // `Warden.finalizeSpawn` with `TRIGGERED`.
            ferrite_entity::warden::emerge(&mut self.entities, warden);
            let sound = "minecraft:entity.warden.agitated";
            self.play_sound_near_with_source(at, sound, 5.0, 1.0, HOSTILE);
            return true;
        }
        false
    }

    /// `Warden.checkSpawnObstruction`.
    fn warden_fits(&self, source: &AnvilChunkSource, body: AABB) -> bool {
        struct Blocks<'a>(&'a AnvilChunkSource);
        impl ferrite_entity::physics::BlockGetter for Blocks<'_> {
            fn block_state(&self, x: i32, y: i32, z: i32) -> Option<u16> {
                read(self.0, [x, y, z])
            }
        }
        let cells = |min: f64, max: f64| min.floor() as i32..max.ceil() as i32;
        let wet = cells(body.min.x, body.max.x).any(|x| {
            cells(body.min.y, body.max.y).any(|y| {
                cells(body.min.z, body.max.z).any(|z| {
                    read(source, [x, y, z])
                        .is_some_and(|s| ferrite_data::block_props::get(s).fluid.is_some())
                })
            })
        });
        !wet && ferrite_entity::physics::no_collision(&Blocks(source), body)
    }

    /// `SculkCatalystBlockEntity.CatalystListener` for something that dies at `at`: the nearest
    /// catalyst takes its experience. Tells whether one did.
    pub(super) fn feed_catalyst(&mut self, ctx: &TickContext, at: Vec3, experience: i32) -> bool {
        let Some(source) = ctx.source.as_deref() else {
            return false;
        };
        let from = block_of(at);
        let nearest = (self.ears.blocks.iter())
            .filter(|(pos, ear)| {
                ear.kind == Kind::Catalyst
                    && within(from, **pos, ear.kind.radius())
                    && read(source, **pos).and_then(Kind::of) == Some(Kind::Catalyst)
            })
            .map(|(pos, _)| *pos)
            .min_by(|a, b| {
                let away = |pos: &Pos| block_sound_center(*pos).distance_to_sqr(at);
                away(a).total_cmp(&away(b)).then(a.cmp(b))
            });
        let Some(pos) = nearest else {
            return false;
        };
        if let Some(ear) = self.ears.blocks.get_mut(&pos)
            && experience > 0
        {
            let start = block_of(Vec3::new(at.x, at.y + 0.5, at.z));
            ear.memory.add_cursors(start, experience);
            sculk::save(source, Kind::Catalyst, pos, &ear.memory);
        }
        // `bloom`.
        if let Some(blooming) = read(source, pos).and_then(|s| with_props(s, &[("bloom", "true")]))
        {
            self.place_blocks(ctx, &[(pos, blooming)]);
        }
        self.block_ticks.schedule(pos, BlockTick::Sculk, 8);
        let center = block_sound_center(pos);
        self.data_particles(
            "minecraft:sculk_soul",
            &ParticleData::None,
            Vec3::new(center.x, center.y + 0.65, center.z),
            2,
            [0.2, 0.0, 0.2],
            false,
        );
        let pitch = 0.6 + self.rng.next_f32() * 0.4;
        let sound = "minecraft:block.sculk_catalyst.bloom";
        self.play_sound_late(center, sound, 2.0, pitch, BLOCKS);
        true
    }

    /// `SculkSpreader.updateCursors`.
    fn spread(&mut self, ctx: &TickContext, source: &AnvilChunkSource, origin: Pos) {
        let Some(ear) = self.ears.blocks.get_mut(&origin) else {
            return;
        };
        let cursors = std::mem::take(&mut ear.memory.cursors);
        let mut world = Spreading {
            world: RegionFluidWorld::new(source, &self.held_chunks, &ctx.tracking)
                .with_signals(&ctx.signals),
            changed: Vec::new(),
            sounds: Vec::new(),
        };
        let mut events: Vec<(Pos, i32)> = Vec::new();
        let mut kept: Vec<SculkCursor> = Vec::new();
        // The cursor others at the same place merge with, and the charge there.
        let mut places: Vec<(Pos, usize, i32)> = Vec::new();
        for mut cursor in cursors {
            if (0..3).any(|i| cursor.pos[i].abs_diff(origin[i]) > 1024) {
                continue;
            }
            if self.ticking.block_ticking(chunk_of(cursor.pos)) {
                sculk_spread::update_cursor(&mut world, &mut cursor, origin, &mut self.rng, true);
            }
            if cursor.charge <= 0 {
                events.push((cursor.pos, 0));
                continue;
            }
            let Some(place) = places.iter_mut().find(|place| place.0 == cursor.pos) else {
                places.push((cursor.pos, kept.len(), cursor.charge));
                kept.push(cursor);
                continue;
            };
            place.2 += cursor.charge;
            let existing = &mut kept[place.1];
            if cursor.charge + existing.charge <= sculk::MAX_CHARGE {
                existing.charge += cursor.charge;
                existing.update_delay = existing.update_delay.min(cursor.update_delay);
            } else {
                if cursor.charge < existing.charge {
                    place.1 = kept.len();
                }
                kept.push(cursor);
            }
        }
        for (pos, cursor, charge) in places {
            if let Some(faces) = &kept[cursor].facings {
                let particles = (f64::from(charge).ln_1p() / f64::from(2.3f32)) as i32 + 1;
                let packed: i32 = faces.iter().map(|&face| 1 << face).sum();
                events.push((pos, (particles << 6) + packed));
            }
        }
        let Spreading {
            changed, sounds, ..
        } = world;
        if let Some(ear) = self.ears.blocks.get_mut(&origin) {
            ear.memory.cursors = kept;
            sculk::save(source, Kind::Catalyst, origin, &ear.memory);
        }
        for pos in changed {
            self.updates.block_changed(pos);
        }
        for (pos, name) in sounds {
            self.play_sound_near_with_source(block_sound_center(pos), &name, 1.0, 1.0, BLOCKS);
        }
        for (pos, data) in events {
            self.sculk_event(ctx, 3006, pos, data);
        }
    }

    /// Generated sculk has no block entities yet; it gets them when its chunk arrives.
    pub(super) fn wake_sculk(source: &AnvilChunkSource, ChunkPos(cx, cz): ChunkPos) {
        let found = source.with_loaded_chunk(cx, cz, |chunk| {
            let listens = |state: u32| u16::try_from(state).ok().is_some_and(is_sculk_block);
            let mut found = Vec::new();
            for (index, section) in chunk.sections().iter().enumerate() {
                let blocks = section.blocks();
                let palette = blocks.palette();
                if section.block_count() == 0
                    || !palette.is_empty() && !palette.iter().any(|&state| listens(state))
                {
                    continue;
                }
                let low = source.dimension().min_y() + index as i32 * 16;
                for cell in 0..4096 {
                    if let Some(state) = blocks.get(cell).filter(|&state| listens(state)) {
                        let (x, y, z) = (cell & 15, cell >> 8, cell >> 4 & 15);
                        let local = (x as u8, low + y as i32, z as u8);
                        if !chunk.block_entities.contains_key(&local) {
                            found.push(([x as i32, local.1, z as i32], state as u16));
                        }
                    }
                }
            }
            found
        });
        for ([x, y, z], state) in found.unwrap_or_default() {
            if let Some((name, _)) = ferrite_data::blocks::state(state) {
                sculk::ensure(source, [cx * 16 + x, y, cz * 16 + z], name);
            }
        }
    }
}

fn is_sculk_block(state: u16) -> bool {
    static STATES: std::sync::OnceLock<Vec<std::ops::RangeInclusive<u16>>> =
        std::sync::OnceLock::new();
    let ranges = STATES.get_or_init(|| {
        [
            sculk::SENSOR,
            sculk::CALIBRATED_SENSOR,
            sculk::SHRIEKER,
            sculk::CATALYST,
        ]
        .into_iter()
        .filter_map(|name| {
            let mut states = (0..ferrite_data::blocks::STATE_COUNT as u16)
                .filter(|&s| ferrite_data::blocks::state(s).is_some_and(|(n, _)| n == name));
            let first = states.next()?;
            Some(first..=states.next_back().unwrap_or(first))
        })
        .collect()
    });
    ranges.iter().any(|range| range.contains(&state))
}

/// `Warden.getEyeHeight`: 85% of its height.
const WARDEN_EYES: f64 = 2.465;

fn within(a: Pos, b: Pos, radius: i32) -> bool {
    let squared: i64 = (0..3).map(|i| i64::from(a[i] - b[i]).pow(2)).sum();
    squared <= i64::from(radius * radius)
}

fn vibration(posted: &Posted, target: Vec3) -> Vibration {
    Vibration {
        event: posted.event,
        distance: posted.at.distance_to_sqr(target).sqrt() as f32,
        at: posted.at,
        source: posted.source.map(|source| source.uuid),
        projectile_owner: posted.source.and_then(|source| source.shooter),
    }
}

/// `SculkSensorBlock.RESONANCE_PITCH_BEND`.
fn resonance_pitch(frequency: u8) -> f32 {
    const TONES: [i32; 16] = [0, 0, 2, 4, 6, 7, 9, 10, 12, 14, 15, 18, 19, 21, 22, 24];
    let tone = TONES[usize::from(frequency.min(15))];
    2.0f64.powf(f64::from(tone - 12) / 12.0) as f32
}
