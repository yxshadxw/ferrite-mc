//! The contents of chest minecarts, hopper minecarts and chest boats (vanilla `ContainerEntity`).
//!
//! They are kept by entity uuid beside the entity store, so a menu opened by a player, a hopper
//! and the entity save all see one list. An entry lives as long as its vehicle: a menu whose
//! vehicle was destroyed can neither read nor write it back.

use ferrite_item::ItemStack;
use ferrite_nbt::{Compound, Tag};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, MutexGuard};
use uuid::Uuid;

/// `MinecartHopper.getContainerSize`.
pub const HOPPER_SLOTS: usize = 5;
/// `MinecartChest.getContainerSize` and `AbstractChestBoat.getContainerSize`.
pub const CHEST_SLOTS: usize = 27;

#[derive(Debug, Clone, Default)]
struct Entry {
    items: Vec<ItemStack>,
    /// `LootTable` and `LootTableSeed` of a chest nobody has opened yet.
    loot: Option<(String, i64)>,
    /// Where the vehicle was last seen, for the reach of an open menu.
    pos: [f64; 3],
}

static CHESTS: LazyLock<Mutex<HashMap<Uuid, Entry>>> = LazyLock::new(Mutex::default);

fn chests() -> MutexGuard<'static, HashMap<Uuid, Entry>> {
    CHESTS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The slot count of a container vehicle, by entity key; `None` for every other entity.
pub fn slots(name: &str) -> Option<usize> {
    if !ferrite_entity::vehicle::is_chest_vehicle(name) {
        return None;
    }
    Some(if name.ends_with("hopper_minecart") {
        HOPPER_SLOTS
    } else {
        CHEST_SLOTS
    })
}

/// The screen title (`ContainerEntity.getDisplayName`): the entity's own type name.
pub fn title(name: &str) -> String {
    format!(
        "entity.minecraft.{}",
        name.strip_prefix("minecraft:").unwrap_or(name)
    )
}

/// Opens the container of a vehicle: registers it and rolls the loot table of an unopened one
/// (`ContainerEntity.unpackChestVehicleLootTable`). Returns its items and that table.
pub fn open(id: Uuid, size: usize, pos: [f64; 3], seed: u64) -> (Vec<ItemStack>, Option<String>) {
    let table = {
        let mut map = chests();
        let entry = map.entry(id).or_default();
        entry.items.resize(size, ItemStack::empty());
        entry.pos = pos;
        entry.loot.clone()
    };
    let Some((table, _)) = table else {
        return (load(id, size), None);
    };
    // Rolled outside the lock; a table this server does not know is left in place.
    let Ok(rolled) = super::commands_loot::roll_reward_table(&table) else {
        return (load(id, size), None);
    };
    let mut rng = ferrite_entity::Rng::new(seed);
    let mut map = chests();
    let entry = map.entry(id).or_default();
    if entry.loot.take().is_none() {
        return (entry.items.clone(), None);
    }
    super::block_container::fill_free_slots(&mut entry.items, rolled, &mut rng);
    (entry.items.clone(), Some(table))
}

/// The items of `id`, padded to `size` slots.
pub fn load(id: Uuid, size: usize) -> Vec<ItemStack> {
    let mut items = chests()
        .get(&id)
        .map(|entry| entry.items.clone())
        .unwrap_or_default();
    items.resize(size, ItemStack::empty());
    items
}

/// The items of an open container, or `None` once its vehicle is gone.
pub fn contents(id: Uuid) -> Option<Vec<ItemStack>> {
    chests().get(&id).map(|entry| entry.items.clone())
}

/// Writes a menu's contents back, unless the vehicle was destroyed meanwhile.
pub fn store_open(id: Uuid, items: &[ItemStack]) {
    if let Some(entry) = chests().get_mut(&id) {
        entry.items = items.to_vec();
    }
}

/// Runs `f` over the slots of a vehicle in the world (`getChestVehicleItem` and friends).
pub fn with<R>(id: Uuid, size: usize, f: impl FnOnce(&mut [ItemStack]) -> R) -> R {
    let mut map = chests();
    let entry = map.entry(id).or_default();
    entry.items.resize(size, ItemStack::empty());
    f(&mut entry.items)
}

/// Remembers where a vehicle with an entry is.
pub fn moved(id: Uuid, pos: [f64; 3]) {
    if let Some(entry) = chests().get_mut(&id) {
        entry.pos = pos;
    }
}

/// `ContainerEntity.isChestVehicleStillValid`: the vehicle still exists and its box is within
/// the player's entity reach plus four blocks of the eyes.
pub fn still_valid(id: Uuid, eye: [f64; 3], reach: f64) -> bool {
    let map = chests();
    let Some(entry) = map.get(&id) else {
        return false;
    };
    let gap = |axis: usize, low: f64, high: f64| {
        let near = eye[axis].clamp(entry.pos[axis] + low, entry.pos[axis] + high);
        eye[axis] - near
    };
    let (x, y, z) = (gap(0, -0.5, 0.5), gap(1, 0.0, 0.6), gap(2, -0.5, 0.5));
    x * x + y * y + z * z < (reach + 4.0) * (reach + 4.0)
}

/// Removes a destroyed vehicle's container and returns what it spills. An unopened loot chest is
/// rolled first, as reading its slots does in `Containers.dropContents`.
pub fn take(id: Uuid, size: usize, seed: u64) -> Vec<ItemStack> {
    if !chests().contains_key(&id) {
        return Vec::new();
    }
    let _ = open(id, size, [0.0; 3], seed);
    let entry = chests().remove(&id).unwrap_or_default();
    entry
        .items
        .into_iter()
        .filter(|stack| !stack.is_empty())
        .collect()
}

/// `ContainerEntity.addChestVehicleSaveData`: the loot table of an unopened chest, or `Items`.
pub fn save(id: Uuid, out: &mut Compound) {
    let map = chests();
    let entry = map.get(&id);
    if let Some((table, seed)) = entry.and_then(|entry| entry.loot.as_ref()) {
        out.insert("LootTable".into(), Tag::String(table.as_str().into()));
        if *seed != 0 {
            out.insert("LootTableSeed".into(), Tag::Long(*seed));
        }
        return;
    }
    let items = entry.map(|entry| entry.items.as_slice()).unwrap_or(&[]);
    out.insert("Items".into(), super::block_container::save_items(items));
}

/// `ContainerEntity.readChestVehicleSaveData`.
pub fn read(id: Uuid, size: usize, from: &Compound) {
    let loot = match from.get("LootTable") {
        Some(Tag::String(table)) => Some((
            table.to_string(),
            match from.get("LootTableSeed") {
                Some(Tag::Long(seed)) => *seed,
                _ => 0,
            },
        )),
        _ => None,
    };
    let items = if loot.is_some() {
        vec![ItemStack::empty(); size]
    } else {
        super::block_container::items_of(from, size)
    };
    let pos = [0.0; 3];
    chests().insert(id, Entry { items, loot, pos });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stone(count: i32) -> ItemStack {
        let mut stack = ItemStack::from_name("minecraft:stone").unwrap();
        stack.count = count;
        stack
    }

    #[test]
    fn contents_survive_a_save_and_spill_once() {
        let id = Uuid::from_u128(0x1111);
        with(id, HOPPER_SLOTS, |items| items[3] = stone(7));
        let mut saved = Compound::new();
        save(id, &mut saved);
        let copy = Uuid::from_u128(0x2222);
        read(copy, HOPPER_SLOTS, &saved);
        assert_eq!(load(copy, HOPPER_SLOTS), load(id, HOPPER_SLOTS));
        assert_eq!(take(id, HOPPER_SLOTS, 1), vec![stone(7)]);
        assert!(take(id, HOPPER_SLOTS, 1).is_empty());
        // A menu left open over the destroyed cart must not bring the items back.
        store_open(id, &[stone(7)]);
        assert!(contents(id).is_none());
        assert!(!still_valid(id, [0.0; 3], 3.0));
    }

    #[test]
    fn an_unopened_loot_chest_keeps_its_table_in_nbt() {
        let id = Uuid::from_u128(0x3333);
        let mut nbt = Compound::new();
        nbt.insert(
            "LootTable".into(),
            Tag::String("minecraft:chests/abandoned_mineshaft".into()),
        );
        nbt.insert("LootTableSeed".into(), Tag::Long(9));
        read(id, CHEST_SLOTS, &nbt);
        let mut saved = Compound::new();
        save(id, &mut saved);
        assert_eq!(saved, nbt);
    }

    #[test]
    fn only_container_vehicles_have_slots() {
        assert_eq!(slots("minecraft:hopper_minecart"), Some(5));
        assert_eq!(slots("minecraft:chest_minecart"), Some(27));
        assert_eq!(slots("minecraft:oak_chest_boat"), Some(27));
        assert_eq!(slots("minecraft:minecart"), None);
    }
}
