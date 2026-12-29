//! What plugins hear of the things a region does to its entities and for its players.

use ferrite_entity::bobber::{self, BobberState, Phase};
use ferrite_entity::{EntityKey, EntityRecord, EntityStore, Flags, item, mob};
use ferrite_item::ItemStack;
use ferrite_protocol::packets::play::ItemStack as Catch;
use serde_json::{Value, json};
use uuid::Uuid;

use super::super::plugin_blocks::{blocks_json, keeps_blocks};
use super::super::plugin_combat::party_json;
use super::super::plugin_events::{
    EntityChange, ask, at, change_entity, change_record, entity_json, leave, stored_json,
};
use super::super::plugin_types::EventAnswer;
use super::super::{Dimension, WorldId};
use super::{Player, Region, TickContext, plugin_world_name};
use crate::plugin_host::item_json;

/// A trip through a portal that waits for the chunks on the other side.
#[derive(Clone, Copy, Debug)]
pub struct PortalTrip {
    pub target: Dimension,
    pub place: [f64; 3],
    /// How far from `place` a portal may be; `None` for the usual distance.
    pub search: Option<i32>,
    /// Whether a new portal is built when there is none.
    pub creates: bool,
    /// Where the player looks at a place a plugin chose, which needs no portal.
    pub look: Option<(f32, f32)>,
}

/// Why something that hangs on a wall came off.
fn off_the_wall(by: Option<Uuid>, blast: bool) -> &'static str {
    match by {
        _ if blast => "EXPLOSION",
        Some(_) => "ENTITY",
        None => "PHYSICS",
    }
}

fn hangs(kind: &str) -> bool {
    matches!(
        kind.trim_start_matches("minecraft:"),
        "painting" | "item_frame" | "glow_item_frame"
    )
}

impl Player {
    /// `PlayerPortalEvent`: where a portal takes the player, or `None` when it does not.
    pub(super) fn portal_trip(&self, target: Dimension, place: [f64; 3]) -> Option<PortalTrip> {
        let usual = PortalTrip {
            target,
            place,
            search: None,
            creates: true,
            look: None,
        };
        let end = [target, self.dimension].contains(&Dimension::End);
        let radius = if target == Dimension::Nether { 16 } else { 128 };
        let Some(answer) = self.ask("player_portal", || {
            json!({
                "from_x": self.pos[0], "from_y": self.pos[1], "from_z": self.pos[2],
                "from_yaw": self.yaw, "from_pitch": self.pitch,
                "to_world": target.key(),
                "to_x": place[0], "to_y": place[1], "to_z": place[2],
                "to_yaw": self.yaw, "to_pitch": self.pitch,
                "cause": if end { "END_PORTAL" } else { "NETHER_PORTAL" },
                "search": radius,
                "creates": true,
            })
        }) else {
            return Some(usual);
        };
        if answer.cancelled {
            return None;
        }
        let mut trip = PortalTrip {
            search: answer.whole("search").map(|search| search.clamp(0, 128)),
            creates: answer.flag("creates").unwrap_or(true),
            ..usual
        };
        if let Some((place, yaw, pitch)) = answer.place() {
            trip.place = place;
            if let Some(world) = answer.text("world").and_then(Dimension::from_key) {
                trip.target = world;
            }
            let paired =
                !end && (trip.target == Dimension::Nether) != (self.dimension == Dimension::Nether);
            trip.look = (!paired).then_some((yaw, pitch));
        }
        Some(trip)
    }

    /// `PortalCreateEvent` for a portal that is about to stand in `world`.
    pub(super) fn may_build_portal(
        &self,
        world: WorldId,
        blocks: &[([i32; 3], u16)],
        reason: &str,
    ) -> bool {
        self.may("portal_create", || {
            json!({
                "world": plugin_world_name(world),
                "blocks": blocks_json(blocks),
                "reason": reason,
                "entity": {"uuid": self.uuid.to_string()},
            })
        })
    }

    /// `BlockFertilizeEvent`.
    pub(in crate::game) fn fertilizes(
        &self,
        pos: [i32; 3],
        changes: &mut Vec<([i32; 3], u16)>,
    ) -> bool {
        let answer = self.ask(
            "block_fertilize",
            || json!({"x": pos[0], "y": pos[1], "z": pos[2], "blocks": blocks_json(changes)}),
        );
        keeps_blocks(answer, changes)
    }

    /// `EntityBlockFormEvent` for the ice under the feet: the state the block gets.
    pub(super) fn freezes(&self, pos: [i32; 3], state: u16) -> Option<u16> {
        let answer = self.ask("entity_block_form", || {
            json!({
                "x": pos[0], "y": pos[1], "z": pos[2],
                "state": state,
                "entity": {"uuid": self.uuid.to_string()},
            })
        });
        formed(answer, state)
    }

    /// `EntityResurrectEvent`: whether the player survives a deadly hit. `totem` is the slot
    /// with the totem they carry.
    pub(super) fn survives(&self, totem: Option<usize>) -> bool {
        self.ask("entity_resurrect", || {
            json!({
                "totem": totem.is_some(),
                "off_hand": totem == Some(ferrite_inventory::OFFHAND),
            })
        })
        .map_or(totem.is_some(), |answer| !answer.cancelled)
    }

    /// `PlayerEditBookEvent`: the book the player gets in place of `new`.
    pub(super) fn writes(&self, slot: usize, old: &ItemStack, new: ItemStack) -> Option<ItemStack> {
        let signs = new.name() == Some("minecraft:written_book");
        let answer = self.ask("edit_book", || {
            json!({
                "slot": slot,
                "old": item_json(old),
                "item": item_json(&new),
                "signs": signs,
            })
        });
        match answer {
            Some(answer) if answer.cancelled => None,
            Some(answer) => Some(answer.item("item").unwrap_or(new)),
            None => Some(new),
        }
    }

    /// `HangingPlaceEvent` or `EntityPlaceEvent` for something the player sets down.
    pub(super) fn may_set_down(
        &self,
        record: &mut EntityRecord,
        item: &ItemStack,
        face: i32,
    ) -> bool {
        let kind = ferrite_data::entity_props::get(record.data.kind).key;
        let event = if hangs(kind) {
            "hanging_place"
        } else {
            "entity_place"
        };
        let (dx, dy, dz) = usize::try_from(face)
            .ok()
            .and_then(|face| ferrite_math::Direction::ALL.get(face))
            .map_or((0, 1, 0), |face| face.step());
        let on = [record.pos.x, record.pos.y, record.pos.z].map(|at| at.floor() as i32);
        let on = [on[0] - dx, on[1] - dy, on[2] - dz];
        let world = self.world_id;
        let answer = self.ask(event, || {
            json!({
                "entity": entity_json(record, world),
                "x": on[0], "y": on[1], "z": on[2],
                "face": face,
                "item": item_json(&item.copy_with_count(1)),
            })
        });
        let Some(answer) = answer else {
            return true;
        };
        if let Some(change) = answer.changes.get("entity") {
            change_record(record, change);
        }
        !answer.cancelled
    }

    /// Gives back what the player used for something that did not come to be.
    pub(super) fn take_back(&mut self, item: &ItemStack) {
        if self.gamemode != 1 {
            let left = self.inventory.place_back(item.copy_with_count(1));
            if let Some(left) = left {
                self.menus.thrown.push(left);
            }
        }
        self.sync_containers();
    }

    /// `PlayerFishEvent`: `None` when it may not happen.
    fn fishes(
        &self,
        entities: &EntityStore,
        hook: EntityKey,
        state: &str,
        caught: Value,
        experience: i32,
    ) -> Option<EventAnswer> {
        let world = self.world_id;
        let answer = self.ask("player_fish", || {
            json!({
                "state": state,
                "hook": stored_json(entities, hook, world),
                "caught": caught,
                "exp": experience,
            })
        });
        match answer {
            Some(answer) if answer.cancelled => None,
            Some(answer) => Some(answer),
            None => Some(EventAnswer::default()),
        }
    }

    /// Whether the player may cast this hook.
    pub(super) fn may_cast(&self, hook: &mut EntityRecord) -> bool {
        let answer = self.ask(
            "player_fish",
            || json!({"state": "FISHING", "hook": entity_json(hook, self.world_id), "exp": 0}),
        );
        let Some(answer) = answer else {
            return true;
        };
        if let Some(change) = answer.changes.get("hook") {
            change_record(hook, change);
        }
        !answer.cancelled
    }

    /// Whether the player may reel in a hook that caught no fish.
    pub(super) fn may_reel(&self, entities: &EntityStore, hook: EntityKey) -> bool {
        let phase = entities.data(hook).and_then(|data| data.bobber);
        let target = match phase.map(|hook| hook.phase) {
            Some(Phase::Hooked(id)) => entities
                .key_of(id)
                .filter(|&key| mob::is_mob(entities, key)),
            _ => None,
        };
        let grounded = entities
            .flags(hook)
            .is_some_and(|flags| flags.has(Flags::ON_GROUND));
        let state = match target {
            Some(_) => "CAUGHT_ENTITY",
            None if grounded => "IN_GROUND",
            None => "REEL_IN",
        };
        let caught = match target {
            Some(key) if self.hears("player_fish") => {
                json!(stored_json(entities, key, self.world_id))
            }
            _ => Value::Null,
        };
        self.fishes(entities, hook, state, caught, 0).is_some()
    }

    /// Whether the player may pull this out of the water, as plugins changed it.
    pub(super) fn may_catch(
        &self,
        entities: &EntityStore,
        hook: EntityKey,
        caught: &mut EntityRecord,
        experience: &mut i32,
    ) -> bool {
        let described = if self.hears("player_fish") {
            entity_json(caught, self.world_id)
        } else {
            Value::Null
        };
        let Some(answer) = self.fishes(entities, hook, "CAUGHT_FISH", described, *experience)
        else {
            return false;
        };
        if let Some(change) = answer.changes.get("caught") {
            change_record(caught, change);
        }
        *experience = answer.whole("exp").unwrap_or(*experience).max(0);
        true
    }

    pub(in crate::game) fn hears(&self, event: &str) -> bool {
        (self.plugins.as_deref()).is_some_and(|plugins| plugins.listens(event))
    }
}

/// What a block that forms becomes, unless plugins refuse it.
fn formed(answer: Option<EventAnswer>, state: u16) -> Option<u16> {
    match answer {
        Some(answer) if answer.cancelled => None,
        Some(answer) => Some(
            answer
                .whole("state")
                .and_then(|state| u16::try_from(state).ok())
                .unwrap_or(state),
        ),
        None => Some(state),
    }
}

impl Region {
    /// Asks plugins about something that happens in this region.
    fn asks(
        &self,
        ctx: &TickContext,
        event: &'static str,
        data: impl FnOnce() -> Value,
    ) -> Option<EventAnswer> {
        let (hooks, policy) = self.damage_hooks(ctx)?;
        ask(Some(hooks.as_ref()), policy, event, || {
            let mut all = json!({"world": plugin_world_name(ctx.world_id)});
            if let (Some(all), Value::Object(data)) = (all.as_object_mut(), data()) {
                all.extend(data);
            }
            all
        })
    }

    fn allows(&self, ctx: &TickContext, event: &'static str, data: impl FnOnce() -> Value) -> bool {
        (self.asks(ctx, event, data)).is_none_or(|answer| !answer.cancelled)
    }

    fn party(&self, ctx: &TickContext, id: Option<Uuid>) -> Value {
        id.map_or(Value::Null, |id| {
            party_json(&self.entities, id, ctx.world_id)
        })
    }

    /// Tells plugins that a fish bites or got away. Without the bite the hook waits on.
    pub(super) fn hook_changed(&mut self, hook: EntityKey, before: BobberState) {
        let Some(now) = self.entities.data(hook).and_then(|data| data.bobber) else {
            return;
        };
        let state = match (before.nibble > 0, now.nibble > 0) {
            (false, true) => "BITE",
            (true, false) if now.phase == Phase::Bobbing => "FAILED_ATTEMPT",
            _ => return,
        };
        let refused = self.players.get(&now.owner).is_some_and(|p| {
            p.fishes(&self.entities, hook, state, Value::Null, 0)
                .is_none()
        });
        if refused
            && state == "BITE"
            && let Some(hook) = (self.entities.data_mut(hook)).and_then(|data| data.bobber.as_mut())
        {
            hook.nibble = 0;
        }
    }

    /// `HangingBreakEvent`, and the damage event of what an entity hits first.
    pub(super) fn may_punch(
        &self,
        ctx: &TickContext,
        key: EntityKey,
        by: Option<Uuid>,
        (blast, breaks): (bool, bool),
    ) -> bool {
        let Some(data) = self.entities.data(key) else {
            return false;
        };
        let hanging = hangs(ferrite_data::entity_props::get(data.kind).key);
        if hanging && breaks {
            return self.allows(ctx, "hanging_break", || {
                json!({
                    "entity": stored_json(&self.entities, key, ctx.world_id),
                    "by": self.party(ctx, by),
                    "cause": off_the_wall(by, blast),
                })
            });
        }
        by.is_none() && !blast || self.may_hurt_thing(ctx, key, by, blast)
    }

    /// `EntityDamageEvent` for a thing without health, such as an armor stand.
    pub(super) fn may_hurt_thing(
        &self,
        ctx: &TickContext,
        key: EntityKey,
        by: Option<Uuid>,
        blast: bool,
    ) -> bool {
        self.allows(ctx, "entity_damage", || {
            let by = self.party(ctx, by);
            json!({
                "entity": stored_json(&self.entities, key, ctx.world_id),
                "cause": if blast { "ENTITY_EXPLOSION" } else { "ENTITY_ATTACK" },
                "by": by,
                "direct": by,
                "amount": 1.0,
                "final": 1.0,
            })
        })
    }

    /// `VehicleDamageEvent`: how much a hit does to a vehicle.
    pub(super) fn vehicle_hit(
        &self,
        ctx: &TickContext,
        key: EntityKey,
        by: Option<Uuid>,
        damage: f32,
    ) -> Option<f32> {
        let answer = self.asks(ctx, "vehicle_damage", || {
            json!({
                "vehicle": stored_json(&self.entities, key, ctx.world_id),
                "by": self.party(ctx, by),
                "damage": damage,
            })
        });
        match answer {
            Some(answer) if answer.cancelled => None,
            Some(answer) => Some(answer.number("damage").map_or(damage, |now| now as f32)),
            None => Some(damage),
        }
    }

    /// `VehicleDestroyEvent`.
    pub(super) fn may_destroy(&self, ctx: &TickContext, key: EntityKey, by: Option<Uuid>) -> bool {
        self.allows(ctx, "vehicle_destroy", || {
            json!({
                "vehicle": stored_json(&self.entities, key, ctx.world_id),
                "by": self.party(ctx, by),
            })
        })
    }

    /// `EntityMountEvent` and `VehicleEnterEvent`.
    pub(super) fn may_mount(&self, rider: Uuid, key: EntityKey) -> bool {
        self.players.get(&rider).is_none_or(|p| {
            p.may(
                "entity_mount",
                || json!({"mount": stored_json(&self.entities, key, p.world_id)}),
            )
        })
    }

    /// `PlayerShearEntityEvent`, for a click that would shear the mob.
    pub(super) fn may_shear(&self, player: Uuid, key: EntityKey, held: &ItemStack) -> bool {
        if held.name() != Some("minecraft:shears") {
            return true;
        }
        let ready = mob::state(&self.entities, key).is_some_and(|state| match state.kind {
            mob::MobKind::Sheep => ferrite_entity::sheep::ready_for_shearing(&self.entities, key),
            mob::MobKind::SnowGolem => !state.sheared && !state.is_dead(),
            mob::MobKind::Mooshroom => state.age >= 0 && !state.is_dead(),
            _ => false,
        });
        !ready
            || self.players.get(&player).is_none_or(|p| {
                p.may("player_shear", || {
                    json!({
                        "entity": stored_json(&self.entities, key, p.world_id),
                        "item": item_json(held),
                    })
                })
            })
    }

    /// `EntityTransformEvent`: whether the mob turns into those of `into` that plugins leave.
    pub(super) fn transforms(
        &self,
        ctx: &TickContext,
        key: EntityKey,
        into: &mut Vec<EntityRecord>,
        reason: &str,
    ) -> bool {
        let answer = self.asks(ctx, "entity_transform", || {
            let into: Vec<_> = into
                .iter()
                .map(|record| entity_json(record, ctx.world_id))
                .collect();
            json!({
                "entity": stored_json(&self.entities, key, ctx.world_id),
                "into": into,
                "reason": reason,
            })
        });
        if let Some(answer) = answer {
            leave(&answer, "into", into);
            return !answer.cancelled;
        }
        true
    }

    /// Turns a mob into another kind where it stands, if plugins let it.
    pub(super) fn converts(
        &mut self,
        ctx: &TickContext,
        key: EntityKey,
        reason: &str,
        convert: impl Fn(&mut EntityStore, EntityKey) -> Option<mob::MobKind>,
    ) {
        let listened = self
            .damage_hooks(ctx)
            .is_some_and(|(hooks, _)| hooks.listens("entity_transform"));
        if !listened {
            convert(&mut self.entities, key);
            return;
        }
        let Some(record) = super::super::plugin_events::record_of(&self.entities, key) else {
            return;
        };
        let mut trial = EntityStore::default();
        let made = trial.insert(record);
        if convert(&mut trial, made).is_none() {
            return;
        }
        let answer = self.asks(ctx, "entity_transform", || {
            json!({
                "entity": stored_json(&self.entities, key, ctx.world_id),
                "into": [stored_json(&trial, made, ctx.world_id)],
                "reason": reason,
            })
        });
        let answer = answer.unwrap_or_default();
        if answer.cancelled {
            // The mob starts to wait anew.
            if let Some(state) = mob::state_mut(&mut self.entities, key) {
                state.time_in_overworld = 0;
                state.in_water_time = 0;
            }
            return;
        }
        convert(&mut self.entities, key);
        let change = answer.changes.get("into").and_then(|into| into.get(0));
        if let Some(change) = change.and_then(EntityChange::read) {
            change_entity(&mut self.entities, key, &change);
        }
    }

    /// `EntityBlockFormEvent` for the snow a golem leaves behind.
    pub(super) fn snows(
        &self,
        ctx: &TickContext,
        golem: Option<EntityKey>,
        pos: [i32; 3],
        state: u16,
    ) -> Option<u16> {
        let Some(golem) = golem else {
            return Some(state);
        };
        let answer = self.asks(ctx, "entity_block_form", || {
            let mut data = at(pos);
            data["state"] = json!(state);
            data["entity"] = json!(stored_json(&self.entities, golem, ctx.world_id));
            data
        });
        formed(answer, state)
    }

    /// `LingeringPotionSplashEvent`.
    pub(super) fn may_linger(
        &self,
        ctx: &TickContext,
        potion: Uuid,
        center: ferrite_math::Vec3,
    ) -> bool {
        self.allows(ctx, "lingering_splash", || {
            let cloud = ferrite_entity::potion::PotionCloud::lingering(center, &[]);
            json!({
                "entity": self.party(ctx, Some(potion)),
                "cloud": entity_json(&cloud.spawn_record(), ctx.world_id),
            })
        })
    }

    /// Tells plugins about a chunk whose blocks are there now, and the entities in it.
    pub(super) fn chunk_came(&self, chunk: (i32, i32)) {
        let Some(plugins) = &self.natural else {
            return;
        };
        plugins.chunk("chunk_loaded", chunk, || json!({}));
        plugins.chunk("entities_loaded", chunk, || {
            let entities: Vec<_> = self
                .entities
                .keys()
                .iter()
                .filter(|&&key| {
                    self.entities.pos(key).is_some_and(|pos| {
                        (pos.x.floor() as i32 >> 4, pos.z.floor() as i32 >> 4) == chunk
                    })
                })
                .filter_map(|&key| stored_json(&self.entities, key, plugins.world()))
                .collect();
            json!({"entities": entities})
        });
    }

    /// Tells plugins that a chunk goes, with the entities that were in it.
    pub(in crate::game) fn chunk_goes(&self, chunk: (i32, i32), entities: &[EntityRecord]) {
        let Some(plugins) = &self.natural else {
            return;
        };
        plugins.chunk("entities_unloaded", chunk, || {
            let entities: Vec<_> = entities
                .iter()
                .map(|record| entity_json(record, plugins.world()))
                .collect();
            json!({"entities": entities})
        });
        plugins.chunk("chunk_unloaded", chunk, || json!({}));
    }

    /// What is on the hook when a fish bites: the items on their way to the player, and the
    /// experience that comes with them. `None` when plugins keep the hook in the water.
    pub(super) fn catch(
        &mut self,
        p: &Player,
        hook: EntityKey,
        stacks: Vec<Catch>,
        eye: ferrite_math::Vec3,
    ) -> Option<(Vec<(Catch, EntityRecord)>, i32)> {
        let from = self.entities.pos(hook).unwrap_or(eye);
        let vel = bobber::catch_velocity(from, eye);
        let mut caught: Vec<_> = stacks
            .into_iter()
            .map(|stack| {
                let record = item::new_item(from, vel, stack, &mut self.rng);
                (stack, record)
            })
            .collect();
        let mut experience = 1 + self.rng.next_int(6);
        for (_, record) in &mut caught {
            if !p.may_catch(&self.entities, hook, record, &mut experience) {
                return None;
            }
        }
        Some((caught, experience))
    }
}
