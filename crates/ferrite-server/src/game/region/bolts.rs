//! Lightning: where a storm strikes and what a bolt does to blocks and players
//! (vanilla 26.3 `ServerLevel.tickThunder`, `LightningBolt.tick`).
use super::{DamageKind, Region, TickBlocks, TickContext, lock_game_state, look};
use crate::game::{
    blocks::{as_block, scraped, with_props},
    commands::Weather,
    enchant_table::VanillaEnchantTable,
    recipe_unlock::{PlainEvent, push_plain},
};
use ferrite_entity::{
    EntityKey, EntityRecord, EquipmentSlot, Flags,
    lightning::{self, Flash},
    mob::{self, MobKind},
    spawn,
};
use ferrite_inventory::EnchantTable;
use ferrite_item::ItemStack;
use ferrite_math::Vec3;
use ferrite_region::ChunkPos;
use ferrite_world::HeightmapKind;
use uuid::Uuid;

type Pos = [i32; 3];

/// How far a rod draws lightning (`ServerLevel.findLightningRod`).
const ROD_REACH: i32 = 128;

/// `SkeletonHorse.TRAP_MAX_LIFE`
const TRAP_TICKS: u32 = 18_000;

fn make_visual(bolt: &mut EntityRecord) {
    if let Some(bolt) = &mut bolt.data.bolt {
        bolt.visual_only = true;
    }
}

fn short_name(state: u16) -> Option<&'static str> {
    let (name, _) = ferrite_data::blocks::state(state)?;
    Some(name.strip_prefix("minecraft:").unwrap_or(name))
}

fn is_rod(state: u16) -> bool {
    short_name(state).is_some_and(|name| name.ends_with("lightning_rod"))
}

impl Region {
    fn thunders(ctx: &TickContext) -> bool {
        ctx.dimension.has_weather()
            && lock_game_state(&ctx.state, ctx.profiler.as_deref()).weather == Weather::Thunder
    }

    fn block_at(ctx: &TickContext, [x, y, z]: Pos) -> Option<u16> {
        let state = ctx.source.as_deref()?.block(x, y, z)?;
        u16::try_from(state).ok()
    }

    /// Channeling (`data/minecraft/enchantment/channeling.json`): a trident that hits a mob under
    /// the open sky of a thunderstorm calls a bolt on it.
    pub(super) fn strike_channeled(&mut self, ctx: &TickContext) {
        let hits = std::mem::take(
            &mut *(ferrite_entity::arrow::CHANNELED.lock()).unwrap_or_else(|e| e.into_inner()),
        );
        if hits.is_empty() || !Self::thunders(ctx) {
            return;
        }
        for (at, thrower) in hits {
            let [x, y, z] = [at.x, at.y, at.z].map(|axis| axis.floor() as i32);
            let open = (ctx.source.as_deref())
                .and_then(|source| source.sky_and_block(x, y, z))
                .is_none_or(|(sky, _)| sky == 15);
            if !open {
                continue;
            }
            let mut record = lightning::new_lightning(at);
            if let Some(bolt) = &mut record.data.bolt {
                bolt.cause = thrower;
            }
            self.entities.insert(record);
            // SoundSource.NEUTRAL
            self.play_sound_near_with_source(at, "minecraft:item.trident.thunder", 5.0, 1.0, 6);
        }
    }

    /// `ServerLevel.tickThunder`: every ticking chunk has one chance in 100,000 a tick.
    pub(super) fn tick_weather_lightning(&mut self, ctx: &TickContext) {
        if !Self::thunders(ctx) {
            return;
        }
        let Some(source) = ctx.source.as_deref() else {
            return;
        };
        let blocks = TickBlocks {
            source: Some(source),
            seen: Default::default(),
        };
        let chunks: Vec<ChunkPos> = (self.held_chunks.keys().copied())
            .filter(|chunk| self.ticking.block_ticking(*chunk))
            .collect();
        for ChunkPos(x, z) in chunks {
            if self.rng.next_int(100_000) != 0 {
                continue;
            }
            let x = x * 16 + self.rng.next_int(16);
            let z = z * 16 + self.rng.next_int(16);
            let Some([x, y, z]) = self.lightning_target(ctx, x, z) else {
                continue;
            };
            if ferrite_entity::physics::BlockGetter::rain_at(&blocks, x, y, z) == Some(true) {
                let at = Vec3::new(f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5);
                let mut bolt = lightning::new_lightning(at);
                if self.rolls_trap(ctx, [x, y, z]) {
                    let corner = Vec3::new(f64::from(x), f64::from(y), f64::from(z));
                    let mut horse = mob::new_mob(MobKind::SkeletonHorse, corner, &mut self.rng);
                    if let Some(state) = horse.data.mob.as_mut() {
                        state.lifetime = 1;
                    }
                    self.entities.insert(horse);
                    make_visual(&mut bolt);
                }
                self.entities.insert(bolt);
            }
        }
    }

    /// Local and special difficulty at `at` (`Level.getCurrentDifficultyAt`).
    fn difficulty_near(&self, at: Vec3) -> (f64, f32) {
        let (base, time, day) = self.summon_env.unwrap_or_default();
        let chunk = ChunkPos(at.x.floor() as i32 >> 4, at.z.floor() as i32 >> 4);
        let inhabited = self.inhabited.get(&chunk).copied().unwrap_or(0);
        let moon = crate::game::variants::moon_brightness(day);
        (
            spawn::LocalDifficulty::new(base, time, inhabited, moon).value(),
            spawn::special_multiplier(base, time, inhabited, moon as f32),
        )
    }

    /// Whether the bolt about to fall at `at` brings a skeleton horse trap instead.
    fn rolls_trap(&mut self, ctx: &TickContext, at: Pos) -> bool {
        let spawns = (ctx.rules.lock().unwrap_or_else(|e| e.into_inner()))
            .get_bool("spawn_mobs")
            .unwrap_or(true);
        let (difficulty, _) = self.difficulty_near(Vec3::new(at[0].into(), 0.0, at[2].into()));
        spawns
            && self.rng.next_f64() < difficulty * 0.01
            && !Self::block_at(ctx, [at[0], at[1] - 1, at[2]]).is_some_and(is_rod)
    }

    /// `SkeletonHorse.aiStep` and `SkeletonTrapGoal`: a trap waits 15 minutes for a player
    /// within 10 blocks, then turns into four horsemen.
    pub(super) fn tick_skeleton_traps(&mut self) {
        let traps: Vec<_> = (self.entities.keys().iter().copied())
            .filter(|&key| {
                mob::state(&self.entities, key).is_some_and(|state| {
                    state.kind == MobKind::SkeletonHorse && state.lifetime > 0 && !state.is_dead()
                })
            })
            .collect();
        for key in traps {
            let Some(at) = self.entities.pos(key) else {
                continue;
            };
            let Some(state) = mob::state_mut(&mut self.entities, key) else {
                continue;
            };
            if !state.persistent {
                state.lifetime += 1;
                if state.lifetime > TRAP_TICKS + 1 {
                    if let Some(flags) = self.entities.flags_mut(key) {
                        flags.set(Flags::REMOVED, true);
                    }
                    continue;
                }
            }
            let near = self.players.values().any(|p| {
                let to = Vec3::new(p.pos[0], p.pos[1], p.pos[2]) - at;
                !p.survival.dead && p.gamemode != 3 && to.length() < 10.0
            });
            if near {
                self.spring_trap(key, at);
            }
        }
    }

    fn spring_trap(&mut self, key: EntityKey, at: Vec3) {
        let (_, special) = self.difficulty_near(at);
        let mut bolt = lightning::new_lightning(at);
        make_visual(&mut bolt);
        self.entities.insert(bolt);
        if let Some(state) = mob::state_mut(&mut self.entities, key) {
            state.lifetime = 0;
            state.age = 0;
            // Tame, but nobody's.
            state.owner = Some(Uuid::nil());
        }
        if let Some(data) = self.entities.data_mut(key) {
            mob::sync_state_metadata(data);
            let horse = data.uuid;
            self.seat_horseman(horse, at, special);
        }
        if let Some(state) = mob::state_mut(&mut self.entities, key) {
            state.has_rider = true;
        }
        for _ in 0..3 {
            let mut horse = mob::new_mob(MobKind::SkeletonHorse, at, &mut self.rng);
            if let Some(state) = horse.data.mob.as_mut() {
                state.persistent = true;
                state.age = 0;
                state.owner = Some(Uuid::nil());
                state.has_rider = true;
            }
            mob::sync_state_metadata(&mut horse.data);
            horse.vel.x += self.rng.triangle(0.0, 1.1485);
            horse.vel.z += self.rng.triangle(0.0, 1.1485);
            let uuid = horse.data.uuid;
            self.entities.insert(horse);
            self.seat_horseman(uuid, at, special);
        }
    }

    /// `SkeletonTrapGoal.createSkeleton`: an enchanted bow and helmet, on `horse`.
    fn seat_horseman(&mut self, horse: Uuid, at: Vec3, special: f32) {
        let mut skeleton = mob::new_mob(MobKind::Skeleton, at, &mut self.rng);
        if let Some(state) = skeleton.data.mob.as_mut() {
            state.persistent = true;
        }
        for (slot, item) in [
            (EquipmentSlot::MainHand, "minecraft:bow"),
            (EquipmentSlot::Head, "minecraft:iron_helmet"),
        ] {
            let worn = skeleton.data.equipment.get(slot).cloned();
            let Some(mut stack) = worn.or_else(|| ItemStack::from_name(item)) else {
                continue;
            };
            // `mob_spawn_equipment`: 5 to 5 + 17 times the special multiplier.
            let cost = 5 + self.rng.next_int((special * 17.0) as i32 + 1);
            let seed = self.rng.next_u64() as i32;
            let mut enchantments = ferrite_item::Enchantments::default();
            for (name, level) in VanillaEnchantTable.enchantments(&stack, 0, cost, seed) {
                enchantments.set(&name, level);
            }
            let component = ferrite_item::Component::Enchantments(enchantments);
            let id = ferrite_item::component_ids::ENCHANTMENTS;
            stack.components.insert(id, component);
            mob::set_equipment_stack_on_data(&mut skeleton.data, slot, Some(stack));
        }
        let rider = skeleton.data.uuid;
        self.entities.insert(skeleton);
        let _ = crate::game::ride::mount_in(rider, horse, false, Some("minecraft:skeleton_horse"));
    }

    /// `ServerLevel.findLightningTargetAround`: the nearest rod that tops its column, else
    /// something alive near the column, else the ground.
    fn lightning_target(&mut self, ctx: &TickContext, x: i32, z: i32) -> Option<Pos> {
        let source = ctx.source.as_deref()?;
        let top = |x, z, kind| Some(source.heightmap_y(x, z, kind)? + 1);
        let ground = top(x, z, HeightmapKind::MotionBlocking)?;
        let mut rod: Option<(i64, Pos)> = None;
        for dx in -ROD_REACH..=ROD_REACH {
            for dz in -ROD_REACH..=ROD_REACH {
                if dx * dx + dz * dz > ROD_REACH * ROD_REACH {
                    continue;
                }
                let (rx, rz) = (x + dx, z + dz);
                let Some(above) = top(rx, rz, HeightmapKind::WorldSurface) else {
                    continue;
                };
                if !Self::block_at(ctx, [rx, above - 1, rz]).is_some_and(is_rod) {
                    continue;
                }
                let dy = above - 1 - ground;
                let far = [dx, dy, dz]
                    .map(|d| i64::from(d) * i64::from(d))
                    .iter()
                    .sum();
                if far <= i64::from(ROD_REACH * ROD_REACH) && rod.is_none_or(|(near, _)| far < near)
                {
                    rod = Some((far, [rx, above, rz]));
                }
            }
        }
        if let Some((_, at)) = rod {
            return Some(at);
        }
        let near = |at: Vec3| {
            (at.x - f64::from(x) - 0.5).abs() < 3.8
                && (at.z - f64::from(z) - 0.5).abs() < 3.8
                && at.y > f64::from(ground) - 3.0
        };
        let cell = |at: Vec3| [at.x, at.y, at.z].map(|axis| axis.floor() as i32);
        let under_sky = |[x, y, z]: &Pos| {
            source
                .sky_and_block(*x, *y, *z)
                .is_some_and(|(sky, _)| sky == 15)
        };
        let mobs = self.entities.keys().iter().filter_map(|&key| {
            let state = mob::state(&self.entities, key)?;
            self.entities.pos(key).filter(|_| !state.is_dead())
        });
        let players = (self.players.values())
            .filter(|p| !p.survival.dead && p.gamemode != 3)
            .map(|p| Vec3::new(p.pos[0], p.pos[1], p.pos[2]));
        let targets: Vec<Pos> = (mobs.chain(players))
            .filter(|at| near(*at))
            .map(cell)
            .filter(under_sky)
            .collect();
        if targets.is_empty() {
            return Some([x, ground, z]);
        }
        Some(targets[self.rng.next_int(targets.len() as i32) as usize])
    }

    /// Ticks every bolt and applies what it does.
    pub(super) fn tick_bolts(&mut self, ctx: &TickContext) {
        let flashes = lightning::tick_lightning(&mut self.entities, &mut self.rng);
        if flashes.is_empty() {
            return;
        }
        let difficulty = lock_game_state(&ctx.state, ctx.profiler.as_deref()).difficulty;
        for flash in flashes {
            let cell = [flash.pos.x, flash.pos.y, flash.pos.z].map(|axis| axis.floor() as i32);
            if flash.lands || flash.relights {
                let fires = flash.lands && difficulty >= 2 && !flash.visual_only;
                let around = if fires { 4 } else { 0 };
                if around > 0 || flash.relights {
                    self.spread_bolt_fire(ctx, &flash, cell, around);
                }
            }
            if flash.lands {
                let y = (flash.pos.y - 1.0e-6).floor() as i32;
                let under = [cell[0], y, cell[2]];
                self.power_rod(ctx, under);
                self.clean_copper(ctx, under);
            }
            if flash.strikes {
                self.shock_all(ctx, &flash, difficulty == 0);
            }
            if let Some(fires) = flash.gone {
                self.note_lightning(flash.pos, fires);
            }
        }
    }

    /// `LightningBolt.spawnFire`
    fn spread_bolt_fire(&mut self, ctx: &TickContext, flash: &Flash, at: Pos, around: i32) {
        let mut lit = 0;
        for index in 0..=around {
            let mut spot = at;
            if index > 0 {
                for axis in &mut spot {
                    *axis += self.rng.next_int(3) - 1;
                }
            }
            lit += i32::from(self.ignite_block_by(spot, "LIGHTNING", ctx));
        }
        if let Some(bolt) = (self.entities.data_mut(flash.key)).and_then(|data| data.bolt.as_mut())
        {
            bolt.blocks_set_on_fire += lit;
        }
    }

    /// `LightningRodBlock.onLightningStrike`; the redstone tick lets go of it 8 ticks later.
    fn power_rod(&mut self, ctx: &TickContext, at: Pos) {
        let Some(state) = Self::block_at(ctx, at).filter(|state| is_rod(*state)) else {
            return;
        };
        let axis = match crate::game::blocks::property(state, "facing") {
            Some("up" | "down") => 1,
            Some("north" | "south") => 2,
            _ => 0,
        };
        if let Some(on) = with_props(state, &[("powered", "true")]) {
            self.place_blocks(ctx, &[(at, on)]);
            // Redstone hears of it with the next updates.
            self.command_changes.push(at);
        }
        self.chunk_level_event(ctx, 3002, at, axis);
    }

    /// `LightningBolt.clearCopperOnLightningStrike`: the struck copper is as new, and some of
    /// what is around loses a stage.
    fn clean_copper(&mut self, ctx: &TickContext, at: Pos) {
        let Some(state) = Self::block_at(ctx, at) else {
            return;
        };
        let Some(name) = short_name(state) else {
            return;
        };
        let waxed = name.starts_with("waxed_");
        if !waxed && !weathers(name) {
            return;
        }
        if !waxed {
            let (mut first, mut now) = (state, name.to_owned());
            while let Some(previous) = scraped(&now) {
                let Some(next) = as_block(first, &previous) else {
                    break;
                };
                (first, now) = (next, previous);
            }
            if first != state {
                self.place_blocks(ctx, &[(at, first)]);
            }
        }
        for _ in 0..self.rng.next_int(3) + 3 {
            let mut walk = at;
            for _ in 0..self.rng.next_int(8) + 1 {
                let step = (0..10).find_map(|_| {
                    let spot = walk.map(|axis| axis + self.rng.next_int(3) - 1);
                    let state = Self::block_at(ctx, spot)?;
                    let name = short_name(state).filter(|name| weathers(name))?;
                    Some((spot, state, name))
                });
                let Some((spot, state, name)) = step else {
                    break;
                };
                if let Some(previous) = scraped(name).and_then(|to| as_block(state, &to)) {
                    self.place_blocks(ctx, &[(spot, previous)]);
                }
                self.chunk_level_event(ctx, 3002, spot, -1);
                walk = spot;
            }
        }
    }

    /// `Entity.thunderHit` for all within reach.
    fn shock_all(&mut self, ctx: &TickContext, flash: &Flash, peaceful: bool) {
        let area = lightning::reach(flash.pos);
        let mut victims: Vec<String> = lightning::shock(
            &mut self.entities,
            flash.pos,
            flash.lands,
            peaceful,
            &mut self.rng,
        )
        .into_iter()
        .map(str::to_owned)
        .collect();
        for key in self.entities.query_vec(area) {
            if ferrite_entity::dragon::is_crystal(&self.entities, key) {
                self.blow_crystal(ctx, key);
                continue;
            }
            let vehicle = (self.entities.data(key)).is_some_and(ferrite_entity::arrow::is_vehicle);
            let gone = (self.entities.flags(key)).is_none_or(|flags| flags.has(Flags::REMOVED));
            if vehicle && !gone {
                self.hurt_vehicle(ctx, key, lightning::STRIKE_DAMAGE, false, false, None);
            }
        }
        let struck: Vec<Uuid> = (self.player_boxes().into_iter())
            .filter(|(_, body)| body.intersects(area))
            .map(|(uuid, _)| uuid)
            .collect();
        for uuid in struck {
            let Some(p) = self.players.get_mut(&uuid) else {
                continue;
            };
            if p.survival.dead {
                continue;
            }
            victims.push("minecraft:player".to_owned());
            let message =
                Self::named_death_message(&p.name, "minecraft:lightning_bolt", None, None);
            p.look.hit = Some(look::Hit {
                kind: Some("lightning_bolt"),
                ..Default::default()
            });
            p.hurt_with_message(DamageKind::Mob, lightning::STRIKE_DAMAGE, message);
        }
        if let Some(cause) = flash.cause {
            let event = PlainEvent {
                trigger: "minecraft:channeled_lightning",
                victims,
                ..Default::default()
            };
            push_plain(cause, event);
        }
    }

    /// `EndCrystal.hurtServer`
    fn blow_crystal(&mut self, ctx: &TickContext, key: ferrite_entity::EntityKey) {
        let (Some(at), Some(flags)) = (self.entities.pos(key), self.entities.flags_mut(key)) else {
            return;
        };
        if flags.has(Flags::REMOVED) {
            return;
        }
        flags.set(Flags::REMOVED, true);
        self.exploding = self.entities.data(key).map(|data| data.uuid);
        self.explode_by([at.x, at.y, at.z], 6.0, true, None, ctx);
    }

    fn chunk_level_event(&self, ctx: &TickContext, event: i32, at: Pos, data: i32) {
        let Some(world) = ctx.source.as_deref().map(|source| source.world_id()) else {
            return;
        };
        let update = super::packet(&super::LevelEvent {
            event,
            location: ferrite_protocol::types::BlockPos::new(at[0], at[1], at[2]).pack(),
            data,
            global: false,
        });
        let chunk = (at[0].div_euclid(16), at[2].div_euclid(16));
        let tracking = ctx.tracking.lock().unwrap_or_else(|e| e.into_inner());
        super::broadcast_tracked_chunk(&tracking, world, chunk, &update);
    }
}

/// `WeatheringCopper`: unwaxed copper of any stage.
fn weathers(name: &str) -> bool {
    if name.starts_with("waxed_") {
        return false;
    }
    let exposed = match name {
        "copper_block" => "exposed_copper".to_owned(),
        _ => format!("exposed_{name}"),
    };
    scraped(name).is_some() || ferrite_data::blocks::default_state(&exposed).is_some()
}
