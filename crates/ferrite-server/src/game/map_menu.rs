//! The cartography table's view of the saved-map store: lookups for the result preview and the
//! creation of the new map when a zoomed-out or locked result is taken.

use std::sync::Arc;

use ferrite_inventory::{MapAccess, MapFinishError, MapInfo};
use ferrite_item::{
    ItemStack, MapPostProcessing, component_ids, map_id, map_post_processing, set_map_id,
    set_map_post_processing,
};
use ferrite_nbt::Tag;

use super::{
    map::{MapStore, SavedMap, lock_map, store_for},
    map_live::{Carrier, StaticMarker},
    region::Player,
};

/// [`MapAccess`] over a shared [`MapStore`].
pub struct StoreMaps(pub Arc<MapStore>);

impl MapAccess for StoreMaps {
    fn info(&self, id: i32) -> Option<MapInfo> {
        match self.0.get(id) {
            Ok(Some(map)) => Some(MapInfo {
                scale: map.scale,
                locked: map.locked,
            }),
            Ok(None) => None,
            Err(error) => {
                tracing::warn!("cartography table cannot read map {id}: {error}");
                None
            }
        }
    }

    fn finish(&self, stack: &mut ItemStack) -> Result<Option<i32>, MapFinishError> {
        let Some(work) = map_post_processing(stack) else {
            return Ok(None);
        };
        let source = map_id(stack).ok_or(MapFinishError)?;
        let map = match self.0.get(source) {
            Ok(Some(map)) => map,
            Ok(None) => return Err(MapFinishError),
            Err(error) => {
                tracing::warn!("cartography table cannot read map {source}: {error}");
                return Err(MapFinishError);
            }
        };
        // `MapExtendingRecipe.matches` refuses a map already at scale 4; a crafting result can
        // still be shown before the take, so refuse it here instead of scaling past the cap.
        if work == MapPostProcessing::Scale && map.scale >= 4 {
            return Err(MapFinishError);
        }
        let derived = match work {
            MapPostProcessing::Scale => map.scaled(),
            MapPostProcessing::Lock => map.locked_copy(),
        };
        let id = self.0.allocate(derived).map_err(|error| {
            tracing::warn!("cartography table cannot create a map: {error}");
            MapFinishError
        })?;
        set_map_id(stack, id);
        set_map_post_processing(stack, None);
        Ok(Some(id))
    }

    fn discard(&self, id: i32) {
        self.0.release(id);
    }
}

impl Player {
    /// The saved-map store of the world this player is in; `None` for a world with no
    /// directory (the in-memory test world), where cartography tables offer no results.
    pub(super) fn map_access(&self) -> Option<StoreMaps> {
        let root = self.source.as_ref()?.data_root()?;
        match store_for(&root, ferrite_command::gamerule::DATA_VERSION) {
            Ok(store) => Some(StoreMaps(store)),
            Err(error) => {
                tracing::warn!("saved maps are unavailable: {error}");
                None
            }
        }
    }
}

/// Key of a world in map data: the dimension's, or a name of its own for a runtime world.
pub(super) fn world_key(world: super::WorldId) -> std::borrow::Cow<'static, str> {
    match world {
        super::WorldId::Vanilla(dimension) => dimension.key().into(),
        super::WorldId::Runtime(id) => format!("ferrite:{id}").into(),
    }
}

/// The entries of a stack's `minecraft:map_decorations`.
pub(super) fn static_markers(stack: &ItemStack) -> Vec<StaticMarker> {
    let Some(Ok(Tag::Compound(entries))) = stack
        .components
        .get(component_ids::MAP_DECORATIONS)
        .map(ferrite_item::Component::to_nbt)
    else {
        return Vec::new();
    };
    let number = |tag: Option<&Tag>| match tag {
        Some(Tag::Double(value)) => *value,
        Some(Tag::Float(value)) => f64::from(*value),
        Some(Tag::Int(value)) => f64::from(*value),
        Some(Tag::Byte(value)) => f64::from(*value),
        Some(Tag::Short(value)) => f64::from(*value),
        Some(Tag::Long(value)) => *value as f64,
        _ => 0.0,
    };
    entries
        .iter()
        .filter_map(|(key, entry)| {
            let Tag::Compound(entry) = entry else {
                return None;
            };
            let Some(Tag::String(kind)) = entry.get("type") else {
                return None;
            };
            Some(StaticMarker {
                key: key.clone(),
                kind: kind.clone(),
                x: number(entry.get("x")),
                z: number(entry.get("z")),
                rotation: number(entry.get("rotation")) as f32,
            })
        })
        .collect()
}

/// The item is a vanilla `MapItem`: a filled map or one of the explorer maps.
pub(super) fn is_map_item(stack: &ItemStack) -> bool {
    static MAPS: std::sync::LazyLock<Vec<u16>> = std::sync::LazyLock::new(|| {
        let items = ferrite_data::registries::entries("minecraft:item").unwrap_or_default();
        items
            .iter()
            .filter(|name| name.ends_with("_map"))
            .filter_map(|name| ferrite_item::item_id(name))
            .collect()
    });
    !stack.is_empty() && MAPS.contains(&stack.item)
}

impl Player {
    /// The filled maps the player carries: vanilla `MapItem.inventoryTick`, then
    /// `ServerPlayer.synchronizeSpecialItemUpdates`. A map in a hand also draws the land around.
    pub(super) fn tick_maps(&mut self, game_time: impl FnOnce() -> i64) {
        // Most players carry no map, and this runs every tick for every player.
        let revision = self.inventory.revision();
        if self.look.no_maps_in == Some(revision) && self.maps_carried.is_empty() {
            return;
        }
        let hands = [self.inventory.selected_slot(), ferrite_inventory::OFFHAND];
        let mut carried: Vec<(i32, usize, bool)> = Vec::new();
        for slot in 0..ferrite_inventory::SIZE {
            let stack = self.inventory.get(slot);
            if is_map_item(stack)
                && let Some(id) = map_id(stack)
            {
                let held = hands.contains(&slot);
                match carried.iter_mut().find(|(other, ..)| *other == id) {
                    Some((_, _, drawing)) => *drawing |= held,
                    None => carried.push((id, slot, held)),
                }
            }
        }
        self.look.no_maps_in = carried.is_empty().then_some(revision);
        if carried.is_empty() && self.maps_carried.is_empty() {
            return;
        }
        let Some(StoreMaps(store)) = self.map_access() else {
            return;
        };
        for id in std::mem::take(&mut self.maps_carried) {
            if !carried.iter().any(|(other, ..)| *other == id)
                && let Ok(Some(map)) = store.live(id)
            {
                lock_map(&map).leave(self.uuid);
            }
        }
        if carried.is_empty() {
            return;
        }
        let hidden = (ferrite_inventory::FEET..=ferrite_inventory::HEAD).any(|slot| {
            self.inventory.get(slot).name().is_some_and(|name| {
                ferrite_data::tags::contains("item", "map_invisibility_equipment", name)
            })
        });
        let world = world_key(self.world_id);
        let source = self.source.clone();
        let name = self.name.clone();
        let carrier = Carrier {
            uuid: self.uuid,
            name: &name,
            pos: self.pos,
            yaw: self.yaw,
            world: &world,
            hidden,
            game_time: game_time(),
        };
        for (id, slot, held) in carried {
            let map = match store.live(id) {
                Ok(Some(map)) => map,
                Ok(None) => continue,
                Err(error) => {
                    tracing::warn!("cannot read map {id}: {error}");
                    continue;
                }
            };
            self.maps_carried.push(id);
            let fixed = static_markers(self.inventory.get(slot));
            let mut map = lock_map(&map);
            map.carry(&carrier, &fixed);
            if held && let Some(source) = &source {
                map.draw(&carrier, source);
            }
            let packet = map.packet_for(id, self.uuid);
            drop(map);
            if let Some(packet) = packet {
                super::region::send(self, &packet);
            }
        }
    }

    /// Vanilla `EmptyMapItem.use` and `MapItem.create`: a new map of the land around the player.
    pub(super) fn new_map(&self) -> Option<ItemStack> {
        let StoreMaps(store) = self.map_access()?;
        let map = SavedMap::fresh(
            self.pos[0].floor(),
            self.pos[2].floor(),
            0,
            true,
            false,
            &world_key(self.world_id),
        );
        let id = store
            .allocate(map)
            .inspect_err(|error| tracing::warn!("cannot create a map: {error}"))
            .ok()?;
        let mut stack = ItemStack::from_name("minecraft:filled_map")?;
        set_map_id(&mut stack, id);
        Some(stack)
    }
}

#[cfg(test)]
mod tests {
    use ferrite_inventory::{ClickInput, Clicker, Menu, NoCrafting, PlayerInventory};

    use super::*;
    use crate::game::map::SavedMap;

    fn store() -> (tempfile::TempDir, Arc<MapStore>) {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(MapStore::open(dir.path(), 4000).unwrap());
        (dir, store)
    }

    fn filled(id: i32) -> ItemStack {
        let mut stack = ItemStack::from_name("minecraft:filled_map").unwrap();
        set_map_id(&mut stack, id);
        stack
    }

    fn item(name: &str, count: i32) -> ItemStack {
        ItemStack::from_name(name).unwrap().copy_with_count(count)
    }

    /// A table with `map` and `addition` placed, taken with a plain click.
    fn take(
        store: &Arc<MapStore>,
        map: ItemStack,
        addition: ItemStack,
    ) -> (PlayerInventory, ItemStack) {
        let maps = StoreMaps(store.clone());
        let mut inventory = PlayerInventory::new();
        let mut menu = Menu::cartography(1);
        menu.set_slot_with_maps(&mut inventory, &NoCrafting, &maps, 0, map);
        menu.set_slot_with_maps(&mut inventory, &NoCrafting, &maps, 1, addition);
        let mut p = Clicker::new(&mut inventory, false, &NoCrafting).with_maps(&maps);
        menu.clicked(&mut p, 2, 0, ClickInput::Pickup);
        let taken = menu.carried().clone();
        (inventory, taken)
    }

    fn explored() -> SavedMap {
        let mut map = SavedMap::fresh(300.0, 300.0, 1, true, false, "ferrite:arena");
        map.colors[10] = 33;
        map
    }

    #[test]
    fn explorer_maps_are_maps_and_the_empty_map_is_not() {
        for name in ["filled_map", "buried_treasure_map", "ocean_monument_map"] {
            assert!(is_map_item(&item(name, 1)), "{name}");
        }
        assert!(!is_map_item(&item("map", 1)));
        assert!(!is_map_item(&ItemStack::empty()));
    }

    #[test]
    fn zooming_out_creates_a_blank_larger_map_and_keeps_the_source() {
        let (_dir, store) = store();
        let source = store.allocate(explored()).unwrap();
        let (_, taken) = take(&store, filled(source), item("minecraft:paper", 1));
        let new = map_id(&taken).unwrap();
        assert_ne!(new, source);
        let zoomed = store.get(new).unwrap().unwrap();
        assert_eq!(zoomed.scale, 2);
        assert!(zoomed.colors.iter().all(|&c| c == 0), "zoom-out is blank");
        assert_eq!(zoomed.dimension, "ferrite:arena", "the world is kept");
        let original = store.get(source).unwrap().unwrap();
        assert_eq!(original.scale, 1);
        assert_eq!(original.colors[10], 33, "the source keeps its pixels");
        assert!(!original.locked);
    }

    #[test]
    fn locking_copies_the_pixels_into_a_new_locked_map() {
        let (_dir, store) = store();
        let source = store.allocate(explored()).unwrap();
        let (_, taken) = take(&store, filled(source), item("minecraft:glass_pane", 1));
        let new = map_id(&taken).unwrap();
        assert_ne!(new, source);
        let locked = store.get(new).unwrap().unwrap();
        assert!(locked.locked);
        assert_eq!(locked.colors[10], 33);
        assert_eq!(locked.scale, 1);
        assert!(!store.get(source).unwrap().unwrap().locked);
    }

    #[test]
    fn cloning_shares_the_id_and_creates_no_file() {
        let (dir, store) = store();
        let source = store.allocate(explored()).unwrap();
        let (_, taken) = take(&store, filled(source), item("minecraft:map", 1));
        assert_eq!(taken.count, 2);
        assert_eq!(map_id(&taken), Some(source));
        assert_eq!(store.last_id(), source);
        assert!(!dir.path().join("data/minecraft/maps/1.dat").exists());
    }

    #[test]
    fn a_new_map_survives_a_restart() {
        let (dir, store) = store();
        let source = store.allocate(explored()).unwrap();
        let (_, taken) = take(&store, filled(source), item("minecraft:paper", 1));
        let new = map_id(&taken).unwrap();
        drop(store);
        let reopened = Arc::new(MapStore::open(dir.path(), 4000).unwrap());
        assert_eq!(reopened.last_id(), new);
        assert_eq!(reopened.get(new).unwrap().unwrap().scale, 2);
        // The next allocation never reuses a persisted id.
        let (_, again) = take(&reopened, filled(source), item("minecraft:paper", 1));
        assert_eq!(map_id(&again), Some(new + 1));
    }

    #[test]
    fn a_damaged_source_map_gives_no_result_and_is_not_overwritten() {
        let (dir, store) = store();
        let source = store.allocate(explored()).unwrap();
        let path = dir.path().join(format!("data/minecraft/maps/{source}.dat"));
        std::fs::write(&path, b"broken").unwrap();
        let fresh = Arc::new(MapStore::open(dir.path(), 4000).unwrap());
        let (inventory, taken) = take(&fresh, filled(source), item("minecraft:paper", 1));
        assert!(taken.is_empty(), "no result for an unreadable map");
        assert_eq!(std::fs::read(&path).unwrap(), b"broken");
        assert_eq!(fresh.last_id(), source, "nothing was allocated");
        drop(inventory);
    }

    #[test]
    fn shift_click_with_no_room_releases_the_new_map() {
        let (_dir, store) = store();
        let source = store.allocate(explored()).unwrap();
        let maps = StoreMaps(store.clone());
        let mut inventory = PlayerInventory::new();
        for slot in 0..ferrite_inventory::SIZE {
            inventory.set(slot, item("minecraft:stick", 64));
        }
        let mut menu = Menu::cartography(1);
        menu.set_slot_with_maps(&mut inventory, &NoCrafting, &maps, 0, filled(source));
        menu.set_slot_with_maps(
            &mut inventory,
            &NoCrafting,
            &maps,
            1,
            item("minecraft:paper", 1),
        );
        let mut p = Clicker::new(&mut inventory, false, &NoCrafting).with_maps(&maps);
        menu.clicked(&mut p, 2, 0, ClickInput::QuickMove);
        assert_eq!(store.last_id(), source, "the id was handed back");
        assert!(!menu.slot(&inventory, 0).is_empty(), "the source map stays");
    }

    #[test]
    fn two_players_taking_at_once_get_distinct_maps() {
        let (_dir, store) = store();
        let source = store.allocate(explored()).unwrap();
        let handles: Vec<_> = (0..6)
            .map(|_| {
                let store = store.clone();
                std::thread::spawn(move || {
                    let (_, taken) = take(&store, filled(source), item("minecraft:glass_pane", 1));
                    map_id(&taken).unwrap()
                })
            })
            .collect();
        let mut ids: Vec<i32> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 6);
    }
}
