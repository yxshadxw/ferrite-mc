//! The events plugins are asked about, and what their answers change.
//!
//! An event is only built when a plugin listens to it. The region that fires it waits for the
//! answer, so nothing here may run while a lock is held: a listener may read the world.

use ferrite_entity::{EntityKey, EntityRecord, EntityStore};
use ferrite_item::ItemStack;
use ferrite_nbt::{Compound, List, Tag};
use ferrite_protocol::types::PlainText;
use ferrite_protocol::{VarInt, packets::play::SetHeldSlot};
use serde_json::{Value, json};
use uuid::Uuid;

use super::PluginEventPolicy;
use super::entity_save::{entity_from_nbt, entity_to_nbt};
use super::plugin_types::{
    BlockBreak, BlockInteract, BlockPosition, EventAnswer, InteractAction, PlayerMove, ServerHooks,
};
use super::region::{Player, material_name, plugin_world_name};
use super::survival::FoodData;
use crate::plugin_host::{item_json, item_of, read_nbt, write_nbt};

/// Asks the plugins about an event. `None` when none of them listens or the call failed; a
/// failure counts as a refusal when the server is set up that way.
pub(super) fn ask(
    plugins: Option<&dyn ServerHooks>,
    policy: PluginEventPolicy,
    event: &'static str,
    data: impl FnOnce() -> Value,
) -> Option<EventAnswer> {
    let plugins = plugins.filter(|plugins| plugins.listens(event))?;
    match plugins.ask(event, data()) {
        Ok(answer) => Some(answer),
        Err(error) => {
            tracing::warn!(%error, event, "a plugin event failed");
            (policy == PluginEventPolicy::Deny).then(|| EventAnswer {
                cancelled: true,
                ..Default::default()
            })
        }
    }
}

/// Chat as plugins want it shown.
#[derive(Clone, Debug)]
pub(super) struct Spoken {
    pub line: PlainText,
    /// Who reads it, when that is not everyone.
    pub readers: Option<Vec<Uuid>>,
}

/// `AsyncChatEvent` and its older kin. `None` when nobody gets to read the message, which
/// becomes what the plugins made of it.
pub(super) fn chat(
    plugins: Option<&dyn ServerHooks>,
    policy: PluginEventPolicy,
    player: Uuid,
    message: &mut String,
) -> Option<Option<Spoken>> {
    let Some(answer) = ask(
        plugins,
        policy,
        "player_chat",
        || json!({"player_uuid": player.to_string(), "message": message}),
    ) else {
        return Some(None);
    };
    if answer.cancelled {
        return None;
    }
    if let Some(changed) = answer.text("message") {
        changed.clone_into(message);
    }
    let line = answer.message("line").flatten();
    Some(line.map(|line| Spoken {
        line,
        readers: answer.changes.get("readers").and_then(uuids),
    }))
}

fn uuids(list: &Value) -> Option<Vec<Uuid>> {
    let list = list.as_array()?.iter();
    Some(list.filter_map(|id| id.as_str()?.parse().ok()).collect())
}

/// `PlayerCommandPreprocessEvent`: whether the command runs, which plugins may change.
pub(super) fn command(
    plugins: Option<&dyn ServerHooks>,
    policy: PluginEventPolicy,
    player: Uuid,
    message: &mut String,
) -> bool {
    let Some(answer) = ask(
        plugins,
        policy,
        "player_command",
        || json!({"player_uuid": player.to_string(), "message": message}),
    ) else {
        return true;
    };
    if let Some(changed) = answer.text("message") {
        changed.clone_into(message);
    }
    !answer.cancelled
}

/// `data` with the fields of `more` added.
fn with(mut data: Value, more: Value) -> Value {
    if let (Value::Object(data), Value::Object(more)) = (&mut data, more) {
        data.extend(more);
    }
    data
}

pub(super) fn at(pos: [i32; 3]) -> Value {
    json!({"x": pos[0], "y": pos[1], "z": pos[2]})
}

/// An entity for an event: what it is, and all of its data.
pub(crate) fn entity_json(record: &EntityRecord, world: super::WorldId) -> Value {
    let killer = record.data.mob.as_ref().and_then(|mob| mob.last_killer);
    let nbt = entity_to_nbt(record).map(|mut nbt| {
        if let Some(killer) = killer {
            let id = killer.as_u128();
            let part = |at: u32| (id >> (96 - 32 * at)) as u32 as i32;
            let parts = (0..4).map(part).collect();
            nbt.insert("last_hurt_by_player".into(), Tag::IntArray(parts));
        }
        nbt
    });
    with(
        kind_json(record.data.kind),
        json!({
            "uuid": record.data.uuid.to_string(),
            "network_id": record.data.id,
            "world": plugin_world_name(world),
            "nbt": nbt.and_then(|nbt| write_nbt(nbt).ok()),
        }),
    )
}

/// What all entities of a type have in common.
pub(crate) fn kind_json(kind: u16) -> Value {
    let props = ferrite_data::entity_props::get(kind);
    let attributes = props.attributes.iter();
    json!({
        "type": props.key,
        "width": props.width,
        "height": props.height,
        "eye_height": props.eye_height,
        "category": match props.category {
            "creature" => "animal",
            "axolotls" => "axolotl",
            "water_creature" => "water_animal",
            "underground_water_creature" => "water_underground_creature",
            other => other,
        },
        "attributes": attributes
            .map(|(name, value)| ((*name).to_owned(), json!(value)))
            .collect::<serde_json::Map<_, _>>(),
    })
}

/// An entity of a region for an event.
pub(super) fn stored_json(
    entities: &EntityStore,
    key: EntityKey,
    world: super::WorldId,
) -> Option<Value> {
    Some(entity_json(&record_of(entities, key)?, world))
}

pub(super) fn record_of(entities: &EntityStore, key: EntityKey) -> Option<EntityRecord> {
    Some(EntityRecord {
        pos: entities.pos(key)?,
        vel: entities.vel(key)?,
        flags: entities.flags(key)?,
        data: entities.data(key)?.clone_for_snapshot(),
    })
}

/// The entity `/summon` would make, with its passengers.
pub(crate) fn new_entity(
    entity: &str,
    pos: [f64; 3],
    nbt: &Compound,
    uuid: Uuid,
    hard: bool,
) -> Option<Vec<EntityRecord>> {
    let made = super::entity_save::summoned(entity, pos, nbt, uuid, hard)?;
    Some(made.into_iter().map(|(_, record)| record).collect())
}

/// Adds the fields of `more` to `nbt`, compound by compound, as `/data merge` does.
fn merge(nbt: &mut Compound, more: Compound) {
    for (name, value) in more {
        match (nbt.get_mut(&name), value) {
            (Some(Tag::Compound(old)), Tag::Compound(new)) => merge(old, new),
            (_, value) => {
                nbt.insert(name, value);
            }
        }
    }
}

/// Changes the saved data of an entity: the fields named in `remove` go, those of `set` come.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EntityChange {
    pub remove: Vec<String>,
    pub set: Compound,
}

impl EntityChange {
    pub(crate) fn read(change: &Value) -> Option<Self> {
        let set = read_nbt(change.get("set")?.as_str()?).ok()?;
        let remove = change
            .get("remove")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|name| name.as_str().map(str::to_owned))
            .collect();
        Some(Self { remove, set })
    }

    pub(crate) fn apply(&self, nbt: &mut Compound) {
        for name in &self.remove {
            nbt.shift_remove(name);
        }
        merge(nbt, self.set.clone());
    }
}

/// Writes what a plugin changed of an entity before it came into the world.
pub(super) fn change_record(record: &mut EntityRecord, change: &Value) {
    let Some(change) = EntityChange::read(change) else {
        return;
    };
    let Some(mut nbt) = entity_to_nbt(record) else {
        return;
    };
    change.apply(&mut nbt);
    if let Some(updated) = entity_from_nbt(&nbt) {
        record.pos = updated.pos;
        record.vel = updated.vel;
        record.flags = updated.flags;
        record.data.replace_state(updated.data);
    }
}

/// Writes fields of the saved data of an entity in a region.
pub(super) fn change_entity(
    entities: &mut EntityStore,
    key: EntityKey,
    change: &EntityChange,
) -> bool {
    let Some(record) = record_of(entities, key) else {
        return false;
    };
    let Some(mut nbt) = entity_to_nbt(&record) else {
        return false;
    };
    change.apply(&mut nbt);
    super::entity_save::apply_entity_nbt(entities, record.data.uuid, &nbt)
}

/// Keeps those of the new entities that plugins left in the list `name`, as they changed them.
pub(super) fn leave(answer: &EventAnswer, name: &str, records: &mut Vec<EntityRecord>) {
    if answer.cancelled {
        records.clear();
        return;
    }
    let Some(left) = answer.changes.get(name).and_then(Value::as_array) else {
        return;
    };
    records.retain_mut(|record| {
        let uuid = record.data.uuid.to_string();
        let Some(change) = left.iter().find(|one| one["uuid"] == uuid) else {
            return false;
        };
        change_record(record, change);
        true
    });
}

/// `CreatureSpawnEvent`: whether a mob comes into the world, as plugins changed it.
pub(super) fn mob_spawns(
    plugins: &dyn ServerHooks,
    policy: PluginEventPolicy,
    record: &mut EntityRecord,
    world: super::WorldId,
    reason: &str,
) -> bool {
    let Some(answer) = ask(
        Some(plugins),
        policy,
        "mob_spawn",
        || json!({"entity": entity_json(record, world), "reason": reason}),
    ) else {
        return true;
    };
    if let Some(change) = answer.changes.get("entity") {
        change_record(record, change);
    }
    !answer.cancelled
}

/// A message as the JSON of a component.
pub(super) fn component_json(message: &PlainText) -> Option<String> {
    let mut bytes = Vec::new();
    ferrite_protocol::Encode::encode(message, &mut bytes);
    let tag = ferrite_nbt::binary::read_network(&bytes).ok()?;
    Some(super::commands_late::tag_to_json(&tag).to_string())
}

fn position([x, y, z]: [i32; 3]) -> BlockPosition {
    BlockPosition { x, y, z }
}

impl EventAnswer {
    pub(super) fn text(&self, name: &str) -> Option<&str> {
        self.changes.get(name)?.as_str()
    }

    pub(super) fn whole(&self, name: &str) -> Option<i32> {
        i32::try_from(self.changes.get(name)?.as_i64()?).ok()
    }

    pub(super) fn number(&self, name: &str) -> Option<f64> {
        self.changes.get(name)?.as_f64().filter(|v| v.is_finite())
    }

    pub(super) fn flag(&self, name: &str) -> Option<bool> {
        self.changes.get(name)?.as_bool()
    }

    /// The item a plugin put in place of another; `null` is no item.
    pub(super) fn item(&self, name: &str) -> Option<ItemStack> {
        item_of(self.changes.get(name)?)
    }

    pub(super) fn items(&self, name: &str) -> Option<Vec<ItemStack>> {
        let items = self.changes.get(name)?.as_array()?;
        Some(items.iter().filter_map(item_of).collect())
    }

    /// A message a plugin wrote: the JSON of a component, or `null` for none.
    pub(super) fn message(&self, name: &str) -> Option<Option<PlainText>> {
        Some(self.changes.get(name)?.as_str().map(PlainText::rich))
    }

    /// The place in `x`, `y`, `z`, `yaw` and `pitch`.
    pub(super) fn place(&self) -> Option<([f64; 3], f32, f32)> {
        Some((
            [self.number("x")?, self.number("y")?, self.number("z")?],
            self.number("yaw")? as f32,
            self.number("pitch")? as f32,
        ))
    }
}

/// Where a plugin sent a player who was about to move or teleport.
pub(super) enum Way {
    /// On to where they were going.
    On,
    /// Nowhere.
    Stay,
    Elsewhere {
        world: Option<super::Dimension>,
        pos: [f64; 3],
        yaw: f32,
        pitch: f32,
    },
}

impl Player {
    /// Asks the plugins about something this player does.
    pub(super) fn ask(
        &self,
        event: &'static str,
        data: impl FnOnce() -> Value,
    ) -> Option<EventAnswer> {
        if self
            .plugins
            .as_deref()
            .is_some_and(|plugins| plugins.listens(event))
        {
            self.show_again();
        }
        ask(
            self.plugins.as_deref(),
            self.plugin_event_errors,
            event,
            || {
                with(
                    json!({
                        "player_uuid": self.uuid.to_string(),
                        "world": plugin_world_name(self.world_id),
                    }),
                    data(),
                )
            },
        )
    }

    /// Whether no plugin keeps the player from doing this.
    pub(super) fn may(&self, event: &'static str, data: impl FnOnce() -> Value) -> bool {
        self.ask(event, data).is_none_or(|answer| !answer.cancelled)
    }

    /// Tells the plugins about something that happened, without waiting for them.
    pub(super) fn tell(&self, event: &'static str, data: impl FnOnce() -> Value) {
        if let Some(plugins) = self.plugins.as_deref()
            && plugins.listens(event)
        {
            plugins.tell(
                event,
                with(
                    json!({
                        "player_uuid": self.uuid.to_string(),
                        "world": plugin_world_name(self.world_id),
                    }),
                    data(),
                ),
            );
        }
    }

    /// `PlayerDropItemEvent`: `None` when the item may leave the player. Otherwise they have it
    /// back, but for what they have no room for.
    pub(super) fn keeps(
        &mut self,
        record: &mut EntityRecord,
        stack: &ItemStack,
    ) -> Option<ItemStack> {
        let world = self.world_id;
        let answer = self.ask(
            "player_drop_item",
            || json!({"entity": entity_json(record, world)}),
        )?;
        if !answer.cancelled {
            if let Some(change) = answer.changes.get("entity") {
                change_record(record, change);
            }
            return None;
        }
        let left = self.inventory.place_back(stack.clone());
        self.sync_containers();
        Some(left.unwrap_or_default())
    }

    /// `PlayerSwapHandItemsEvent`: what comes into the main hand and the off hand.
    pub(super) fn swapped(
        &self,
        main: ItemStack,
        off: ItemStack,
    ) -> Option<(ItemStack, ItemStack)> {
        let Some(answer) = self.ask(
            "player_swap_hand",
            || json!({"main": item_json(&main), "off": item_json(&off)}),
        ) else {
            return Some((main, off));
        };
        (!answer.cancelled).then(|| {
            (
                answer.item("main").unwrap_or(main),
                answer.item("off").unwrap_or(off),
            )
        })
    }

    /// `PlayerItemHeldEvent`: whether the player may change to the slot.
    pub(super) fn may_hold(&self, slot: usize) -> bool {
        let selected = self.inventory.selected;
        if slot == selected
            || self.may(
                "player_item_held",
                || json!({"previous_slot": selected, "new_slot": slot}),
            )
        {
            return true;
        }
        let _ = self.outbound.send(ferrite_net::game::packet(&SetHeldSlot {
            slot: VarInt(selected as i32),
        }));
        false
    }

    /// `PlayerGameModeChangeEvent`.
    pub(super) fn may_change_mode(&self, mode: i32, cause: &str) -> bool {
        mode == self.gamemode
            || self.may(
                "player_gamemode_change",
                || json!({"gamemode": mode, "cause": cause}),
            )
    }

    /// `FoodLevelChangeEvent`: the food level the player ends up with instead of `food`.
    pub(super) fn food_changes(&self, food: i32, item: Option<&ItemStack>) -> i32 {
        let old = self.survival.food.food;
        if food == old {
            return food;
        }
        match self.ask(
            "food_level_change",
            || json!({"food": food, "item": item.map(item_json)}),
        ) {
            Some(answer) if answer.cancelled => old,
            Some(answer) => answer.whole("food").unwrap_or(food).clamp(0, 20),
            None => food,
        }
    }

    /// Eats something, unless a plugin has another idea of the food level.
    pub(super) fn feed(&mut self, item: Option<&ItemStack>, eat: impl FnOnce(&mut FoodData)) {
        let mut fed = self.survival.food;
        eat(&mut fed);
        let food = self.food_changes(fed.food, item);
        if food != fed.food {
            if food == self.survival.food.food {
                return;
            }
            fed.food = food;
            fed.saturation = fed.saturation.min(food as f32);
        }
        self.survival.food = fed;
    }

    /// `PlayerItemConsumeEvent`: what the player eats or drinks instead of `item`.
    pub(super) fn consumes(&self, item: ItemStack, off_hand: bool) -> Option<ItemStack> {
        let Some(answer) = self.ask(
            "player_item_consume",
            || json!({"item": item_json(&item), "off_hand": off_hand}),
        ) else {
            return Some(item);
        };
        (!answer.cancelled).then(|| answer.item("item").unwrap_or(item))
    }

    /// `SignChangeEvent`: the lines the sign gets.
    pub(super) fn sign_lines(
        &self,
        pos: [i32; 3],
        front: bool,
        lines: &[String; 4],
    ) -> Option<Tag> {
        let plain = || Tag::List(List::String(lines.to_vec()));
        let Some(answer) = self.ask("sign_change", || {
            with(at(pos), json!({"lines": lines, "front": front}))
        }) else {
            return Some(plain());
        };
        if answer.cancelled {
            return None;
        }
        let Some(lines) = answer.changes.get("lines").and_then(Value::as_array) else {
            return Some(plain());
        };
        let line = |line: &Value| match ferrite_nbt::snbt::parse(line.as_str().unwrap_or("")) {
            Ok(Tag::Compound(line)) => line,
            Ok(Tag::String(text)) => Compound::from_iter([("text".to_owned(), Tag::String(text))]),
            _ => Compound::from_iter([("text".to_owned(), Tag::String(String::new()))]),
        };
        Some(Tag::List(List::Compound(lines.iter().map(line).collect())))
    }

    /// `PlayerExpChangeEvent`: the points the player gets instead of `points`.
    pub(super) fn points_gained(&self, points: i32) -> i32 {
        match self.ask("player_exp_changed", || json!({"amount": points})) {
            Some(answer) => answer.whole("amount").unwrap_or(points),
            None => points,
        }
    }

    /// `PlayerItemDamageEvent`: how much the item wears instead of `damage`.
    pub(super) fn item_wear(&self, item: &ItemStack, damage: i32) -> i32 {
        match self.ask(
            "player_item_damage",
            || json!({"item": item_json(item), "damage": damage}),
        ) {
            Some(answer) if answer.cancelled => 0,
            Some(answer) => answer.whole("damage").unwrap_or(damage).max(0),
            None => damage,
        }
    }

    /// `PlayerMoveEvent`, which plugins hear when the player comes to another block.
    pub(super) fn moves_to(&self, to: [f64; 3], yaw: f32, pitch: f32) -> Way {
        if to != self.pos
            && !self.plugin_allows(|plugins| {
                plugins.player_moved(
                    self.uuid,
                    &self.name,
                    &PlayerMove {
                        from: self.pos,
                        to,
                        from_yaw: self.yaw,
                        from_pitch: self.pitch,
                        to_yaw: yaw,
                        to_pitch: pitch,
                    },
                )
            })
        {
            return Way::Stay;
        }
        if to.map(f64::floor) == self.pos.map(f64::floor) {
            return Way::On;
        }
        self.way("player_move", None, to, yaw, pitch, "")
    }

    /// `PlayerTeleportEvent`.
    pub(super) fn teleports_to(
        &self,
        dimension: super::Dimension,
        to: [f64; 3],
        yaw: f32,
        pitch: f32,
        cause: &str,
    ) -> Way {
        self.way("player_teleport", Some(dimension), to, yaw, pitch, cause)
    }

    fn way(
        &self,
        event: &'static str,
        dimension: Option<super::Dimension>,
        to: [f64; 3],
        yaw: f32,
        pitch: f32,
        cause: &str,
    ) -> Way {
        let Some(answer) = self.ask(event, || {
            json!({
                "from_x": self.pos[0], "from_y": self.pos[1], "from_z": self.pos[2],
                "from_yaw": self.yaw, "from_pitch": self.pitch,
                "to_world": dimension.map(super::Dimension::key),
                "to_x": to[0], "to_y": to[1], "to_z": to[2],
                "to_yaw": yaw, "to_pitch": pitch,
                "cause": cause,
            })
        }) else {
            return Way::On;
        };
        if answer.cancelled {
            return Way::Stay;
        }
        match answer.place() {
            None => Way::On,
            Some((pos, yaw, pitch)) => Way::Elsewhere {
                world: answer.text("world").and_then(super::Dimension::from_key),
                pos,
                yaw,
                pitch,
            },
        }
    }

    /// Goes where a plugin sent the player instead of where they were going.
    pub(super) fn go(
        &mut self,
        world: Option<super::Dimension>,
        pos: [f64; 3],
        yaw: f32,
        pitch: f32,
    ) {
        match world.filter(|world| *world != self.dimension) {
            Some(world) => self.change_dimension(world, pos, yaw, pitch),
            None => {
                self.pos = pos;
                self.yaw = yaw;
                self.pitch = pitch;
                self.teleport();
            }
        }
    }

    /// `PlayerInteractEvent`: whether the block may be used, and whether the item may.
    pub(super) fn interacts(
        &self,
        action: InteractAction,
        block: Option<([i32; 3], i32)>,
        off_hand: bool,
    ) -> [bool; 2] {
        if let Some((pos, face)) = block
            && !self.plugin_allows(|plugins| {
                let state = self
                    .source
                    .as_ref()
                    .and_then(|s| s.block(pos[0], pos[1], pos[2]));
                plugins.player_interacted(
                    self.uuid,
                    &self.name,
                    action,
                    BlockInteract {
                        world: &plugin_world_name(self.world_id),
                        block: position(pos),
                        face: u8::try_from(face.clamp(0, 5)).unwrap_or(0),
                        material: material_name(state.unwrap_or(0)),
                    },
                )
            })
        {
            return [false; 2];
        }
        let slot = self.hand_slot(i32::from(off_hand));
        let Some(answer) = self.ask("player_interact", || {
            let block = block.map(|(pos, face)| with(at(pos), json!({"face": face})));
            json!({
                "action": match action {
                    InteractAction::LeftClickBlock => "LEFT_CLICK_BLOCK",
                    InteractAction::RightClickBlock => "RIGHT_CLICK_BLOCK",
                    InteractAction::LeftClickAir => "LEFT_CLICK_AIR",
                    InteractAction::RightClickAir => "RIGHT_CLICK_AIR",
                },
                "off_hand": off_hand,
                "block": block,
                "item": item_json(self.inventory.get(slot)),
            })
        }) else {
            return [true; 2];
        };
        let denied = |name: &str| answer.text(name) == Some("DENY");
        let block_allowed = !answer.cancelled && !denied("use_block");
        [
            block_allowed,
            // A refused block takes the item along unless a plugin allows the item itself.
            !denied("use_item") && (block_allowed || answer.text("use_item") == Some("ALLOW")),
        ]
    }

    /// A swing of the arm that hits neither a block nor an entity.
    pub(super) fn clicks_air(&self) {
        let listened = self
            .plugins
            .as_deref()
            .is_some_and(|plugins| plugins.listens("player_interact"));
        if listened && self.breaking.is_none() && self.attacks.is_empty() && !self.faces_block() {
            self.interacts(InteractAction::LeftClickAir, None, false);
        }
    }

    /// `PlayerInteractEntityEvent`.
    pub(super) fn may_use_entity(&self, entity: Uuid, off_hand: bool) -> bool {
        self.may(
            "player_interact_entity",
            || json!({"entity_uuid": entity.to_string(), "off_hand": off_hand}),
        )
    }

    /// `BlockBreakEvent`: `None` when the block stays, else the experience a plugin wants out of
    /// it and whether it drops its items.
    pub(super) fn breaks(&mut self, pos: [i32; 3], state: u32) -> bool {
        self.look.broken.remove(&pos);
        if !self.plugin_allows(|plugins| {
            plugins.block_broken(
                self.uuid,
                &self.name,
                BlockBreak {
                    world: &plugin_world_name(self.world_id),
                    block: position(pos),
                    material: material_name(state),
                },
            )
        }) {
            return false;
        }
        let mut rng = self.rng.clone();
        let Some(answer) = self.ask("block_break", || {
            let held = self.inventory.selected_item();
            let experience = u16::try_from(state)
                .ok()
                .filter(|_| self.gamemode == 0)
                .map_or(0, |state| {
                    super::drops::block_experience(state, held, &mut rng)
                });
            with(
                at(pos),
                json!({"state": state, "exp": experience, "creative": self.gamemode == 1}),
            )
        }) else {
            return true;
        };
        if answer.cancelled {
            return false;
        }
        self.rng = rng;
        self.look.broken.insert(
            pos,
            Broken {
                experience: answer.whole("exp"),
                no_items: answer.flag("drop_items") == Some(false),
            },
        );
        true
    }

    /// `BlockDropItemEvent`: what is left of the items a broken block gives.
    pub(super) fn drops_of_block(
        &self,
        pos: [i32; 3],
        state: u16,
        dropped: &mut Vec<EntityRecord>,
    ) {
        if dropped.is_empty() {
            return;
        }
        let world = self.world_id;
        let answer = self.ask("block_drop_item", || {
            let items: Vec<_> = dropped
                .iter()
                .map(|item| entity_json(item, world))
                .collect();
            with(at(pos), json!({"state": state, "items": items}))
        });
        if let Some(answer) = answer {
            leave(&answer, "items", dropped);
        }
    }

    /// `PlayerItemBreakEvent`.
    pub(super) fn item_breaks(&self, item: &ItemStack) {
        self.ask("player_item_break", || json!({"item": item_json(item)}));
    }

    /// `BlockPlaceEvent`.
    pub(super) fn may_place(
        &self,
        pos: [i32; 3],
        face: i32,
        state: u16,
        old: u16,
        off_hand: bool,
    ) -> bool {
        let allowed = self.plugin_allows(|plugins| {
            plugins.block_placed(
                self.uuid,
                &self.name,
                position(pos),
                u8::try_from(face.clamp(0, 5)).unwrap_or(0),
                material_name(u32::from(state)),
                material_name(u32::from(old)),
            )
        });
        allowed
            && self.may("block_place", || {
                with(
                    at(pos),
                    json!({"face": face, "state": state, "old_state": old, "off_hand": off_hand}),
                )
            })
    }

    /// `BlockDamageEvent`: whether the player may start to mine, and whether it breaks at once.
    pub(super) fn may_mine(&self, pos: [i32; 3], face: i32, instant: bool) -> Option<bool> {
        let Some(answer) = self.ask("block_damage", || {
            with(at(pos), json!({"face": face, "instant": instant}))
        }) else {
            return Some(instant);
        };
        (!answer.cancelled).then(|| answer.flag("instant").unwrap_or(instant))
    }

    /// `PlayerBucketEmptyEvent` and `PlayerBucketFillEvent`.
    pub(super) fn may_use_bucket(
        &self,
        fills: bool,
        pos: [i32; 3],
        face: i32,
        slot: usize,
    ) -> bool {
        self.may("player_bucket", || {
            with(
                at(pos),
                json!({
                    "fills": fills,
                    "face": face,
                    "off_hand": slot == ferrite_inventory::OFFHAND,
                    "bucket": item_json(self.inventory.get(slot)),
                }),
            )
        })
    }

    /// `PlayerBedEnterEvent`.
    pub(super) fn may_enter_bed(&self, bed: [i32; 3]) -> bool {
        self.may("player_bed_enter", || at(bed))
    }

    /// `PlayerRespawnEvent`: where the player comes back.
    pub(super) fn respawns_at(
        &self,
        dimension: super::Dimension,
        spawn: [f64; 3],
    ) -> (super::Dimension, [f64; 3], f32, f32) {
        let spawn = self
            .plugins
            .as_deref()
            .and_then(|plugins| {
                plugins
                    .player_respawned(self.uuid, &self.name, spawn, 0.0, 0.0)
                    .ok()
            })
            .unwrap_or(spawn);
        let answer = self.ask("player_respawn", || {
            json!({
                "to_world": dimension.key(),
                "x": spawn[0], "y": spawn[1], "z": spawn[2],
                "own": self.spawn.is_some(),
            })
        });
        match answer.and_then(|answer| Some((answer.place()?, answer))) {
            Some(((pos, yaw, pitch), answer)) => {
                let world = answer.text("world").and_then(super::Dimension::from_key);
                (world.unwrap_or(dimension), pos, yaw, pitch)
            }
            None => (dimension, spawn, 0.0, 0.0),
        }
    }

    /// `PlayerDeathEvent`: what plugins leave of the death of the player.
    pub(super) fn dies(
        &self,
        drops: &[ItemStack],
        experience: i32,
        kept: bool,
        message: &PlainText,
        cause: &str,
    ) -> Death {
        let mut death = Death {
            drops: drops.to_vec(),
            experience,
            keep_inventory: kept,
            keep_level: kept,
            message: Some(message.clone()),
            ..Default::default()
        };
        let Some(answer) = self.ask("player_death", || {
            let drops: Vec<_> = drops.iter().map(item_json).collect();
            let blame = Some(self.look.blame).filter(|blame| *blame != Default::default());
            let id = |id: Option<Uuid>| id.map(|id| id.to_string());
            json!({
                "drops": drops,
                "dropped_exp": experience,
                "keep_inventory": kept,
                "message": component_json(message),
                "cause": blame.map_or(cause, |blame| blame.cause),
                "by": blame.and_then(|blame| id(blame.by)),
                "direct": blame.and_then(|blame| id(blame.direct)),
            })
        }) else {
            return death;
        };
        death.cancelled = answer.cancelled;
        if let Some(keep) = answer.flag("keep_inventory") {
            death.keep_inventory = keep;
        }
        if let Some(keep) = answer.flag("keep_level") {
            death.keep_level = keep;
        }
        if let Some(experience) = answer.whole("dropped_exp") {
            death.experience = experience.max(0);
        }
        if let Some(drops) = answer.items("drops") {
            death.drops = drops;
        }
        if let Some(message) = answer.message("message") {
            death.message = message;
        }
        death.new_level = answer.whole("new_level").unwrap_or(0).max(0);
        death
    }
}

/// What is left of the death of a player after the plugins heard of it.
#[derive(Clone, Debug, Default)]
pub(super) struct Death {
    pub cancelled: bool,
    pub drops: Vec<ItemStack>,
    pub experience: i32,
    pub keep_inventory: bool,
    pub keep_level: bool,
    pub new_level: i32,
    pub message: Option<PlainText>,
}

/// What a plugin made of a broken block.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Broken {
    pub experience: Option<i32>,
    pub no_items: bool,
}
