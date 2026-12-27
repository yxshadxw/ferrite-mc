//! The item slots of an entity by vanilla slot number (`SlotRanges`, `Entity.getSlot`).
//!
//! Commands name a slot by range (`armor.*`), a range stands for numbers, and each entity type
//! answers to some of the numbers. An entity's slots are read from and written to its save data,
//! which is what `/data` works on as well; a player's are numbered for the region that owns them.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};

use ferrite_entity::mob::MobKind;
use ferrite_item::ItemStack;
use ferrite_nbt::{Compound, List, Tag};
use uuid::Uuid;

const MAIN_HAND: i32 = 98;
const OFF_HAND: i32 = 99;
const FEET: i32 = 100;
const LEGS: i32 = 101;
const CHEST: i32 = 102;
const HEAD: i32 = 103;
const BODY: i32 = 105;
const SADDLE: i32 = 106;
/// `player.cursor`, and the chest a donkey carries.
const CURSOR: i32 = 499;
const MOB_INVENTORY: i32 = 300;
const ANIMAL_INVENTORY: i32 = 500;

const RANGES: &[(&str, i32, i32)] = &[
    ("container.", 0, 54),
    ("hotbar.", 0, 9),
    ("inventory.", 9, 27),
    ("enderchest.", 200, 27),
    ("mob.inventory.", MOB_INVENTORY, 8),
    ("horse.", ANIMAL_INVENTORY, 15),
    ("player.crafting.", 500, 4),
];

/// The slot numbers a slot range name stands for (`SlotRanges.nameToIds`).
pub fn ids(name: &str) -> Option<Vec<i32>> {
    let one = |id: i32| Some(vec![id]);
    match name {
        "contents" => one(0),
        "weapon" | "weapon.mainhand" => one(MAIN_HAND),
        "weapon.offhand" => one(OFF_HAND),
        "weapon.*" => Some(vec![MAIN_HAND, OFF_HAND]),
        "armor.head" => one(HEAD),
        "armor.chest" => one(CHEST),
        "armor.legs" => one(LEGS),
        "armor.feet" => one(FEET),
        "armor.body" => one(BODY),
        "armor.*" => Some(vec![HEAD, CHEST, LEGS, FEET, BODY]),
        "saddle" => one(SADDLE),
        "horse.chest" | "player.cursor" => one(CURSOR),
        _ => RANGES.iter().find_map(|&(prefix, base, size)| {
            let rest = name.strip_prefix(prefix)?;
            if rest == "*" {
                return Some((base..base + size).collect());
            }
            let index: i32 = rest.parse().ok().filter(|n| (0..size).contains(n))?;
            (index.to_string() == rest).then(|| vec![base + index])
        }),
    }
}

/// The number of a single slot (`SlotArgument`).
pub fn single(name: &str) -> Option<i32> {
    ids(name)
        .filter(|ids| ids.len() == 1 && !name.ends_with('*'))
        .map(|ids| ids[0])
}

/// Slots that refuse an item worn elsewhere (`LivingEntity.createEquipmentSlotAccess`).
fn worn_slot(id: i32) -> Option<&'static str> {
    Some(match id {
        FEET => "feet",
        LEGS => "legs",
        CHEST => "chest",
        BODY => "body",
        SADDLE => "saddle",
        _ => return None,
    })
}

/// How a region numbers the player slot `id` (`region::Command::ReadSlots`): the selected
/// hotbar slot is `-1`, armour and offhand follow the 36 inventory slots, and the ender chest,
/// cursor and crafting grid keep their vanilla numbers.
pub fn player_slot(id: i32) -> Option<i16> {
    let slot = match id {
        0..=35 | 200..=226 | CURSOR | 500..=503 => id,
        MAIN_HAND => -1,
        OFF_HAND => 40,
        FEET..=HEAD => id - 64,
        _ => return None,
    };
    i16::try_from(slot).ok()
}

/// Whether a player's slot `id` takes `stack`.
pub fn player_accepts(id: i32, stack: &ItemStack) -> bool {
    worn_slot(id)
        .is_none_or(|slot| stack.is_empty() || ferrite_inventory::equipment_slot(stack) == slot)
}

/// Every player slot a command can read.
pub fn all_player_slots() -> impl Iterator<Item = i16> {
    (-1..=40).chain(200..=226).chain(499..=503)
}

/// Where an entity's data keeps the stack of one slot.
enum Place {
    Equipment(&'static str),
    /// A field that holds the stack itself.
    Field(&'static str),
    /// A list whose entries carry their `Slot`.
    Slotted(&'static str, u8),
    /// A list of the occupied slots only.
    Packed(&'static str, usize),
    ChestedHorse,
}

fn flag(nbt: &Compound, key: &str) -> bool {
    matches!(nbt.get(key), Some(Tag::Byte(v)) if *v != 0)
}

fn place(key: &str, nbt: &Compound, id: i32) -> Option<Place> {
    let bare = key.strip_prefix("minecraft:").unwrap_or(key);
    let index = u8::try_from(id).ok();
    if let Some(size) = super::entity_chest::slots(key) {
        let index = index.filter(|n| usize::from(*n) < size)?;
        return Some(Place::Slotted("Items", index));
    }
    if id == 0 {
        return match bare {
            "item" | "item_frame" | "glow_item_frame" | "fireball" | "small_fireball" => {
                Some(Place::Field("Item"))
            }
            "item_display" | "arrow" | "spectral_arrow" | "trident" => Some(Place::Field("item")),
            _ => None,
        };
    }
    let kind = MobKind::from_name(key);
    if kind.is_none() && !matches!(bare, "armor_stand" | "mannequin") {
        return None;
    }
    if let Ok(slot) = usize::try_from(id - MOB_INVENTORY) {
        let size = match bare {
            "villager" | "wandering_trader" | "piglin" => 8,
            "pillager" => 5,
            _ => 0,
        };
        if slot < size {
            return Some(Place::Packed("Inventory", slot));
        }
    }
    if matches!(bare, "donkey" | "mule" | "llama" | "trader_llama") {
        if id == CURSOR {
            return Some(Place::ChestedHorse);
        }
        let columns = match nbt.get("Strength") {
            _ if !flag(nbt, "ChestedHorse") => 0,
            Some(Tag::Int(strength)) if bare.ends_with("llama") => *strength,
            _ => 5,
        };
        if (0..columns * 3).contains(&(id - ANIMAL_INVENTORY)) {
            let index = u8::try_from(id - ANIMAL_INVENTORY).ok()?;
            return Some(Place::Slotted("Items", index));
        }
    }
    Some(Place::Equipment(match id {
        MAIN_HAND => "mainhand",
        OFF_HAND => "offhand",
        HEAD => "head",
        _ => worn_slot(id)?,
    }))
}

/// `LivingEntity.canUseSlot` and its overrides, for the slots that check it.
fn can_wear(key: &str, nbt: &Compound, slot: &str) -> bool {
    let bare = key.strip_prefix("minecraft:").unwrap_or(key);
    let adult = !matches!(nbt.get("Age"), Some(Tag::Int(age)) if *age < 0);
    let tame = flag(nbt, "Tame") || nbt.contains_key("Owner");
    match (bare, slot) {
        ("armor_stand", "body" | "saddle") | ("llama" | "trader_llama", "saddle") => false,
        ("skeleton_horse", "body") => false,
        ("pig" | "strider", "saddle") | ("happy_ghast" | "sulfur_cube", "body") => adult,
        (
            "horse" | "donkey" | "mule" | "camel" | "camel_husk" | "skeleton_horse"
            | "zombie_horse",
            "saddle",
        )
        | ("nautilus" | "zombie_nautilus", "saddle" | "body") => adult && tame,
        _ => true,
    }
}

fn stack_of(tag: Option<&Tag>) -> ItemStack {
    match tag {
        Some(Tag::Compound(stack)) => {
            ItemStack::from_nbt(stack).unwrap_or_else(|_| ItemStack::empty())
        }
        _ => ItemStack::empty(),
    }
}

/// The stacks of a player's `Inventory` list, by [`player_slot`].
pub fn in_player_data(inventory: &[Tag]) -> Vec<(i16, ItemStack)> {
    let slots = inventory.iter().filter_map(|entry| {
        let Tag::Compound(stack) = entry else {
            return None;
        };
        let Some(Tag::Byte(slot)) = stack.get("Slot") else {
            return None;
        };
        let slot = player_slot(i32::from(*slot))?;
        Some((slot, stack_of(Some(entry))))
    });
    slots.collect()
}

fn entries<'a>(nbt: &'a Compound, key: &str) -> &'a [Compound] {
    match nbt.get(key) {
        Some(Tag::List(List::Compound(list))) => list,
        _ => &[],
    }
}

fn in_slot(entry: &Compound, slot: u8) -> bool {
    matches!(entry.get("Slot"), Some(Tag::Byte(v)) if *v as u8 == slot)
}

/// The stack in slot `id`; `None` if the entity has no such slot.
pub fn get(key: &str, nbt: &Compound, id: i32) -> Option<ItemStack> {
    Some(match place(key, nbt, id)? {
        Place::Equipment(slot) => match nbt.get("equipment") {
            Some(Tag::Compound(worn)) => stack_of(worn.get(slot)),
            _ => ItemStack::empty(),
        },
        Place::Field(field) => stack_of(nbt.get(field)),
        Place::Slotted(list, slot) => entries(nbt, list)
            .iter()
            .find(|entry| in_slot(entry, slot))
            .and_then(|entry| ItemStack::from_nbt(entry).ok())
            .unwrap_or_else(ItemStack::empty),
        Place::Packed(list, index) => entries(nbt, list)
            .get(index)
            .and_then(|entry| ItemStack::from_nbt(entry).ok())
            .unwrap_or_else(ItemStack::empty),
        Place::ChestedHorse if flag(nbt, "ChestedHorse") => {
            ItemStack::from_name("minecraft:chest").unwrap_or_else(ItemStack::empty)
        }
        Place::ChestedHorse => ItemStack::empty(),
    })
}

/// Puts `stack` into slot `id` (`SlotAccess.set`); whether the slot exists and took it.
pub fn set(key: &str, nbt: &mut Compound, id: i32, stack: &ItemStack) -> bool {
    let Some(place) = place(key, nbt, id) else {
        return false;
    };
    let saved = (!stack.is_empty())
        .then(|| super::item_keep::to_nbt_keeping_item(stack))
        .flatten();
    let list_of = |nbt: &Compound, list: &str| entries(nbt, list).to_vec();
    match place {
        Place::Equipment(slot) => {
            if worn_slot(id).is_some()
                && saved.is_some()
                && !(ferrite_inventory::equipment_slot(stack) == slot && can_wear(key, nbt, slot))
            {
                return false;
            }
            let mut worn = match nbt.get("equipment") {
                Some(Tag::Compound(worn)) => worn.clone(),
                _ => Compound::new(),
            };
            match saved {
                Some(saved) => worn.insert(slot.into(), Tag::Compound(saved)),
                None => worn.shift_remove(slot),
            };
            nbt.insert("equipment".into(), Tag::Compound(worn));
        }
        Place::Field(field) => {
            match saved {
                Some(saved) => nbt.insert(field.into(), Tag::Compound(saved)),
                None => nbt.shift_remove(field),
            };
        }
        Place::Slotted(list, slot) => {
            let mut items = list_of(nbt, list);
            items.retain(|entry| !in_slot(entry, slot));
            if let Some(mut saved) = saved {
                saved.insert("Slot".into(), Tag::Byte(slot as i8));
                items.push(saved);
            }
            nbt.insert(list.into(), Tag::List(List::Compound(items)));
        }
        Place::Packed(list, index) => {
            let mut items = list_of(nbt, list);
            match saved {
                Some(saved) if index < items.len() => items[index] = saved,
                Some(saved) => items.push(saved),
                None if index < items.len() => {
                    items.remove(index);
                }
                None => {}
            }
            nbt.insert(list.into(), Tag::List(List::Compound(items)));
        }
        Place::ChestedHorse => {
            let chest = !stack.is_empty();
            if chest && ferrite_item::item_name(stack.item) != Some("minecraft:chest") {
                return false;
            }
            nbt.insert("ChestedHorse".into(), Tag::Byte(chest.into()));
            if !chest {
                nbt.shift_remove("Items");
            }
        }
    }
    true
}

type Reading = Vec<(i16, ItemStack)>;

/// The items each player holds as of their region's last tick, kept only once a command asked:
/// command blocks and functions cannot wait for a region to answer.
static HELD: LazyLock<Mutex<HashMap<Uuid, Reading>>> = LazyLock::new(Mutex::default);
static WANTED: AtomicBool = AtomicBool::new(false);

/// Makes the regions publish player inventories from now on.
pub fn want() {
    WANTED.store(true, Ordering::Relaxed);
}

pub fn wanted() -> bool {
    WANTED.load(Ordering::Relaxed)
}

pub fn publish(player: Uuid, reading: Reading) {
    HELD.lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(player, reading);
}

pub fn forget(player: Uuid) {
    HELD.lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&player);
}

pub fn held(player: Uuid) -> Option<Reading> {
    HELD.lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&player)
        .cloned()
}

/// Records a command's own write, so that the next command of the same tick sees it.
pub fn note(player: Uuid, slot: i16, stack: &ItemStack) {
    if let Some(held) = HELD
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_mut(&player)
    {
        held.retain(|(at, _)| *at != slot);
        if !stack.is_empty() {
            held.push((slot, stack.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str) -> ItemStack {
        ItemStack::from_name(name).unwrap()
    }

    #[test]
    fn names_stand_for_vanilla_numbers() {
        assert_eq!(ids("contents"), Some(vec![0]));
        assert_eq!(ids("inventory.1"), Some(vec![10]));
        assert_eq!(ids("armor.*"), Some(vec![103, 102, 101, 100, 105]));
        assert_eq!(ids("horse.*").unwrap().len(), 15);
        assert_eq!(ids("container.53"), Some(vec![53]));
        for unknown in ["container.54", "container.01", "villager.0", "hotbar", ""] {
            assert_eq!(ids(unknown), None, "{unknown}");
        }
        assert_eq!(single("horse.chest"), Some(499));
        assert_eq!(single("weapon.*"), None);
    }

    #[test]
    fn a_zombie_wears_and_holds_what_fits() {
        let mut nbt = Compound::new();
        let zombie = "minecraft:zombie";
        let helmet = item("minecraft:iron_helmet");
        assert!(set(zombie, &mut nbt, 98, &helmet), "a hand takes anything");
        assert!(set(zombie, &mut nbt, 103, &item("minecraft:dirt")));
        assert!(!set(zombie, &mut nbt, 100, &helmet), "a helmet is no boot");
        assert!(set(zombie, &mut nbt, 100, &ItemStack::empty()));
        assert_eq!(get(zombie, &nbt, 98), Some(helmet));
        assert_eq!(get(zombie, &nbt, 100), Some(ItemStack::empty()));
        assert_eq!(get(zombie, &nbt, 0), None);
        assert_eq!(get(zombie, &nbt, 300), None);
    }

    #[test]
    fn a_donkey_has_slots_once_it_carries_a_chest() {
        let mut nbt = Compound::new();
        let donkey = "minecraft:donkey";
        let dirt = item("minecraft:dirt");
        assert_eq!(get(donkey, &nbt, 500), None);
        assert!(!set(donkey, &mut nbt, 499, &dirt));
        assert!(set(donkey, &mut nbt, 499, &item("minecraft:chest")));
        assert!(set(donkey, &mut nbt, 514, &dirt));
        assert_eq!(get(donkey, &nbt, 514), Some(dirt));
        assert_eq!(get(donkey, &nbt, 515), None);
        assert!(set(donkey, &mut nbt, 499, &ItemStack::empty()));
        assert_eq!(get(donkey, &nbt, 514), None);
    }

    #[test]
    fn frames_carts_and_villagers_have_their_own_slots() {
        let dirt = item("minecraft:dirt");
        for (key, id) in [
            ("minecraft:item_frame", 0),
            ("minecraft:item_display", 0),
            ("minecraft:chest_minecart", 26),
            ("minecraft:villager", 300),
        ] {
            let mut nbt = Compound::new();
            assert!(set(key, &mut nbt, id, &dirt), "{key}");
            assert_eq!(get(key, &nbt, id), Some(dirt.clone()), "{key}");
        }
        assert_eq!(get("minecraft:hopper_minecart", &Compound::new(), 5), None);
        assert_eq!(get("minecraft:pig", &Compound::new(), 0), None);
    }
}
