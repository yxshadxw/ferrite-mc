//! What plugins read of the players, and the changes they make to them.
//!
//! A region leaves a copy of what plugins ask for about its players at the end of each tick and
//! before each event, in a cell of the player that no other region touches. Without a plugin host
//! that reads players nothing is copied.

use std::sync::{Arc, LazyLock, Mutex, PoisonError, RwLock, Weak};

use ferrite_entity::effect::MobEffectInstance;
use ferrite_inventory::PlayerInventory;
use ferrite_item::ItemStack;
use ferrite_net::game::packet;
use ferrite_protocol::VarInt;
use ferrite_protocol::packets::play::{SetHealth, SetHeldSlot};
use serde_json::{Value, json};
use uuid::Uuid;

use super::fx::FxMap;
use super::plugin_menus::Window;
use super::region::{Player, plugin_world_name};
use crate::plugin_host::{item_json, item_of};

#[derive(Clone, Debug, Default, PartialEq)]
struct View {
    world: Option<super::WorldId>,
    pos: [f64; 3],
    yaw: f32,
    pitch: f32,
    velocity: [f64; 3],
    ground: bool,
    mode: i32,
    health: f32,
    max_health: f32,
    absorption: f32,
    food: i32,
    saturation: f32,
    exhaustion: f32,
    level: i32,
    progress: f32,
    total: i32,
    fire: i32,
    air: i32,
    freeze: i32,
    fall: f64,
    slot: usize,
    sneaking: bool,
    sprinting: bool,
    swimming: bool,
    gliding: bool,
    flying: bool,
    may_fly: bool,
    blocking: bool,
    sleeping: Option<[i32; 3]>,
    spawn: Option<(super::Dimension, [i32; 3])>,
    effects: Vec<MobEffectInstance>,
    /// The inventory, and which state of it this is.
    inventory: Option<(u64, PlayerInventory)>,
    window: Option<Window>,
    cursor: ItemStack,
    ender: Vec<ItemStack>,
    /// The number of the last change of a plugin that is in here.
    applied: u64,
}

#[derive(Default)]
struct Cell {
    view: Mutex<View>,
    /// What plugins did to the items and the window of the player, for the region to apply as
    /// soon as it goes on with them.
    changes: Mutex<Changes>,
}

#[derive(Default)]
struct Changes {
    waiting: Vec<Value>,
    /// How many there were since the login.
    count: u64,
}

/// The cells of the players online. Only a login and a plugin's read look in here.
static CELLS: LazyLock<RwLock<FxMap<Uuid, Weak<Cell>>>> = LazyLock::new(Default::default);

/// A player's own cell, once there is something in it.
#[derive(Default)]
pub struct Shown {
    cell: Option<Arc<Cell>>,
    /// How many of the changes in it the player has.
    applied: u64,
}

impl Player {
    fn change_slot(&mut self, slot: usize, old: &ItemStack, new: ItemStack) {
        let (stays, rest) = changed(self.inventory.get(slot), old, new);
        self.inventory.set(slot, stays);
        if !rest.is_empty() {
            // What finds no room is lost, as it would be on top of a full stack.
            let _ = self.inventory.place_back(rest);
        }
    }

    /// Leaves the present state of the player for plugins to read.
    pub(super) fn show(&mut self) {
        if self
            .plugins
            .as_deref()
            .is_some_and(|plugins| plugins.reads_players())
        {
            self.look.shown.cell.get_or_insert_with(|| {
                let cell = Arc::default();
                let mut cells = CELLS.write().unwrap_or_else(PoisonError::into_inner);
                cells.retain(|_, cell| cell.strong_count() > 0);
                cells.insert(self.uuid, Arc::downgrade(&cell));
                cell
            });
            self.show_again();
        }
    }

    /// The same in the middle of a tick, for the plugins about to hear of an event.
    pub(super) fn show_again(&self) {
        let Some(cell) = &self.look.shown.cell else {
            return;
        };
        let (window, cursor) = self.window();
        let mut view = cell.view.lock().unwrap_or_else(PoisonError::into_inner);
        let mut effects = std::mem::take(&mut view.effects);
        effects.clear();
        effects.extend(self.effects.iter().cloned());
        let mut ender = std::mem::take(&mut view.ender);
        if ender != self.ender_items() {
            ender = self.ender_items().to_vec();
        }
        let granted = self.look.granted.as_ref();
        let revision = self.inventory.revision();
        let inventory = view
            .inventory
            .take()
            .filter(|(seen, _)| *seen == revision)
            .unwrap_or_else(|| (revision, self.inventory.clone()));
        *view = View {
            world: Some(self.world_id),
            pos: self.pos,
            yaw: self.yaw,
            pitch: self.pitch,
            velocity: self.velocity,
            ground: self.ground,
            mode: self.gamemode,
            health: self.survival.health,
            max_health: self.survival.max_health,
            absorption: self.survival.absorption,
            food: self.survival.food.food,
            saturation: self.survival.food.saturation,
            exhaustion: self.survival.food.exhaustion,
            level: self.experience_level,
            progress: self.experience_progress,
            total: self.experience_total,
            fire: self.survival.fire_ticks,
            air: self.survival.air,
            freeze: self.survival.freeze_ticks,
            fall: self.survival.fall_distance,
            slot: self.inventory.selected_slot(),
            sneaking: self.sneaking,
            sprinting: self.survival.sprinting,
            swimming: self.swimming,
            gliding: self.gliding,
            flying: self.flying,
            may_fly: matches!(self.gamemode, 1 | 3)
                || granted.is_some_and(|granted| granted.flags & 0x04 != 0),
            blocking: self.blocking,
            sleeping: self.sleeping,
            spawn: self.spawn,
            effects,
            inventory: Some(inventory),
            window,
            cursor,
            ender,
            applied: self.look.shown.applied,
        };
    }

    /// Applies what plugins did to the items and the window since the last time.
    pub(super) fn take_changes(&mut self) {
        let Some(cell) = &self.look.shown.cell else {
            return;
        };
        let (changes, count) = {
            let mut changes = cell.changes.lock().unwrap_or_else(PoisonError::into_inner);
            (std::mem::take(&mut changes.waiting), changes.count)
        };
        for change in changes {
            self.change(&change);
        }
        self.look.shown.applied = count;
    }

    /// Applies what a plugin changed, by the names [`read`] uses.
    pub(super) fn change(&mut self, change: &Value) {
        let number = |name: &str| change.get(name).and_then(Value::as_f64);
        let whole = |name: &str| number(name).map(|value| value as i32);
        let survival = &mut self.survival;
        if let Some(health) = number("health") {
            survival.health = (health as f32).clamp(0.0, survival.max_health);
        }
        if let Some(absorption) = number("absorption") {
            survival.absorption = (absorption as f32).max(0.0);
        }
        if let Some(food) = whole("food") {
            survival.food.food = food.clamp(0, 20);
        }
        if let Some(saturation) = number("saturation") {
            survival.food.saturation = (saturation as f32).clamp(0.0, survival.food.food as f32);
        }
        if let Some(exhaustion) = number("exhaustion") {
            survival.food.exhaustion = (exhaustion as f32).max(0.0);
        }
        if let Some(fire) = whole("fire") {
            survival.fire_ticks = fire;
        }
        if let Some(air) = whole("air") {
            survival.air = air;
        }
        if let Some(freeze) = whole("freeze") {
            survival.freeze_ticks = freeze.max(0);
        }
        if let Some(fall) = number("fall") {
            survival.fall_distance = fall.max(0.0);
        }
        if ["health", "food", "saturation"]
            .iter()
            .any(|name| change.get(name).is_some())
        {
            let _ = self.outbound.send(packet(&SetHealth {
                health: self.survival.health,
                food: VarInt(self.survival.food.food),
                saturation: self.survival.food.saturation,
            }));
        }
        if let Some(gliding) = change.get("gliding").and_then(Value::as_bool) {
            self.gliding = gliding;
        }
        if let Some(sprinting) = change.get("sprinting").and_then(Value::as_bool) {
            self.survival.sprinting = sprinting;
        }
        if let Some(most) = number("max_health").filter(|most| *most > 0.0) {
            self.survival.base_max_health = most as f32;
            self.refresh_attributes();
        }
        if let Some(spawn) = change.get("spawn") {
            let world = spawn.get("world").and_then(Value::as_str);
            let at = serde_json::from_value(spawn.get("at").cloned().unwrap_or_default());
            self.spawn = world.and_then(super::Dimension::from_key).zip(at.ok());
            self.spawn_forced = self.spawn.is_some();
        }
        if let Some(slots) = change.get("slots").and_then(Value::as_object) {
            for (slot, change) in slots {
                if let Ok(slot) = slot.parse::<usize>()
                    && slot < ferrite_inventory::SIZE
                {
                    let old = change.get("was").and_then(item_of).unwrap_or_default();
                    let new = change.get("now").and_then(item_of).unwrap_or_default();
                    self.change_slot(slot, &old, new);
                }
            }
            self.sync_containers();
        }
        if let Some(window) = change.get("window") {
            self.change_window(window);
        }
        if let Some(ender) = change.get("ender") {
            self.change_ender(ender.get("slots"));
        }
        if let Some(open) = change.get("open") {
            self.open_for_plugin(open);
        }
        if let Some(slot) = whole("slot").filter(|slot| (0..9).contains(slot)) {
            self.inventory.selected = slot as usize;
            let _ = self
                .outbound
                .send(packet(&SetHeldSlot { slot: VarInt(slot) }));
        }
    }
}

/// What a slot that holds `there` holds after a plugin made `new` out of `old` in it, and what has
/// to go elsewhere. The server may have used or added to the stack since the plugin saw it, so a
/// changed count counts as the difference it makes.
pub(super) fn changed(
    there: &ItemStack,
    old: &ItemStack,
    new: ItemStack,
) -> (ItemStack, ItemStack) {
    let same = |one: &ItemStack, other: &ItemStack| {
        one.is_empty() || other.is_empty() || one.is_same_item_same_components(other)
    };
    if there == old || !same(old, &new) || (old.is_empty() && new.is_empty()) {
        return (new, ItemStack::empty());
    }
    let more = new.count - old.count;
    let kind = if new.is_empty() { old } else { &new };
    let with = |count: i32| {
        let mut stack = kind.clone();
        stack.count = count;
        if count > 0 { stack } else { ItemStack::empty() }
    };
    if same(there, kind) {
        let most = kind.max_stack_size();
        let all = there.count + more;
        return (
            with(all.min(most.max(there.count))),
            with(all - most.max(there.count)),
        );
    }
    (there.clone(), with(more))
}

fn cell(player: Uuid) -> Option<Arc<Cell>> {
    let cells = CELLS.read().unwrap_or_else(PoisonError::into_inner);
    cells.get(&player).and_then(Weak::upgrade)
}

/// Leaves a change for [`Player::take_changes`] and returns its number; hands it back when the
/// player is not in a region yet.
pub(crate) fn change_soon(player: Uuid, change: Value) -> Result<u64, Value> {
    let Some(cell) = cell(player) else {
        return Err(change);
    };
    let mut changes = cell.changes.lock().unwrap_or_else(PoisonError::into_inner);
    changes.waiting.push(change);
    changes.count += 1;
    Ok(changes.count)
}

/// What is in the ender chest of a player; `null` when they are not online.
pub(crate) fn ender(player: Uuid) -> Value {
    let Some(cell) = cell(player) else {
        return Value::Null;
    };
    let view = cell.view.lock().unwrap_or_else(PoisonError::into_inner);
    let items = view.ender.iter().enumerate();
    items
        .filter(|(_, item)| !item.is_empty())
        .map(|(slot, item)| (slot.to_string(), item_json(item)))
        .collect::<serde_json::Map<_, _>>()
        .into()
}

/// The state of a player for a plugin; `null` when they are not online.
pub(crate) fn read(player: Uuid, seen: Option<i64>) -> Value {
    let Some(cell) = cell(player) else {
        return Value::Null;
    };
    let view = cell
        .view
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let effects: Vec<_> = view
        .effects
        .iter()
        .map(|one| {
            json!({
                "effect": one.effect,
                "amplifier": one.amplifier,
                "duration": one.duration,
                "ambient": one.ambient,
                "particles": one.visible,
                "icon": one.show_icon,
            })
        })
        .collect();
    let inventory = view
        .inventory
        .as_ref()
        .filter(|(revision, _)| seen != Some(*revision as i64))
        .map(|(revision, inventory)| {
            let slots: serde_json::Map<_, _> = (0..ferrite_inventory::SIZE)
                .filter(|slot| !inventory.get(*slot).is_empty())
                .map(|slot| (slot.to_string(), item_json(inventory.get(slot))))
                .collect();
            json!({"revision": revision, "slots": slots})
        });
    json!({
        "inventory": inventory,
        "world": view.world.map(plugin_world_name),
        "at": view.pos,
        "turn": [view.yaw, view.pitch],
        "velocity": view.velocity,
        "ground": view.ground,
        "gamemode": view.mode,
        "health": view.health,
        "max_health": view.max_health,
        "absorption": view.absorption,
        "food": view.food,
        "saturation": view.saturation,
        "exhaustion": view.exhaustion,
        "level": view.level,
        "progress": view.progress,
        "total": view.total,
        "fire": view.fire,
        "air": view.air,
        "freeze": view.freeze,
        "fall": view.fall,
        "slot": view.slot,
        "sneaking": view.sneaking,
        "sprinting": view.sprinting,
        "swimming": view.swimming,
        "gliding": view.gliding,
        "flying": view.flying,
        "may_fly": view.may_fly,
        "blocking": view.blocking,
        "sleeping": view.sleeping,
        "spawn": view.spawn.map(|(dimension, at)| json!({"world": dimension.key(), "at": at})),
        "effects": effects,
        "window": view.window.as_ref().map(Window::json),
        "cursor": item_json(&view.cursor),
        "applied": view.applied,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stack(name: &str, count: i32) -> ItemStack {
        let mut stack = ItemStack::from_name(name).unwrap();
        stack.count = count;
        stack
    }

    #[test]
    fn a_plugin_and_the_server_both_take_from_a_stack() {
        let (dirt, none) = (|count| stack("minecraft:dirt", count), ItemStack::empty);
        // The plugin saw 10 and left 9; the server used another one meanwhile.
        assert_eq!(changed(&dirt(9), &dirt(10), dirt(9)), (dirt(8), none()));
        assert_eq!(changed(&dirt(10), &dirt(10), dirt(9)), (dirt(9), none()));
        assert_eq!(changed(&none(), &dirt(1), none()), (none(), none()));
        assert_eq!(changed(&none(), &dirt(1), dirt(3)), (dirt(2), none()));
        assert_eq!(changed(&dirt(64), &dirt(60), dirt(64)), (dirt(64), dirt(4)));
    }

    #[test]
    fn a_plugin_puts_something_else_into_a_slot() {
        let (dirt, sword) = (stack("minecraft:dirt", 5), stack("minecraft:iron_sword", 1));
        let none = ItemStack::empty;
        assert_eq!(
            changed(&dirt, &dirt, sword.clone()),
            (sword.clone(), none())
        );
        // The player put a sword there meanwhile: they keep it and get the dirt as well.
        assert_eq!(changed(&sword, &none(), dirt.clone()), (sword, dirt));
    }
}
