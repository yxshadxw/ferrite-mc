//! Open windows as plugins see them, change them and make their own.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError, RwLock};

use ferrite_inventory::{ClickInput, FurnaceKind, Menu, MenuKind};
use ferrite_item::ItemStack;
use ferrite_nbt::Compound;
use ferrite_net::game::{Outbound, packet};
use ferrite_protocol::VarInt;
use ferrite_protocol::packets::play::{
    ClientboundContainerClose, ContainerSetData, OpenTitledScreen,
};
use ferrite_protocol::types::PlainText;
use serde_json::{Map, Value, json};

use super::container::{OpenAt, crafter, emit};
use super::fx::FxMap;
use super::plugin_events::{self, component_json};
use super::region::{Player, plugin_world_name};
use super::{WorldId, block_container};
use crate::plugin_host::{item_json, item_of};

/// The items of an inventory a plugin made. Everyone who looks into it shares them.
#[derive(Debug, Default)]
struct Items {
    slots: Vec<ItemStack>,
    revision: i64,
}

/// An inventory a plugin made, by the number the plugin side gave it.
#[derive(Clone, Debug)]
pub struct Made {
    id: i64,
    items: Arc<Mutex<Items>>,
}

impl PartialEq for Made {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

/// Only opening a window and what plugins read and write themselves look in here.
static MADE: LazyLock<RwLock<FxMap<i64, Made>>> = LazyLock::new(Default::default);

/// Tells the windows apart. Those that plugins open have negative numbers of their own, and the
/// inventory of the player is 0.
static OPENED: AtomicI64 = AtomicI64::new(1);

pub(super) fn next_token() -> i64 {
    OPENED.fetch_add(1, Ordering::Relaxed)
}

impl Made {
    fn find(id: i64) -> Option<Self> {
        let made = MADE.read().unwrap_or_else(PoisonError::into_inner);
        made.get(&id).cloned()
    }

    fn with<R>(&self, work: impl FnOnce(&mut Items) -> R) -> R {
        work(&mut self.items.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Shows what is in it now.
    pub(super) fn load(&self, into: &mut [ItemStack]) {
        self.with(|items| {
            for (shown, item) in into.iter_mut().zip(&items.slots) {
                if shown != item {
                    shown.clone_from(item);
                }
            }
        });
    }

    /// Takes over the slots a player changed, and no others.
    pub(super) fn store(&self, before: &[ItemStack], after: &[ItemStack]) {
        self.with(|items| {
            let slots = items.slots.iter_mut().zip(before).zip(after);
            for ((slot, before), after) in slots {
                if before != after {
                    slot.clone_from(after);
                    items.revision += 1;
                }
            }
        });
    }
}

/// `was` and `now` of each slot a plugin changed.
fn changes(slots: Option<&Value>) -> impl Iterator<Item = (usize, ItemStack, ItemStack)> + '_ {
    let slots = slots.and_then(Value::as_object).into_iter().flatten();
    slots.filter_map(|(slot, change)| {
        let item = |name: &str| change.get(name).and_then(item_of);
        Some((
            slot.parse().ok()?,
            item("was").unwrap_or_default(),
            item("now")?,
        ))
    })
}

/// Changes one of several slots, and finds room for what does not fit there any more.
fn change_slot(slots: &mut [ItemStack], slot: usize, was: &ItemStack, now: ItemStack) {
    let Some(there) = slots.get(slot) else {
        return;
    };
    let (stays, rest) = super::player_view::changed(there, was, now);
    slots[slot] = stays;
    if !rest.is_empty()
        && let Some(free) = slots.iter_mut().find(|slot| slot.is_empty())
    {
        *free = rest;
    }
}

fn filled<'a>(items: impl IntoIterator<Item = &'a ItemStack>) -> Map<String, Value> {
    let items = items.into_iter().enumerate();
    let items = items.filter(|(_, item)| !item.is_empty());
    items
        .map(|(slot, item)| (slot.to_string(), item_json(item)))
        .collect()
}

/// The inventory `id` with these slots from now on.
pub(crate) fn make(id: i64, size: usize, slots: Option<&Value>) {
    let mut items = vec![ItemStack::empty(); size.min(54)];
    for (slot, _, now) in changes(slots) {
        if let Some(there) = items.get_mut(slot) {
            *there = now;
        }
    }
    let items = Items {
        slots: items,
        revision: 0,
    };
    let items = Arc::new(Mutex::new(items));
    let mut made = MADE.write().unwrap_or_else(PoisonError::into_inner);
    made.insert(id, Made { id, items });
}

/// What is in an inventory, unless that is still revision `seen`.
pub(crate) fn made(id: i64, seen: Option<i64>) -> Value {
    Made::find(id).map_or(Value::Null, |made| {
        made.with(|items| {
            if seen == Some(items.revision) {
                return Value::Null;
            }
            json!({"revision": items.revision, "slots": filled(&items.slots)})
        })
    })
}

pub(crate) fn change_made(id: i64, slots: Option<&Value>) {
    let changes: Vec<_> = changes(slots).collect();
    if let Some(made) = Made::find(id) {
        made.with(|items| {
            for (slot, was, now) in changes {
                change_slot(&mut items.slots, slot, &was, now);
            }
            items.revision += 1;
        });
    }
}

/// The plugin side dropped the inventory. Who still looks into it keeps it.
pub(crate) fn forget(id: i64) {
    let mut made = MADE.write().unwrap_or_else(PoisonError::into_inner);
    made.remove(&id);
}

/// What a block holds, and what it is. `None` for a block without an inventory.
pub(crate) fn block_items(name: &str, data: Option<&Compound>) -> Option<Value> {
    let size = block_container::command_slots(name)?;
    let items = data.map(|data| block_container::slots_of(data, name));
    let slots = items.map(|items| filled(&items)).unwrap_or_default();
    Some(json!({"block": name, "size": size, "slots": slots}))
}

/// Changes the slots of a block. For the region that owns it.
pub(super) fn change_block_items(
    source: &super::anvil::AnvilChunkSource,
    at: [i32; 3],
    slots: &Value,
) {
    let Some(name) = super::container::block_name(source, at) else {
        return;
    };
    let mut items = block_container::load_command_slots(source, at, name);
    change_slots(&mut items, Some(slots));
    block_container::store_command_slots(source, at, name, &items);
}

pub(super) fn change_slots(items: &mut [ItemStack], slots: Option<&Value>) {
    for (slot, was, now) in changes(slots) {
        change_slot(items, slot, &was, now);
    }
}

/// An open window as [`super::player_view`] keeps it for plugins.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Window {
    token: i64,
    kind: MenuKind,
    title: String,
    world: WorldId,
    at: Option<OpenAt>,
    /// The slots above those of the player, unless a block or a plugin's inventory has them.
    items: Option<Vec<ItemStack>>,
    /// The levels an anvil asks for.
    cost: i32,
    /// The name typed into an anvil.
    name: String,
}

impl Window {
    /// The recipe that makes what a crafting grid makes now.
    fn recipe(&self) -> Option<String> {
        let width = match self.kind {
            MenuKind::Inventory => 2,
            MenuKind::Crafting => 3,
            _ => return None,
        };
        let grid = self.items.as_ref()?.get(1..)?;
        crafter().recipe_id(grid, width)
    }

    pub(super) fn json(&self) -> Value {
        let mut at = Map::new();
        let blocks: &[[i32; 3]] = match &self.at {
            Some(OpenAt::Inventory(opened)) => &opened.parts,
            Some(
                OpenAt::Table(at)
                | OpenAt::Furnace(at)
                | OpenAt::BrewingStand(at)
                | OpenAt::Beacon(at)
                | OpenAt::Lectern(at)
                | OpenAt::Anvil(at)
                | OpenAt::Crafter(at)
                | OpenAt::EnderChest(Some(at))
                | OpenAt::Block(at, _),
            ) => std::slice::from_ref(at),
            Some(OpenAt::Animal(entity) | OpenAt::Trader(entity) | OpenAt::EntityChest(entity)) => {
                at.insert("entity".into(), entity.to_string().into());
                &[]
            }
            Some(OpenAt::Made(made)) => {
                at.insert("made".into(), made.id.into());
                &[]
            }
            Some(OpenAt::EnderChest(None)) | None => &[],
        };
        if !blocks.is_empty() {
            at.insert("blocks".into(), json!(blocks));
        }
        let title = if PlainText(self.title.clone()).is_component() {
            component_json(&PlainText(self.title.clone()))
        } else {
            Some(json!({"translate": self.title}).to_string())
        };
        json!({
            "token": self.token,
            "type": inventory_type(self.kind, self.at.as_ref()),
            "title": title,
            "world": plugin_world_name(self.world),
            "at": at,
            "size": self.items.as_ref().map(Vec::len),
            "items": self.items.as_ref().map(filled),
            "cost": self.cost,
            "name": self.name,
            "recipe": self.recipe(),
        })
    }
}

/// Bukkit's `InventoryType` of a window.
fn inventory_type(kind: MenuKind, at: Option<&OpenAt>) -> &'static str {
    match kind {
        MenuKind::Inventory => "CRAFTING",
        MenuKind::Crafting => "WORKBENCH",
        MenuKind::Crafter => "CRAFTER",
        MenuKind::Generic { .. } => match at {
            Some(OpenAt::Inventory(opened)) if opened.block == "minecraft:barrel" => "BARREL",
            Some(OpenAt::EnderChest(_)) => "ENDER_CHEST",
            _ => "CHEST",
        },
        MenuKind::ShulkerBox => "SHULKER_BOX",
        MenuKind::Hopper => "HOPPER",
        MenuKind::Dispenser => match at {
            Some(OpenAt::Inventory(opened)) if opened.block == "minecraft:dropper" => "DROPPER",
            _ => "DISPENSER",
        },
        MenuKind::Furnace(FurnaceKind::Furnace) => "FURNACE",
        MenuKind::Furnace(FurnaceKind::BlastFurnace) => "BLAST_FURNACE",
        MenuKind::Furnace(FurnaceKind::Smoker) => "SMOKER",
        MenuKind::Anvil => "ANVIL",
        MenuKind::Enchanting => "ENCHANTING",
        MenuKind::Grindstone => "GRINDSTONE",
        MenuKind::Stonecutter => "STONECUTTER",
        MenuKind::Smithing => "SMITHING",
        MenuKind::Loom => "LOOM",
        MenuKind::Cartography => "CARTOGRAPHY",
        MenuKind::BrewingStand => "BREWING",
        MenuKind::Beacon => "BEACON",
        MenuKind::Lectern => "LECTERN",
        MenuKind::Merchant => "MERCHANT",
        // What a plugin made it as is known where it was made.
        MenuKind::Horse { .. } | MenuKind::Shown { .. } => "CHEST",
    }
}

/// The window for an inventory of this type that a plugin made. Whatever station it looks like,
/// it only holds what is put into it.
fn made_menu(kind: &str, size: usize, window: i32) -> Option<Menu> {
    let (menu, slots) = match kind {
        "HOPPER" => return Some(Menu::hopper(window)),
        "DISPENSER" | "DROPPER" => return Some(Menu::dispenser(window)),
        "SHULKER_BOX" => return Some(Menu::shulker_box(window)),
        "WORKBENCH" | "CRAFTING" => ("crafting", 10),
        "CRAFTER" => ("crafter_3x3", 9),
        "FURNACE" => ("furnace", 3),
        "BLAST_FURNACE" => ("blast_furnace", 3),
        "SMOKER" => ("smoker", 3),
        "ANVIL" => ("anvil", 3),
        "ENCHANTING" => ("enchantment", 2),
        "GRINDSTONE" => ("grindstone", 3),
        "STONECUTTER" => ("stonecutter", 2),
        "SMITHING" => ("smithing", 4),
        "LOOM" => ("loom", 4),
        "CARTOGRAPHY" => ("cartography_table", 3),
        "BREWING" => ("brewing_stand", 5),
        "BEACON" => ("beacon", 1),
        "MERCHANT" => ("merchant", 3),
        _ if size > 0 && size <= 54 => {
            return Some(Menu::generic(window, size.div_ceil(9) as u8));
        }
        _ => return None,
    };
    Some(Menu::shown(window, menu, slots))
}

/// The window of a station that works, without a block.
fn station_menu(kind: &str, window: i32) -> Option<Menu> {
    Some(match kind {
        "WORKBENCH" | "CRAFTING" => Menu::crafting(window),
        "ANVIL" => Menu::anvil(window),
        "ENCHANTING" => Menu::enchanting(window),
        "GRINDSTONE" => Menu::grindstone(window),
        "STONECUTTER" => Menu::stonecutter(window),
        "SMITHING" => Menu::smithing(window),
        "LOOM" => Menu::loom(window),
        "CARTOGRAPHY" => Menu::cartography(window),
        _ => return None,
    })
}

/// How many slots of a window lie above those of the player.
fn top(menu: &Menu) -> usize {
    match menu.kind() {
        MenuKind::Inventory => 5,
        _ => menu.len().saturating_sub(36),
    }
}

/// Bukkit's `ClickType` of a click.
fn click_type(input: ClickInput, button: i8, slot: i16) -> &'static str {
    match (input, button) {
        (ClickInput::Pickup, 1) if slot == -1 => "WINDOW_BORDER_RIGHT",
        (ClickInput::Pickup, _) if slot == -1 => "WINDOW_BORDER_LEFT",
        (ClickInput::Pickup, 1) => "RIGHT",
        (ClickInput::Pickup, _) => "LEFT",
        (ClickInput::QuickMove, 1) => "SHIFT_RIGHT",
        (ClickInput::QuickMove, _) => "SHIFT_LEFT",
        (ClickInput::Swap, 40) => "SWAP_OFFHAND",
        (ClickInput::Swap, _) => "NUMBER_KEY",
        (ClickInput::Clone, _) => "MIDDLE",
        (ClickInput::Throw, 1) if slot < 0 => "RIGHT",
        (ClickInput::Throw, _) if slot < 0 => "LEFT",
        (ClickInput::Throw, 1) => "CONTROL_DROP",
        (ClickInput::Throw, _) => "DROP",
        (ClickInput::PickupAll, _) => "DOUBLE_CLICK",
        (ClickInput::QuickCraft, _) => "UNKNOWN",
    }
}

impl Player {
    fn listened(&self, event: &str) -> bool {
        self.plugins
            .as_deref()
            .is_some_and(|plugins| plugins.listens(event))
    }

    /// The open window for plugins, and what the player holds with the mouse.
    pub(super) fn window(&self) -> (Option<Window>, ItemStack) {
        let menu = self.menus.open.as_ref().unwrap_or(&self.menus.inventory);
        let carried = menu.carried().clone();
        let own = menu.kind() == MenuKind::Inventory;
        if own && menu.grid().iter().all(ItemStack::is_empty) {
            return (None, carried);
        }
        let at = self.menus.open_at.clone().filter(|_| !own);
        let elsewhere = matches!(at, Some(OpenAt::Inventory(_) | OpenAt::Made(_)));
        let items = (!elsewhere).then(|| {
            (0..top(menu))
                .map(|slot| menu.slot(&self.inventory, slot).clone())
                .collect()
        });
        let window = Window {
            token: if own { 0 } else { self.menus.token },
            kind: menu.kind(),
            title: self.menus.title.clone(),
            world: self.world_id,
            at,
            items,
            cost: menu.anvil_cost(),
            name: menu.rename_text().to_owned(),
        };
        (Some(window), carried)
    }

    /// `InventoryOpenEvent` for the window about to be shown. Returns the title a plugin gave
    /// it, or `None` when no plugin lets the player look.
    pub(super) fn may_open(&mut self) -> Option<Option<String>> {
        let answer = self.ask("inventory_open", || json!({}));
        self.take_changes();
        match answer {
            None => Some(None),
            Some(answer) if answer.cancelled => None,
            Some(answer) => Some(answer.message("title").flatten().map(|title| title.0)),
        }
    }

    /// `InventoryClickEvent`; what plugins changed in the window meanwhile is already there.
    pub(super) fn may_click(&mut self, input: ClickInput, button: i8, slot: i16) -> bool {
        let answer = self.ask("inventory_click", || {
            json!({
                "slot": slot,
                "click": click_type(input, button, slot),
                "button": if input == ClickInput::Swap { i32::from(button) } else { -1 },
            })
        });
        self.take_changes();
        answer.is_none_or(|answer| !answer.cancelled)
    }

    pub(super) fn drags_matter(&self) -> bool {
        self.listened("inventory_drag")
    }

    /// `InventoryDragEvent`. Plugins still see the window as it was `before`; `after` is what
    /// they decide about.
    pub(super) fn may_drag(&mut self, button: i8, before: (&[ItemStack], &ItemStack)) -> bool {
        let menu = self.menus.open.as_ref().unwrap_or(&self.menus.inventory);
        let after = menu.items(&self.inventory);
        let changed: Map<_, _> = (after.iter().enumerate())
            .filter(|(slot, item)| before.0.get(*slot) != Some(*item))
            .map(|(slot, item)| (slot.to_string(), item_json(item)))
            .collect();
        if changed.is_empty() {
            return true;
        }
        let carried = menu.carried().clone();
        let answer = plugin_events::ask(
            self.plugins.as_deref(),
            self.plugin_event_errors,
            "inventory_drag",
            || {
                json!({
                    "player_uuid": self.uuid.to_string(),
                    "single": (i32::from(button) >> 2) & 3 == 1,
                    "slots": changed,
                    "old_cursor": item_json(before.1),
                    "cursor": item_json(&carried),
                })
            },
        );
        let Some(answer) = answer else {
            return true;
        };
        if answer.cancelled {
            return false;
        }
        if let Some(cursor) = answer.item("cursor") {
            self.menus.current().set_carried(cursor);
        }
        self.take_changes();
        true
    }

    /// `InventoryCreativeEvent`: what the player puts into a slot, if anything.
    pub(super) fn may_create(&mut self, slot: i16, item: ItemStack) -> Option<ItemStack> {
        let answer = self.ask(
            "inventory_creative",
            || json!({"slot": slot, "item": item_json(&item)}),
        );
        self.take_changes();
        match answer {
            None => Some(item),
            Some(answer) if answer.cancelled => None,
            Some(answer) => Some(answer.item("item").unwrap_or(item)),
        }
    }

    /// `InventoryCloseEvent`, while the window still has everything in it.
    pub(super) fn tell_closing(&self, reason: &'static str) {
        if self.listened("inventory_close") {
            let window = self.window().0.map(|window| window.json());
            self.tell(
                "inventory_close",
                || json!({"window": window, "reason": reason}),
            );
        }
    }

    /// `PrepareItemCraftEvent` and its kin, once the window makes something out of other items.
    pub(super) fn prepare(&mut self) {
        if !self.listened("inventory_prepare") {
            return;
        }
        let menu = self.menus.open.as_ref().unwrap_or(&self.menus.inventory);
        let result = match menu.kind() {
            MenuKind::Inventory | MenuKind::Crafting => 0,
            MenuKind::Anvil | MenuKind::Grindstone | MenuKind::Cartography => 2,
            MenuKind::Smithing | MenuKind::Loom => 3,
            MenuKind::Stonecutter => 1,
            _ => return,
        };
        let mut from: Vec<_> = (0..top(menu))
            .filter(|slot| *slot != result)
            .map(|slot| menu.slot(&self.inventory, slot).clone())
            .collect();
        // The name typed into an anvil counts as well.
        let name = menu.rename_text().to_owned();
        if from.iter().all(ItemStack::is_empty) {
            from.clear();
        }
        if self.menus.prepared.0 == from && self.menus.prepared.1 == name {
            return;
        }
        let nothing = from.is_empty();
        self.menus.prepared = (from, name.clone());
        if nothing {
            return;
        }
        self.ask("inventory_prepare", || json!({"name": name}));
        self.take_changes();
    }

    /// Opens an inventory a plugin made, or a station with items from a plugin in it.
    pub(super) fn open_for_plugin(&mut self, open: &Value) {
        let kind = open.get("type").and_then(Value::as_str).unwrap_or("CHEST");
        let whole = |name: &str| open.get(name).and_then(Value::as_i64);
        let (Some(token), Some(size)) = (whole("token"), whole("size")) else {
            return;
        };
        let title = open.get("title").and_then(Value::as_str).unwrap_or("");
        // An inventory a plugin made, one that is in the world, or else a station that works.
        let block = open
            .get("block")
            .and_then(|at| serde_json::from_value(at.clone()).ok())
            .zip(self.source.as_ref())
            .and_then(|(at, source)| block_container::at(source, at));
        let at = match (whole("made").and_then(Made::find), block) {
            (Some(made), _) => Some(OpenAt::Made(made)),
            (_, Some(opened)) => Some(OpenAt::Inventory(opened)),
            _ if kind == "ENDER_CHEST" => Some(OpenAt::EnderChest(None)),
            _ => None,
        };
        let menu = match at {
            Some(_) => made_menu(kind, size as usize, 0),
            None => station_menu(kind, 0),
        };
        let Some(mut menu) = menu else {
            return;
        };
        self.open_window(
            |window| {
                menu.set_container_id(window);
                menu
            },
            &PlainText::rich(title).0,
            at,
            Some(token),
        );
        if self.menus.token == token && self.menus.open_at.is_none() {
            self.grant_infinite_materials();
        }
    }

    /// Applies what a plugin did to the open window.
    pub(super) fn change_window(&mut self, change: &Value) {
        let token = change.get("token").and_then(Value::as_i64);
        let here = match &self.menus.open {
            Some(_) => self.menus.token,
            None => 0,
        };
        if token != Some(here) {
            return;
        }
        if change.get("close").is_some() {
            if here != 0 {
                self.close_open_container("PLUGIN");
            } else {
                // The client closes the inventory of the player, or whatever screen it shows.
                let _ = self
                    .outbound
                    .send(packet(&ClientboundContainerClose { window: VarInt(0) }));
                self.close_container("PLUGIN");
            }
            return;
        }
        let maps = self.map_access();
        let before = self.menus.current().container().to_vec();
        for (slot, was, now) in changes(change.get("slots")) {
            let menu = self
                .menus
                .open
                .as_mut()
                .unwrap_or(&mut self.menus.inventory);
            if slot >= top(menu) {
                continue;
            }
            let there = menu.slot(&self.inventory, slot);
            let (stays, mut rest) = super::player_view::changed(there, &was, now);
            match &maps {
                Some(maps) => {
                    menu.set_slot_with_maps(&mut self.inventory, crafter(), maps, slot, stays);
                }
                None => menu.set_slot(&mut self.inventory, crafter(), slot, stays),
            }
            if !rest.is_empty() {
                self.inventory.add(&mut rest, false);
            }
        }
        if let Some(cursor) = change.get("cursor") {
            let item = |name: &str| cursor.get(name).and_then(item_of).unwrap_or_default();
            let menu = self.menus.current();
            let (stays, mut rest) =
                super::player_view::changed(menu.carried(), &item("was"), item("now"));
            menu.set_carried(stays);
            if !rest.is_empty() {
                self.inventory.add(&mut rest, false);
            }
        }
        if let Some(cost) = change.get("cost").and_then(Value::as_i64) {
            self.menus.current().set_anvil_cost(cost as i32);
        }
        self.store_shared(&before);
        self.save_station();
        if let Some(title) = change.get("title").and_then(Value::as_str) {
            self.menus.title = PlainText::rich(title).0;
            self.show_screen();
        }
        if let Some([id, value]) = change
            .get("property")
            .and_then(|property| serde_json::from_value::<[i32; 2]>(property.clone()).ok())
        {
            let window = VarInt(self.menus.current().container_id());
            let _ = self.outbound.send(packet(&ContainerSetData {
                window,
                id: id as i16,
                value: value as i16,
            }));
        }
        if change.get("refresh").is_some() {
            let menu = self.menus.open.as_mut();
            let menu = menu.unwrap_or(&mut self.menus.inventory);
            let full = menu.broadcast_full_state(&self.inventory);
            emit(self, vec![full]);
        }
        self.sync_containers();
    }

    /// What is in the ender chest of the player, also while they look into it.
    /// No menu shows the ender chest, so that `ender_chest` holds what is in it.
    pub(super) fn ender_is_shut(&self) -> bool {
        !matches!(
            (&self.menus.open_at, &self.menus.open),
            (Some(OpenAt::EnderChest(_)), Some(_))
        )
    }

    pub(super) fn ender_items(&self) -> &[ItemStack] {
        match (&self.menus.open_at, &self.menus.open) {
            (Some(OpenAt::EnderChest(_)), Some(menu)) => menu.container(),
            _ => &self.menus.ender_chest,
        }
    }

    pub(super) fn change_ender(&mut self, slots: Option<&Value>) {
        let mut items = self.ender_items().to_vec();
        for (slot, was, now) in changes(slots) {
            change_slot(&mut items, slot, &was, now);
        }
        if let (Some(OpenAt::EnderChest(_)), Some(menu)) =
            (&self.menus.open_at, &mut self.menus.open)
        {
            menu.container_mut().clone_from_slice(&items);
        }
        if items.len() == self.menus.ender_chest.len() {
            self.menus.ender_chest.clone_from_slice(&items);
            self.menus.ender_changes += 1;
        }
        self.sync_containers();
    }

    /// Shows the open window with its title and everything in it.
    pub(super) fn show_screen(&mut self) {
        let Some(menu) = self.menus.open.as_mut() else {
            return;
        };
        let kind = menu.kind().menu_type();
        let Some(kind) =
            kind.and_then(|kind| ferrite_data::registries::id("minecraft:menu", &kind))
        else {
            return;
        };
        let window = VarInt(menu.container_id());
        let screen: Outbound = packet(&OpenTitledScreen {
            window,
            menu: VarInt(kind),
            title: PlainText(self.menus.title.clone()),
        });
        let _ = self.outbound.send(screen);
        let full = menu.broadcast_full_state(&self.inventory);
        let data = menu.broadcast_changes(&self.inventory);
        emit(self, std::iter::once(full).chain(data).collect());
    }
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
    fn a_player_and_a_plugin_use_the_same_inventory() {
        let id = i64::MIN + 7;
        let slots = json!({"0": {"was": null, "now": item_json(&stack("minecraft:dirt", 3))}});
        make(id, 9, Some(&slots));
        let made = Made::find(id).unwrap();
        let mut shown = vec![ItemStack::empty(); 9];
        made.load(&mut shown);
        assert_eq!(shown[0], stack("minecraft:dirt", 3));

        // The player takes the dirt while the plugin puts something into another slot.
        let before = shown.clone();
        shown[0] = ItemStack::empty();
        let slots = json!({"4": {"was": null, "now": item_json(&stack("minecraft:stone", 1))}});
        change_made(id, Some(&slots));
        made.store(&before, &shown);
        made.load(&mut shown);
        assert_eq!(shown[0], ItemStack::empty());
        assert_eq!(shown[4], stack("minecraft:stone", 1));

        let seen = super::made(id, None);
        assert_eq!(
            seen["slots"].as_object().unwrap().keys().next().unwrap(),
            "4"
        );
        assert_eq!(super::made(id, seen["revision"].as_i64()), Value::Null);
        forget(id);
        assert_eq!(super::made(id, None), Value::Null);
    }

    #[test]
    fn clicks_have_the_names_plugins_know() {
        for (input, button, slot, name) in [
            (ClickInput::Pickup, 0, 3, "LEFT"),
            (ClickInput::Pickup, 1, -999, "RIGHT"),
            (ClickInput::Pickup, 0, -1, "WINDOW_BORDER_LEFT"),
            (ClickInput::QuickMove, 1, 3, "SHIFT_RIGHT"),
            (ClickInput::Swap, 40, 3, "SWAP_OFFHAND"),
            (ClickInput::Swap, 4, 3, "NUMBER_KEY"),
            (ClickInput::Throw, 0, 3, "DROP"),
            (ClickInput::Throw, 1, 3, "CONTROL_DROP"),
            (ClickInput::PickupAll, 0, 3, "DOUBLE_CLICK"),
        ] {
            assert_eq!(click_type(input, button, slot), name);
        }
    }

    #[test]
    fn every_inventory_a_plugin_can_make_has_a_window() {
        for (kind, size, shown) in [
            ("CHEST", 54, 54),
            ("BARREL", 27, 27),
            ("HOPPER", 5, 5),
            ("DROPPER", 9, 9),
            ("WORKBENCH", 10, 10),
            ("ANVIL", 3, 3),
            ("LOOM", 4, 4),
            ("BREWING", 5, 5),
        ] {
            assert_eq!(top(&made_menu(kind, size, 1).unwrap()), shown, "{kind}");
        }
    }
}
