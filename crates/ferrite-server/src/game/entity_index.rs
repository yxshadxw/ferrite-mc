//! A world-visible snapshot of the region entity stores.
//!
//! Folia keeps the authoritative entity list inside each region. Commands run on the world
//! loop, so each region publishes the entities it owns into this index at the end of its tick.
//! Commands only read the snapshot: a selector is resolved here, then the mutation (kill,
//! teleport) is scheduled on the chunk that owns the entity. The region store stays the only
//! authority and the region hand-off still moves an entity between regions by value.

use super::fx::{FxMap, FxSet};

/// The UUIDs one region has published into the index.
pub type OwnedSet = FxSet<Uuid>;
use ferrite_entity::{EntityStore, Flags};
use std::collections::BTreeSet;
use uuid::Uuid;

/// One entity as entity selectors see it. `tags` are the entity's `/tag` names.
#[derive(Debug, Clone, PartialEq)]
pub struct CommandEntity {
    pub uuid: Uuid,
    pub network_id: i32,
    /// Entity type protocol id (`ferrite_data::entity_props`).
    pub kind: u16,
    pub pos: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
    /// The dimension whose region published this snapshot entry.
    pub dimension: super::Dimension,
    pub tags: BTreeSet<String>,
    /// Custom name from NBT/metadata, when the entity has one.
    pub custom_name: Option<String>,
    /// What names it when it has no custom name.
    pub called: Called,
    /// Current health of a mob; players' health lives in their region, not in this view.
    pub health: Option<f32>,
    /// The last entity that hurt this one (vanilla `LivingEntity.getLastHurtByMob`). The region
    /// records the latest attacker for kill credit, which is the same relation `/execute on
    /// attacker` asks for.
    pub attacker: Option<Uuid>,
    /// Owner of a tamed animal (`OwnableEntity.getOwner` for `/execute on owner`).
    pub owner: Option<Uuid>,
    /// The entity holding this one's lead (`Leashable.getLeashHolder` for `on leasher`).
    pub leasher: Option<Uuid>,
    /// The mob's current attack target (`Mob.getTarget` for `on target`).
    pub target: Option<Uuid>,
}

/// What gives an entity its name (`Entity.getTypeName`, `ItemEntity.getName`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Called {
    /// Its type.
    #[default]
    Type,
    /// A villager's profession (`farmer`).
    Job(&'static str),
    /// The item it is.
    Item(u16),
    /// The block that falls, as a block state.
    Falling(u16),
}

fn called(data: &ferrite_entity::EntityData) -> Called {
    let is = |name: &str| ferrite_data::entity_props::get(data.kind).key == name;
    if let Some(villager) = &data.villager
        && is("minecraft:villager")
    {
        let name = villager.profession.name();
        return Called::Job(name.trim_start_matches("minecraft:"));
    }
    if is("minecraft:item") {
        return Called::Item(ferrite_entity::item::full_stack(data).item);
    }
    if let Some(state) = data.block_state
        && is("minecraft:falling_block")
    {
        return Called::Falling(state);
    }
    Called::Type
}

impl CommandEntity {
    /// Vanilla entity type id, e.g. `minecraft:zombie`.
    pub fn type_name(&self) -> &'static str {
        ferrite_data::entity_props::get(self.kind).key
    }

    /// The name `/kill` and selector feedback use.
    pub fn display_name(&self) -> String {
        if let Some(name) = &self.custom_name {
            return name.clone();
        }
        let type_name = super::region::entity_type_name;
        match self.called {
            Called::Type => type_name(self.type_name()),
            Called::Job(job) => type_name(&format!("{}.{job}", self.type_name())),
            Called::Item(item) => super::commands::item_display(item),
            Called::Falling(state) => {
                let block = super::commands_world::block_display(state);
                super::commands::translate_key(
                    "entity.minecraft.falling_block_type",
                    std::slice::from_ref(&block),
                )
                .unwrap_or_else(|| format!("Falling {block}"))
            }
        }
    }
}

/// Everything the index publishes for one entity. One map entry per entity per tick keeps the
/// publish to a single tree lookup instead of six map updates, and keeps the payloads that only
/// a command reads (save NBT, equipment) beside the selector view they belong to.
#[derive(Debug, Default)]
struct Published {
    entity: Option<CommandEntity>,
    /// Who created the entity (`TraceableEntity.getOwner` for `/execute on origin`): the shooter
    /// of an arrow or trident, the thrower of an item, the owner of a fishing bobber.
    origin: Option<Uuid>,
    /// Save-NBT materialized only when a command asks for it. Building every entity's full NBT
    /// each tick dominated command-index sync; the snapshot below is enough to do it lazily.
    nbt: Option<ferrite_nbt::Compound>,
    /// Per-entity save snapshot from the region's last tick. `nbt_of` serializes it on demand.
    snapshot: Option<ferrite_entity::EntityRecord>,
    /// Six-slot entity equipment snapshot published per tick for `entity.state_get`.
    equipment: Option<ferrite_entity::Equipment>,
    /// Cached revisions from the last full snapshot clone so steady ticks update in place.
    meta_rev: u64,
    equip_rev: u64,
    effects_len: usize,
    mob_body_armor: Option<u16>,
    mob_eq_tag: u64,
    /// Publishes that must not undo what a command wrote here, see [`HELD_PUBLISHES`].
    held: u8,
}

/// A command writes its change here at once and sends it to the region that owns the entity. A
/// region that is ticking right then still publishes the old state, and the next command would
/// read that: so many publishes of an entity are skipped after a write.
const HELD_PUBLISHES: u8 = 2;

/// The command-visible entity snapshot, keyed by UUID.
#[derive(Debug, Default)]
pub struct EntityIndex {
    published: FxMap<Uuid, Published>,
    /// Entities a command removed, with the publishes of them still to ignore.
    removed: FxMap<Uuid, u8>,
    /// Player inventories read through each player's mailbox for the command being run
    /// (`publish_player_slots`): `(slot as `entity_slots::player_slot` numbers it, stack)`
    /// for every non-empty slot. A player with no entry has not been read for this command.
    player_slots: FxMap<Uuid, Vec<(i16, ferrite_item::ItemStack)>>,
}

/// One entity's publish payload, filled by `prepare_sync_into` outside the index lock.
pub struct PreparedEntityEntry {
    uuid: Uuid,
    entity: CommandEntity,
    origin: Option<Uuid>,
    equipment: Option<ferrite_entity::Equipment>,
    record: ferrite_entity::EntityRecord,
}

/// How long a command waits for the owning regions to answer inventory reads.
pub const PLAYER_SLOT_WAIT: std::time::Duration = std::time::Duration::from_millis(500);

/// Whether `command` can ask about inventories (`if|unless items|slots entity`), so the caller
/// only pays for the mailbox round trip when it is needed.
pub fn reads_entity_slots(command: &str) -> bool {
    let command = command.trim_start_matches('/');
    let mentions = |words: &[&str]| words.iter().any(|word| command.contains(word));
    (mentions(&["items", "slots", "item ", "loot "]) && mentions(&["entity", "give"]))
        || mentions(&["enchant ", "clear", "give "])
}

/// Reads the inventory of every given player through their mailbox and publishes it into
/// `index`, replacing the previous reading. The owning region answers from its own state; nothing
/// here touches another region's live data. A player who does not answer within `wait` stays
/// unpublished, which the command reports instead of guessing.
pub fn publish_player_slots<'a>(
    index: &std::sync::Mutex<EntityIndex>,
    mailboxes: impl IntoIterator<Item = (Uuid, &'a super::region::Mailbox)>,
    wait: std::time::Duration,
) {
    let slots: Vec<i16> = super::entity_slots::all_player_slots().collect();
    let mut pending = Vec::new();
    for (uuid, mailbox) in mailboxes {
        let (reply, received) = std::sync::mpsc::channel();
        mailbox.lock().unwrap_or_else(|e| e.into_inner()).push_back(
            super::region::Command::ReadSlots {
                slots: slots.clone(),
                reply,
            },
        );
        pending.push((uuid, received));
    }
    let deadline = std::time::Instant::now() + wait;
    let mut read = Vec::new();
    for (uuid, received) in pending {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        let Ok(stacks) = received.recv_timeout(left) else {
            continue;
        };
        // The region drops slots it cannot resolve; a short answer cannot be aligned with the
        // request, so it is not published.
        if stacks.len() != slots.len() {
            continue;
        }
        let held = slots
            .iter()
            .zip(&stacks)
            .filter(|(_, stack)| !stack.is_empty())
            .map(|(slot, stack)| (*slot, (*stack).clone()))
            .collect();
        read.push((uuid, held));
    }
    let mut index = index.lock().unwrap_or_else(|e| e.into_inner());
    index.player_slots.clear();
    index.player_slots.extend(read);
}

impl EntityIndex {
    pub fn entries(&self) -> impl Iterator<Item = &CommandEntity> {
        self.published
            .values()
            .filter_map(|entry| entry.entity.as_ref())
    }

    pub fn get(&self, uuid: Uuid) -> Option<&CommandEntity> {
        self.published
            .get(&uuid)
            .and_then(|entry| entry.entity.as_ref())
    }

    /// Adds or removes a tag on the published snapshot, so the next command sees it at once.
    /// Returns whether anything changed.
    pub fn set_tag(&mut self, uuid: Uuid, name: &str, add: bool) -> bool {
        let Some(entry) = self.published.get_mut(&uuid) else {
            return false;
        };
        let Some(entity) = entry.entity.as_mut() else {
            return false;
        };
        let changed = if add {
            entity.tags.insert(name.to_owned())
        } else {
            entity.tags.remove(name)
        };
        if changed {
            entry.held = HELD_PUBLISHES;
        }
        changed
    }

    pub fn equipment_of(&self, uuid: Uuid) -> Option<&ferrite_entity::Equipment> {
        self.published
            .get(&uuid)
            .and_then(|entry| entry.equipment.as_ref())
    }

    /// Records who created `entity` (used by `sync` and by tests).
    pub fn set_origin(&mut self, entity: Uuid, origin: Uuid) {
        self.published.entry(entity).or_default().origin = Some(origin);
    }

    /// The data of `uuid` as `/data` and selectors show it.
    pub fn visible_nbt_of(&self, uuid: Uuid) -> Option<ferrite_nbt::Compound> {
        self.nbt_of(uuid).map(super::entity_layout::visible)
    }

    /// Publishes an entity a command just created, so that the next command finds it before its
    /// region has ticked.
    pub fn announce(&mut self, record: ferrite_entity::EntityRecord, dimension: super::Dimension) {
        let mut store = EntityStore::default();
        self.removed.remove(&record.data.uuid);
        store.insert(record);
        self.sync_store(
            &store,
            dimension,
            &mut OwnedSet::default(),
            &mut OwnedSet::default(),
        );
    }

    /// Whether a command changed `uuid` so recently that its region may not know yet.
    pub fn is_held(&self, uuid: Uuid) -> bool {
        self.published.get(&uuid).is_none_or(|entry| entry.held > 0)
    }

    /// The save-NBT compound for `uuid`, materialized from this tick's snapshot when a command
    /// reads it. Repeated reads after a command write return the written compound directly.
    pub fn nbt_of(&self, uuid: Uuid) -> Option<ferrite_nbt::Compound> {
        let entry = self.published.get(&uuid)?;
        entry.nbt.clone().or_else(|| {
            entry
                .snapshot
                .as_ref()
                .and_then(super::entity_save::entity_to_nbt)
        })
    }

    /// Updates the published save-NBT compound for `uuid` after a command write.
    pub fn set_nbt(&mut self, uuid: Uuid, nbt: ferrite_nbt::Compound) {
        let entry = self.published.entry(uuid).or_default();
        entry.nbt = Some(nbt);
        entry.held = HELD_PUBLISHES;
    }

    /// The non-empty slots read for player `uuid` as `(slot index, stack)`; `None` when the
    /// player was not read for the command being run.
    pub fn player_slots_of(&self, uuid: Uuid) -> Option<&[(i16, ferrite_item::ItemStack)]> {
        self.player_slots.get(&uuid).map(Vec::as_slice)
    }

    /// Records a player's slot reading for tests. Production reads go through
    /// `publish_player_slots`, which writes the map directly.
    #[cfg(test)]
    pub fn set_player_slots(&mut self, uuid: Uuid, held: Vec<(i16, ferrite_item::ItemStack)>) {
        self.player_slots.insert(uuid, held);
    }

    /// Records a command's own write to a player who was read for it.
    pub fn note_player_slot(&mut self, uuid: Uuid, slot: i16, stack: &ferrite_item::ItemStack) {
        if let Some(held) = self.player_slots.get_mut(&uuid) {
            held.retain(|(at, _)| *at != slot);
            if !stack.is_empty() {
                held.push((slot, stack.clone()));
            }
        }
    }

    /// Drops every player reading, so a later command never sees an old inventory.
    pub fn clear_player_slots(&mut self) {
        self.player_slots.clear();
    }

    /// The entity that created `uuid`, when the region published one.
    pub fn origin_of(&self, uuid: Uuid) -> Option<Uuid> {
        self.published.get(&uuid).and_then(|entry| entry.origin)
    }

    /// Moves an entry a command just teleported.
    pub fn set_place(
        &mut self,
        uuid: Uuid,
        dimension: super::Dimension,
        pos: [f64; 3],
        yaw: f32,
        pitch: f32,
    ) {
        use ferrite_nbt::{List, Tag};
        let Some(entry) = self.published.get_mut(&uuid) else {
            return;
        };
        entry.held = HELD_PUBLISHES;
        if let Some(entity) = &mut entry.entity {
            entity.dimension = dimension;
            entity.pos = pos;
            entity.yaw = yaw;
            entity.pitch = pitch;
        }
        if let Some(record) = &mut entry.snapshot {
            record.pos = ferrite_math::Vec3::new(pos[0], pos[1], pos[2]);
            record.data.yaw = yaw;
            record.data.pitch = pitch;
        }
        if let Some(nbt) = &mut entry.nbt {
            nbt.insert("Pos".into(), Tag::List(List::Double(pos.to_vec())));
            nbt.insert("Rotation".into(), Tag::List(List::Float(vec![yaw, pitch])));
        }
    }

    /// Withdraws one entry: the victim of a `/kill`, or a provisional `execute summon` entry
    /// whose spawn was refused.
    pub fn forget(&mut self, uuid: Uuid) {
        self.published.remove(&uuid);
        // Entities that never come back would pile up.
        if self.removed.len() >= 4096 {
            self.removed.clear();
        }
        self.removed.insert(uuid, HELD_PUBLISHES);
    }

    /// Adds or replaces one snapshot entry (used by tests and by `sync`).
    pub fn insert(&mut self, entity: CommandEntity) {
        let uuid = entity.uuid;
        self.published.entry(uuid).or_default().entity = Some(entity);
    }

    /// Replaces this region's entries with a fresh snapshot of `store`. `dimension` is stamped
    /// on every entry so leash resolution can reject holders outside the local dimension.
    ///
    /// Builds a region's entity snapshot outside the global `EntityIndex` mutex so multiple
    /// regions can clone their entity records concurrently without lock contention.
    ///
    /// `present` and `items` are caller-owned buffers: both are cleared and refilled, so a steady
    /// region never allocates the publish buffers per tick. `present` ends up holding this
    /// region's UUIDs and is swapped into the index by [`Self::apply_prepared`].
    pub fn prepare_sync_into(
        store: &EntityStore,
        dimension: super::Dimension,
        present: &mut OwnedSet,
        items: &mut Vec<PreparedEntityEntry>,
    ) {
        present.clear();
        present.reserve(store.len());
        items.clear();
        items.reserve(store.len());
        // The columns are parallel in dense order, so walk them together instead of resolving
        // each key through the slot table five times.
        for (((data, flags), pos), vel) in store
            .data_slice()
            .iter()
            .zip(store.all_flags())
            .zip(store.positions())
            .zip(store.velocities())
        {
            let (flags, pos, vel) = (*flags, *pos, *vel);
            if flags.has(Flags::REMOVED) {
                continue;
            }
            let uuid = data.uuid;
            present.insert(uuid);
            let entity = CommandEntity {
                called: called(data),
                uuid,
                network_id: data.id,
                kind: data.kind,
                pos: [pos.x, pos.y, pos.z],
                yaw: data.yaw,
                pitch: data.pitch,
                dimension,
                tags: data.tags.clone(),
                custom_name: data.custom_name.clone(),
                health: data.mob.as_ref().map(|mob| mob.health),
                attacker: data.mob.as_ref().and_then(|mob| mob.last_killer),
                owner: data.mob.as_ref().and_then(|mob| mob.owner),
                leasher: data
                    .mob
                    .as_ref()
                    .and_then(|mob| mob.leash.map(|(holder, _)| holder)),
                target: data.mob.as_ref().and_then(|mob| mob.target),
            };
            let origin = data
                .arrow
                .as_ref()
                .and_then(|arrow| arrow.owner)
                .or_else(|| data.item.as_ref().and_then(|item| item.thrower))
                .or_else(|| data.bobber.as_ref().map(|bobber| bobber.owner))
                .or(data.origin_owner);
            let has_mob_eq = data.mob.as_ref().is_some_and(|mob| {
                mob.equipment.iter().any(|&id| id != 0) || mob.armor != 0 || mob.saddled
            });
            let equipment = if !data.equipment.is_empty()
                || has_mob_eq
                || data.equipment.has_custom_drop_chances()
            {
                let mut eq = data.equipment.clone();
                if let Some(mob) = data.mob.as_ref() {
                    for slot in ferrite_entity::EquipmentSlot::ALL {
                        if eq.get(slot).is_none() {
                            let idx = slot.as_index();
                            if idx < ferrite_entity::mob::EQUIPMENT_SLOTS {
                                let item_id = mob.equipment[idx];
                                if item_id != 0 {
                                    eq.set(
                                        slot,
                                        Some(ferrite_item::ItemStack::with_count(item_id, 1)),
                                    );
                                }
                            } else if slot == ferrite_entity::EquipmentSlot::Body
                                && ferrite_entity::mob::can_use_equipment_slot(mob.kind, slot)
                                && mob.armor != 0
                            {
                                eq.set(
                                    slot,
                                    Some(ferrite_item::ItemStack::with_count(mob.armor, 1)),
                                );
                            } else if slot == ferrite_entity::EquipmentSlot::Saddle
                                && ferrite_entity::mob::can_use_equipment_slot(mob.kind, slot)
                                && mob.saddled
                                && let Some(saddle) = ferrite_entity::tracker::saddle_stack()
                            {
                                eq.set(slot, Some(saddle));
                            }
                        }
                    }
                }
                if !eq.is_empty() || eq.has_custom_drop_chances() {
                    Some(eq)
                } else {
                    None
                }
            } else {
                None
            };
            let record = ferrite_entity::EntityRecord {
                pos,
                vel,
                flags,
                data: data.clone_for_snapshot(),
            };
            items.push(PreparedEntityEntry {
                uuid,
                entity,
                origin,
                equipment,
                record,
            });
        }
    }

    /// Fast in-place sync from `store` into this index, avoiding per-tick `EntityRecord` and
    /// `CommandEntity` heap allocations for entities whose metadata/equipment revisions are
    /// unchanged.
    pub fn sync_store(
        &mut self,
        store: &EntityStore,
        dimension: super::Dimension,
        owned: &mut OwnedSet,
        present: &mut OwnedSet,
    ) {
        present.clear();
        present.reserve(store.len());
        for (((data, flags), pos), vel) in store
            .data_slice()
            .iter()
            .zip(store.all_flags())
            .zip(store.positions())
            .zip(store.velocities())
        {
            let (flags, pos, vel) = (*flags, *pos, *vel);
            if flags.has(Flags::REMOVED) {
                continue;
            }
            let uuid = data.uuid;
            present.insert(uuid);
            if !self.removed.is_empty()
                && let Some(left) = self.removed.get_mut(&uuid)
            {
                *left -= 1;
                if *left == 0 {
                    self.removed.remove(&uuid);
                }
                continue;
            }
            let meta_rev = data.metadata.revision();
            let equip_rev = data.equipment.revision();
            let effects_len = data.effects.len();
            let mob = data.mob.as_ref();
            let body_armor = mob.filter(|mob| mob.armor != 0).map(|mob| mob.armor);
            let mob_eq_tag = mob.map_or(0u64, |mob| {
                let eq = mob.equipment;
                let h = u64::from(mob.armor)
                    | (u64::from(mob.saddled) << 16)
                    | (u64::from(eq[0]) << 17);
                if eq[1] == 0 && eq[2] == 0 && eq[3] == 0 && eq[4] == 0 && eq[5] == 0 {
                    return h;
                }
                let mut h = h;
                for (idx, &id) in eq.iter().enumerate().skip(1) {
                    h ^= u64::from(id).rotate_left((idx as u32) * 9);
                }
                h
            });
            let origin = data
                .arrow
                .as_ref()
                .and_then(|arrow| arrow.owner)
                .or_else(|| data.item.as_ref().and_then(|item| item.thrower))
                .or_else(|| data.bobber.as_ref().map(|bobber| bobber.owner))
                .or(data.origin_owner);
            let entry = self.published.entry(uuid).or_default();
            if entry.held > 0 {
                entry.held -= 1;
                continue;
            }
            // Data a command wrote made a new entity, whose revisions may repeat the old ones.
            let rewritten = entry.nbt.take().is_some();
            entry.origin = origin;
            let same_equip = !rewritten
                && entry.equip_rev == equip_rev
                && entry.mob_body_armor == body_armor
                && entry.mob_eq_tag == mob_eq_tag;
            if let (Some(ce), Some(snap)) = (&mut entry.entity, &mut entry.snapshot)
                && entry.meta_rev == meta_rev
                && same_equip
                && entry.effects_len == effects_len
                && data.villager.is_none()
                && data.firework.is_none()
                && data.eye.is_none()
                && data.thrown_potion.is_none()
                && data.allay.is_none()
                && data.minecart.is_none()
                && data.piglin_inventory.is_none()
                && data.absorbed.is_empty()
            {
                ce.network_id = data.id;
                ce.kind = data.kind;
                ce.pos = [pos.x, pos.y, pos.z];
                ce.yaw = data.yaw;
                ce.pitch = data.pitch;
                ce.dimension = dimension;
                if ce.tags != data.tags {
                    ce.tags = data.tags.clone();
                }
                if ce.custom_name != data.custom_name {
                    ce.custom_name = data.custom_name.clone();
                }
                ce.health = mob.map(|mob| mob.health);
                ce.attacker = mob.and_then(|mob| mob.last_killer);
                ce.owner = mob.and_then(|mob| mob.owner);
                ce.leasher = mob.and_then(|mob| mob.leash.map(|(holder, _)| holder));
                ce.target = mob.and_then(|mob| mob.target);

                snap.pos = pos;
                snap.vel = vel;
                snap.flags = flags;
                snap.data.yaw = data.yaw;
                snap.data.pitch = data.pitch;
                snap.data.head_yaw = data.head_yaw;
                snap.data.tick_count = data.tick_count;
                snap.data.mob.clone_from(&data.mob);
                snap.data.arrow = data.arrow;
                snap.data.orb = data.orb;
                snap.data.bobber = data.bobber;
                snap.data.block_state = data.block_state;
                if data.falling.is_some() {
                    snap.data.falling.clone_from(&data.falling);
                }
                snap.data.fuse = data.fuse;
                snap.data.burning = data.burning;
                snap.data.stuck = data.stuck;
                // An item's age and pickup delay change every tick. Only they are copied: an
                // entity is several kilobytes, too much to clone for every item on the ground.
                if data.item.is_some() {
                    snap.data.item.clone_from(&data.item);
                }
                if !data.effects.is_empty() {
                    snap.data.effects = data.effects.clone();
                }
                if snap.data.extra != data.extra {
                    snap.data.extra = data.extra.clone();
                }
                snap.data.boat = data.boat;
                if snap.data.tags != data.tags {
                    snap.data.tags = data.tags.clone();
                }
                if snap.data.custom_name != data.custom_name {
                    snap.data.custom_name = data.custom_name.clone();
                }
                continue;
            }
            entry.entity = Some(CommandEntity {
                called: called(data),
                uuid,
                network_id: data.id,
                kind: data.kind,
                pos: [pos.x, pos.y, pos.z],
                yaw: data.yaw,
                pitch: data.pitch,
                dimension,
                tags: data.tags.clone(),
                custom_name: data.custom_name.clone(),
                health: mob.map(|mob| mob.health),
                attacker: mob.and_then(|mob| mob.last_killer),
                owner: mob.and_then(|mob| mob.owner),
                leasher: mob.and_then(|mob| mob.leash.map(|(holder, _)| holder)),
                target: mob.and_then(|mob| mob.target),
            });
            entry.equipment = None;
            let has_mob_eq = mob.is_some_and(|mob| {
                mob.equipment.iter().any(|&id| id != 0) || mob.armor != 0 || mob.saddled
            });
            if !data.equipment.is_empty() || has_mob_eq || data.equipment.has_custom_drop_chances()
            {
                let mut eq = data.equipment.clone();
                if let Some(mob) = data.mob.as_ref() {
                    for slot in ferrite_entity::EquipmentSlot::ALL {
                        if eq.get(slot).is_none() {
                            let idx = slot.as_index();
                            if idx < ferrite_entity::mob::EQUIPMENT_SLOTS {
                                let item_id = mob.equipment[idx];
                                if item_id != 0 {
                                    eq.set(
                                        slot,
                                        Some(ferrite_item::ItemStack::with_count(item_id, 1)),
                                    );
                                }
                            } else if slot == ferrite_entity::EquipmentSlot::Body
                                && ferrite_entity::mob::can_use_equipment_slot(mob.kind, slot)
                                && mob.armor != 0
                            {
                                eq.set(
                                    slot,
                                    Some(ferrite_item::ItemStack::with_count(mob.armor, 1)),
                                );
                            } else if slot == ferrite_entity::EquipmentSlot::Saddle
                                && ferrite_entity::mob::can_use_equipment_slot(mob.kind, slot)
                                && mob.saddled
                                && let Some(saddle) = ferrite_entity::tracker::saddle_stack()
                            {
                                eq.set(slot, Some(saddle));
                            }
                        }
                    }
                }
                if !eq.is_empty() || eq.has_custom_drop_chances() {
                    entry.equipment = Some(eq);
                }
            }
            entry.snapshot = Some(ferrite_entity::EntityRecord {
                pos,
                vel,
                flags,
                data: data.clone_for_snapshot(),
            });
            entry.meta_rev = meta_rev;
            entry.equip_rev = equip_rev;
            entry.effects_len = effects_len;
            entry.mob_body_armor = body_armor;
            entry.mob_eq_tag = mob_eq_tag;
        }
        std::mem::swap(owned, present);
        for uuid in present.iter() {
            if !owned.contains(uuid) {
                self.published.remove(uuid);
            }
        }
        present.clear();
    }

    /// Publishes the entries `prepare_sync_into` built, then swaps this tick's UUID set into
    /// `owned` and the set it replaces into `present`, so both buffers stay allocated.
    pub fn apply_prepared(
        &mut self,
        owned: &mut OwnedSet,
        present: &mut OwnedSet,
        items: &mut Vec<PreparedEntityEntry>,
    ) {
        for item in items.drain(..) {
            let uuid = item.uuid;
            let entry = self.published.entry(uuid).or_default();
            // Every published payload is rebuilt from this tick's snapshot; a command-written
            // save compound only lives until the next publish.
            entry.nbt = None;
            entry.equipment = None;
            entry.entity = Some(item.entity);
            entry.origin = item.origin;
            if let Some(eq) = item.equipment {
                entry.equipment = Some(eq);
            }
            entry.snapshot = Some(item.record);
        }
        // `owned` becomes this tick's set; `present` takes the previous one and is emptied, so it
        // is ready to be refilled next tick without reallocating.
        std::mem::swap(owned, present);
        for uuid in present.iter() {
            if !owned.contains(uuid) {
                self.published.remove(uuid);
            }
        }
        present.clear();
    }

    #[cfg(test)]
    pub fn sync(
        &mut self,
        owned: &mut std::collections::HashSet<Uuid>,
        store: &EntityStore,
        dimension: super::Dimension,
    ) {
        if store.is_empty() && owned.is_empty() {
            return;
        }
        let mut present = OwnedSet::default();
        let mut items = Vec::new();
        Self::prepare_sync_into(store, dimension, &mut present, &mut items);
        let mut fast: OwnedSet = owned.iter().copied().collect();
        self.apply_prepared(&mut fast, &mut present, &mut items);
        *owned = fast.into_iter().collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrite_entity::{EntityData, EntityRecord, allocate_id, random_uuid};
    use ferrite_math::Vec3;

    fn record(x: f64, y: f64, z: f64) -> EntityRecord {
        EntityRecord {
            pos: Vec3::new(x, y, z),
            vel: Vec3::ZERO,
            flags: Flags::default(),
            data: EntityData::new(allocate_id(), random_uuid(), 71, 0.25, 0.25),
        }
    }

    #[test]
    fn a_publish_of_the_old_state_does_not_undo_a_command() {
        let mut index = EntityIndex::default();
        let (mut owned, mut scratch) = (OwnedSet::default(), OwnedSet::default());
        let mut store = EntityStore::default();
        let dimension = super::super::Dimension::Overworld;
        let kept = record(1.0, 64.0, 1.0);
        let killed = record(2.0, 64.0, 2.0);
        let (kept_id, killed_id) = (kept.data.uuid, killed.data.uuid);
        store.insert(kept);
        store.insert(killed);
        index.sync_store(&store, dimension, &mut owned, &mut scratch);
        index.set_place(kept_id, dimension, [9.0, 70.0, 9.0], 0.0, 0.0);
        index.forget(killed_id);
        index.sync_store(&store, dimension, &mut owned, &mut scratch);
        assert_eq!(index.get(kept_id).unwrap().pos, [9.0, 70.0, 9.0]);
        assert!(index.get(killed_id).is_none());
        // The region has had its say: what it publishes counts again.
        for _ in 0..HELD_PUBLISHES {
            index.sync_store(&store, dimension, &mut owned, &mut scratch);
        }
        assert_eq!(index.get(kept_id).unwrap().pos, [1.0, 64.0, 1.0]);
        assert!(index.get(killed_id).is_some());
    }

    #[test]
    fn player_slots_are_read_through_the_mailbox_and_replace_the_last_reading() {
        use super::super::region::{Command, Mailbox};
        use ferrite_item::ItemStack;
        let player = Uuid::from_u128(0x61);
        let silent = Uuid::from_u128(0x62);
        let mailbox = Mailbox::default();
        let quiet = Mailbox::default();
        let sword = ferrite_item::item_id("minecraft:diamond_sword").expect("item");
        let answering = {
            let mailbox = mailbox.clone();
            std::thread::spawn(move || {
                // A stand-in for the owning region: answers one `ReadSlots` from its inventory,
                // a sword in the selected slot (-1) and dirt in container slot 8.
                let dirt = ferrite_item::item_id("minecraft:dirt").expect("item");
                loop {
                    let command = mailbox.lock().unwrap().pop_front();
                    if let Some(Command::ReadSlots { slots, reply }) = command {
                        let stacks = slots
                            .iter()
                            .map(|slot| match slot {
                                -1 => ItemStack::with_count(sword, 1),
                                8 => ItemStack::with_count(dirt, 64),
                                _ => ItemStack::empty(),
                            })
                            .collect();
                        let _ = reply.send(stacks);
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            })
        };
        let index = std::sync::Mutex::new(EntityIndex::default());
        index
            .lock()
            .unwrap()
            .set_player_slots(silent, vec![(0, ferrite_item::ItemStack::new(1))]);
        publish_player_slots(
            &index,
            [(player, &mailbox), (silent, &quiet)],
            std::time::Duration::from_millis(400),
        );
        answering.join().unwrap();
        let index = index.lock().unwrap();
        let dirt = ferrite_item::item_id("minecraft:dirt").expect("item");
        assert_eq!(
            index.player_slots_of(player),
            Some(
                &[
                    (-1, ferrite_item::ItemStack::new(sword)),
                    (8, ferrite_item::ItemStack::with_count(dirt, 64))
                ][..]
            )
        );
        // A player who did not answer is unpublished, and the earlier reading is gone.
        assert_eq!(index.player_slots_of(silent), None);
        // Nothing was queued for the quiet player beyond the one read it never answered.
        assert_eq!(quiet.lock().unwrap().len(), 1);
    }

    #[test]
    fn only_commands_that_can_ask_about_inventories_trigger_a_read() {
        assert!(reads_entity_slots(
            "execute if items entity @s weapon.mainhand *"
        ));
        assert!(reads_entity_slots(
            "execute unless slots entity @a armor.head run say x"
        ));
        assert!(!reads_entity_slots(
            "execute if items block 0 0 0 container.0 *"
        ));
        assert!(!reads_entity_slots("say hello"));
    }

    #[test]
    fn sync_publishes_and_forgets_region_entities() {
        let mut store = EntityStore::default();
        let key = store.insert(record(1.5, 64.0, 2.5));
        let uuid = store.data(key).unwrap().uuid;
        store.data_mut(key).unwrap().tags.insert("boss".into());

        let mut index = EntityIndex::default();
        let mut owned = std::collections::HashSet::new();
        index.sync(&mut owned, &store, crate::game::Dimension::Overworld);
        assert_eq!(owned, std::collections::HashSet::from([uuid]));
        let entry = index.get(uuid).expect("published entity");
        assert_eq!(entry.pos, [1.5, 64.0, 2.5]);
        assert_eq!(entry.dimension, crate::game::Dimension::Overworld);
        assert!(entry.tags.contains("boss"));

        store.remove(key);
        index.sync(&mut owned, &store, crate::game::Dimension::Overworld);
        assert_eq!(index.entries().count(), 0);
        assert!(owned.is_empty());

        // A removed entity is not published even before its slot is swept.
        let key = store.insert(record(3.5, 64.0, 3.5));
        let uuid = store.data(key).unwrap().uuid;
        store.flags_mut(key).unwrap().set(Flags::REMOVED, true);
        index.sync(&mut owned, &store, crate::game::Dimension::Overworld);
        assert!(index.get(uuid).is_none());
    }

    #[test]
    fn a_later_publish_updates_the_age_of_an_item_in_place() {
        let mut store = EntityStore::default();
        let key = store.insert(record(0.5, 64.0, 0.5));
        let uuid = store.data(key).unwrap().uuid;
        store.data_mut(key).unwrap().item = Some(Default::default());

        let mut index = EntityIndex::default();
        let mut owned = std::collections::HashSet::new();
        index.sync(&mut owned, &store, crate::game::Dimension::Overworld);
        store.data_mut(key).unwrap().item.as_mut().unwrap().age = 7;
        index.sync(&mut owned, &store, crate::game::Dimension::Overworld);

        let snapshot = index.published[&uuid].snapshot.as_ref().unwrap();
        assert_eq!(snapshot.data.item.as_ref().unwrap().age, 7);
    }

    #[test]
    fn a_published_snapshot_keeps_its_metadata_until_the_next_publish() {
        use ferrite_entity::mob::{MobKind, new_mob};
        use ferrite_protocol::packets::play::MetaValue;
        let mut store = EntityStore::default();
        let sheep = store.insert(new_mob(
            MobKind::Sheep,
            Vec3::new(0.5, 64.0, 0.5),
            &mut ferrite_entity::Rng::new(3),
        ));
        let uuid = store.data(sheep).unwrap().uuid;
        let mut index = EntityIndex::default();
        let mut owned = std::collections::HashSet::new();
        let dim = crate::game::Dimension::Overworld;
        let published_wool = |index: &EntityIndex| {
            index.published[&uuid]
                .snapshot
                .as_ref()
                .and_then(|record| record.data.metadata.get(ferrite_entity::sheep::WOOL_INDEX))
                .cloned()
        };
        index.sync(&mut owned, &store, dim);
        let before = published_wool(&index);
        assert!(matches!(before, Some(MetaValue::Byte(_))));
        // The live metadata changes during the next tick; commands still see the published
        // value until the region publishes again.
        store
            .data_mut(sheep)
            .unwrap()
            .metadata
            .set(ferrite_entity::sheep::WOOL_INDEX, MetaValue::Byte(0x1b));
        assert_eq!(published_wool(&index), before);
        // An entity spawned in the same tick is published together with the changed one.
        let fresh = store.insert(record(9.5, 64.0, 9.5));
        let fresh_uuid = store.data(fresh).unwrap().uuid;
        index.sync(&mut owned, &store, dim);
        assert_eq!(published_wool(&index), Some(MetaValue::Byte(0x1b)));
        assert_eq!(
            index.get(fresh_uuid).map(|entry| entry.pos),
            Some([9.5, 64.0, 9.5])
        );
        assert!(index.nbt_of(fresh_uuid).is_some());
    }

    #[test]
    fn sync_publishes_a_mobs_relations_for_execute_on() {
        use ferrite_entity::mob::{MobKind, new_mob};
        let mut store = EntityStore::default();
        let owner = Uuid::from_u128(0x0a);
        let target = Uuid::from_u128(0x0b);
        let wolf = store.insert(new_mob(
            MobKind::Wolf,
            Vec3::new(0.5, 64.0, 0.5),
            &mut ferrite_entity::Rng::new(3),
        ));
        let key = store.data(wolf).map(|data| data.uuid).unwrap();
        {
            let state = ferrite_entity::mob::state_mut(&mut store, wolf).unwrap();
            state.owner = Some(owner);
            state.leash = Some((owner, 7));
            state.target = Some(target);
            state.last_killer = Some(target);
        }
        let mut index = EntityIndex::default();
        index.sync(
            &mut std::collections::HashSet::new(),
            &store,
            crate::game::Dimension::Overworld,
        );
        let entry = index.get(key).expect("published wolf");
        assert_eq!(entry.owner, Some(owner));
        assert_eq!(entry.leasher, Some(owner));
        assert_eq!(entry.target, Some(target));
        assert_eq!(entry.attacker, Some(target));
    }

    #[test]
    fn sync_publishes_a_mobs_current_health() {
        use ferrite_entity::mob::{MobKind, new_mob};
        let mut store = EntityStore::default();
        let pig = store.insert(new_mob(
            MobKind::Pig,
            Vec3::new(0.5, 64.0, 0.5),
            &mut ferrite_entity::Rng::new(3),
        ));
        let plain = store.insert(record(5.5, 64.0, 5.5));
        ferrite_entity::mob::state_mut(&mut store, pig)
            .unwrap()
            .health = 4.0;
        let mut index = EntityIndex::default();
        index.sync(
            &mut std::collections::HashSet::new(),
            &store,
            crate::game::Dimension::Overworld,
        );
        let uuid = store.data(pig).unwrap().uuid;
        assert_eq!(index.get(uuid).unwrap().health, Some(4.0));
        let other = store.data(plain).unwrap().uuid;
        assert_eq!(index.get(other).unwrap().health, None);
    }

    #[test]
    fn sync_publishes_who_created_an_arrow_or_threw_an_item() {
        use ferrite_entity::Rng;
        let shooter = Uuid::from_u128(0x5);
        let mut store = EntityStore::default();
        let arrow = store.insert(ferrite_entity::arrow::new_arrow(
            Vec3::new(0.5, 64.0, 0.5),
            Vec3::ZERO,
            2.0,
            Some(shooter),
            &mut Rng::new(1),
        ));
        let tnt = store.insert(ferrite_entity::tnt::new_primed_tnt_owned(
            Vec3::new(1.5, 64.0, 1.5),
            80,
            Some(shooter),
        ));
        let cloud_record =
            ferrite_entity::potion::PotionCloud::lingering(Vec3::new(2.5, 64.0, 2.5), &[])
                .with_owner(Some(shooter))
                .spawn_record();
        let cloud = store.insert(cloud_record);
        let plain = store.insert(record(5.5, 64.0, 5.5));
        let mut index = EntityIndex::default();
        let mut owned = std::collections::HashSet::new();
        index.sync(&mut owned, &store, crate::game::Dimension::Overworld);
        let arrow_uuid = store.data(arrow).unwrap().uuid;
        let tnt_uuid = store.data(tnt).unwrap().uuid;
        let cloud_uuid = store.data(cloud).unwrap().uuid;
        assert_eq!(index.origin_of(arrow_uuid), Some(shooter));
        assert_eq!(index.origin_of(tnt_uuid), Some(shooter));
        assert_eq!(index.origin_of(cloud_uuid), Some(shooter));
        assert_eq!(index.origin_of(store.data(plain).unwrap().uuid), None);
        store.remove(arrow);
        index.sync(&mut owned, &store, crate::game::Dimension::Overworld);
        assert_eq!(
            index.origin_of(arrow_uuid),
            None,
            "forgotten with the entity"
        );
    }

    /// A store with the kinds of entity that publish different parts of their state.
    fn mixed_store(rng: &mut ferrite_entity::Rng) -> EntityStore {
        use ferrite_entity::mob::{MobKind, new_mob};
        use ferrite_protocol::packets::play::ItemStack;
        let mut store = EntityStore::default();
        for i in 0..8 {
            let at = Vec3::new(f64::from(i), 64.0, 0.5);
            for kind in [MobKind::Sheep, MobKind::Zombie, MobKind::Villager] {
                store.insert(new_mob(kind, at, rng));
            }
            let stone = ItemStack {
                count: 1 + i,
                item_id: 1,
            };
            store.insert(ferrite_entity::item::new_item(at, Vec3::ZERO, stone, rng));
            store.insert(ferrite_entity::arrow::new_arrow(
                at,
                Vec3::ZERO,
                2.0,
                Some(Uuid::from_u128(5)),
                rng,
            ));
            store.insert(ferrite_entity::tnt::new_primed_tnt_owned(at, 80, None));
            store.insert(record(f64::from(i), 70.0, 3.0));
        }
        store
    }

    #[test]
    fn publishing_in_place_gives_what_a_first_publish_gives() {
        let dimension = crate::game::Dimension::Overworld;
        let mut rng = ferrite_entity::Rng::new(11);
        let mut store = mixed_store(&mut rng);
        let mut index = EntityIndex::default();
        let (mut owned, mut scratch) = (OwnedSet::default(), OwnedSet::default());
        for round in 0..24_u32 {
            index.sync_store(&store, dimension, &mut owned, &mut scratch);
            let mut fresh = EntityIndex::default();
            fresh.sync_store(
                &store,
                dimension,
                &mut OwnedSet::default(),
                &mut OwnedSet::default(),
            );
            assert_eq!(index.entries().count(), store.len());
            for data in store.data_slice() {
                let uuid = data.uuid;
                assert_eq!(index.get(uuid), fresh.get(uuid), "round {round}");
                assert_eq!(index.nbt_of(uuid), fresh.nbt_of(uuid), "round {round}");
                assert_eq!(index.origin_of(uuid), fresh.origin_of(uuid));
                assert_eq!(index.equipment_of(uuid), fresh.equipment_of(uuid));
            }
            let keys = store.keys().to_vec();
            for (i, key) in (0_u32..).zip(keys) {
                if (i + round) % 3 == 0 {
                    continue;
                }
                let pos = store.pos(key).unwrap();
                store.set_pos(key, pos + Vec3::new(0.25, 0.0, 0.5));
                store.set_vel(key, Vec3::new(0.0, f64::from(round), 0.0));
                let data = store.data_mut(key).unwrap();
                data.tick_count += 1;
                data.yaw += 1.0;
                if let Some(mob) = data.mob.as_mut() {
                    mob.health -= 0.25;
                    mob.target = (round % 2 == 0).then(|| Uuid::from_u128(u128::from(round)));
                    mob.fire = round as u16;
                    mob.saddled = round % 5 == 0;
                }
                if let Some(item) = data.item.as_mut() {
                    item.age += 1;
                    item.target = (round % 4 == 0).then(|| Uuid::from_u128(9));
                }
                if let Some(arrow) = data.arrow.as_mut() {
                    arrow.age += 1;
                    arrow.stuck = round % 2 == 0;
                }
                if let Some(fuse) = data.fuse.as_mut() {
                    *fuse -= 1;
                }
                if round % 7 == 0 {
                    data.tags.insert(format!("r{round}"));
                }
            }
        }
    }

    #[test]
    #[ignore = "benchmark; run explicitly in release mode"]
    fn bench_sync_store_items_and_sheep() {
        use ferrite_entity::mob::{MobKind, new_mob};
        use ferrite_protocol::packets::play::ItemStack;
        let dimension = crate::game::Dimension::Overworld;
        let mut rng = ferrite_entity::Rng::new(3);
        let mut items = EntityStore::default();
        for i in 0..4096 {
            let at = Vec3::new(f64::from(i % 64) + 0.5, 65.0, f64::from(i / 64) + 0.5);
            let stone = ItemStack {
                count: 1,
                item_id: 1,
            };
            items.insert(ferrite_entity::item::new_item(
                at,
                Vec3::ZERO,
                stone,
                &mut rng,
            ));
        }
        let mut sheep = EntityStore::default();
        for i in 0..2116 {
            let at = Vec3::new(f64::from(i % 46) * 2.0, 65.0, f64::from(i / 46) * 2.0);
            sheep.insert(new_mob(MobKind::Sheep, at, &mut rng));
        }
        for (name, store) in [("items", items), ("sheep", sheep)] {
            let mut index = EntityIndex::default();
            let (mut owned, mut scratch) = (OwnedSet::default(), OwnedSet::default());
            for _ in 0..50 {
                index.sync_store(&store, dimension, &mut owned, &mut scratch);
            }
            let start = std::time::Instant::now();
            for _ in 0..400 {
                index.sync_store(&store, dimension, &mut owned, &mut scratch);
            }
            let micros = start.elapsed().as_secs_f64() * 1e6 / 400.0;
            println!("publish-{name},{micros:.1}");
        }
    }
}
