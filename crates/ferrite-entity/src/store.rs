//! Region-local entity storage.
//!
//! An [`EntityStore`] holds the entities of one region. Slots are generational (a removed
//! entity's [`EntityKey`] never resolves again) and map to a dense index; the per-tick hot
//! fields (position, velocity, bounding box and flags) live in parallel dense columns so
//! physics and tracking passes walk contiguous memory, while everything else sits in a dense
//! [`EntityData`] column beside them. Removal swaps the last entity into the hole, so the
//! columns never have gaps.
//!
//! Every entity is also listed in the [`SectionIndex`] under the chunk section that contains
//! its position, which [`EntityStore::query`] uses for range and collision queries.
//!
//! Folia rule: a store is only touched by the region that owns it. Entities move between
//! regions by value as [`EntityRecord`]s: [`EntityStore::split`] and [`EntityStore::merge`]
//! follow the regionizer, and [`EntityStore::take_crossing`] removes entities that walked into
//! another region section so the caller can hand them to the owner of their new chunk.

use crate::arrow::ArrowState;
use crate::effect::ActiveEffects;
use crate::experience::OrbState;
use crate::guard::{Blame, Blow, DamageGuard, EntityGuard, Question};
use crate::id::EntityKey;
use crate::index::{Cell, SectionIndex};
use crate::item::ItemState;
use crate::metadata::Metadata;
use crate::mob::{MobKind, MobState};
use crate::tracker::TrackerState;
use crate::villager::VillagerState;
use ferrite_math::{AABB, FloorInt, Vec3};
use ferrite_protocol::{
    Encode,
    packets::play::{MetaEntry, MetaValue},
};
use std::collections::{BTreeSet, HashMap};
use uuid::Uuid;

/// Chunk shift of a region section, matching `ferrite_region::Regionizer::default()`.
pub const DEFAULT_REGION_SHIFT: u32 = 4;

/// Boolean entity state, kept in the hot `flags` column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct Flags(pub u16);

impl Flags {
    pub const ON_GROUND: u16 = 1;
    pub const HORIZONTAL_COLLISION: u16 = 1 << 1;
    pub const VERTICAL_COLLISION: u16 = 1 << 2;
    /// Vanilla's `needsSync`: send position and velocity this tick even off-interval.
    pub const NEEDS_SYNC: u16 = 1 << 3;
    pub const NO_GRAVITY: u16 = 1 << 4;
    /// Removed this tick; dropped from the store after trackers have seen it.
    pub const REMOVED: u16 = 1 << 5;
    /// Moved by a teleport; trackers send a teleport instead of a delta move.
    pub const TELEPORTED: u16 = 1 << 6;
    pub const NO_PHYSICS: u16 = 1 << 7;
    /// `Entity.isInvulnerable`: only creative players and the void hurt it.
    pub const INVULNERABLE: u16 = 1 << 8;
    /// `Entity.isSilent`: it makes no sound.
    pub const SILENT: u16 = 1 << 9;
    /// It has moved down since it last stood on something (`fallDistance` above zero).
    pub const FALLING: u16 = 1 << 10;

    pub fn has(self, flag: u16) -> bool {
        self.0 & flag != 0
    }

    pub fn set(&mut self, flag: u16, on: bool) {
        if on {
            self.0 |= flag;
        } else {
            self.0 &= !flag;
        }
    }
}

/// Everything about an entity except its hot columns.
#[derive(Debug, Clone)]
pub struct EntityData {
    /// Network id, from [`crate::allocate_id`].
    pub id: i32,
    pub uuid: Uuid,
    /// Entity type protocol id (`ferrite_data::entity_props`).
    pub kind: u16,
    /// Box width and height in blocks.
    pub width: f64,
    pub height: f64,
    pub yaw: f32,
    pub pitch: f32,
    pub head_yaw: f32,
    /// Ticks lived, vanilla's `tickCount`.
    pub tick_count: u32,
    /// Synched data values.
    pub metadata: Metadata,
    /// Tracker state; travels with the entity between regions.
    pub tracker: TrackerState,
    /// Item entity state, for `minecraft:item`.
    pub item: Option<ItemState>,
    /// Arrow state, for `minecraft:arrow`.
    pub arrow: Option<ArrowState>,
    /// Living state, for the modelled mobs. Boxed because it is over three kilobytes, which every
    /// item, arrow and orb would carry otherwise, here and in its command snapshot.
    pub mob: Option<Box<MobState>>,
    /// Path waypoints of a mob as block positions (`PathNavigation.getPath`), of which
    /// [`MobState::path_len`] are in use. Saves and commands never read them, so they stay out of
    /// the state that every publish copies.
    pub path: Vec<[i32; 3]>,
    /// Experience-orb state, for `minecraft:experience_orb`.
    pub orb: Option<OrbState>,
    /// Trade and profession state, for `minecraft:villager`.
    pub villager: Option<Box<VillagerState>>,
    /// Fishing bobber state, for `minecraft:fishing_bobber`. Vanilla never saves bobbers.
    pub bobber: Option<crate::bobber::BobberState>,
    /// The `data` field of the spawn packet; a bobber sends its owner's network id.
    pub spawn_data: i32,
    /// Active mob effects (`LivingEntity.activeEffects`), one per effect id.
    pub effects: ActiveEffects,
    /// Block state carried by a falling block (vanilla `FallingBlockEntity.blockState`).
    pub block_state: Option<u16>,
    /// How that falling block falls and what becomes of it.
    pub falling: Option<Box<crate::falling::Falling>>,
    /// Remaining fuse ticks of a primed TNT entity (vanilla `PrimedTnt.fuse`).
    pub fuse: Option<i32>,
    /// Creator/owner UUID for traceable non-mob entities (`PrimedTnt.owner`, `AreaEffectCloud.owner`).
    pub origin_owner: Option<Uuid>,
    /// Firework rocket state, for `minecraft:firework_rocket`.
    pub firework: Option<crate::firework::FireworkState>,
    /// Eye of ender state, for `minecraft:eye_of_ender`.
    pub eye: Option<crate::eye::EyeState>,
    pub bolt: Option<crate::lightning::Bolt>,
    /// Potion stack carried by a thrown splash or lingering potion so it crosses region
    /// transfers by value alongside the entity record.
    pub thrown_potion: Option<ferrite_item::ItemStack>,
    /// Components of the item in an item frame; its id and count are in the metadata.
    pub framed: Option<Box<ferrite_item::ComponentPatch>>,
    /// Optional custom name text (not yet encoded in 26.3 component metadata until text components land).
    pub custom_name: Option<String>,
    /// Generic six-slot equipment (main hand, off hand, feet, legs, chest, head).
    pub equipment: crate::equipment::Equipment,
    /// Eight-slot internal inventory for `minecraft:piglin`.
    pub piglin_inventory: Option<crate::piglin::PiglinInventory>,
    /// Delivery state for `minecraft:allay`: the item it was given, its cargo and the pickup
    /// cooldown.
    pub allay: Option<Box<crate::allay::AllayState>>,
    /// Stacks a sulfur cube absorbed (`SulfurCube` contents), dropped when it dies.
    pub absorbed: Vec<ferrite_item::ItemStack>,
    /// Functional minecart state: furnace fuel/push, spawner NBT and command block NBT.
    pub minecart: Option<Box<crate::vehicle::MinecartState>>,
    /// `Entity.remainingFireTicks` of a vehicle; mobs keep theirs in their own state.
    pub burning: i32,
    /// `Entity.stuckSpeedMultiplier`: how much of its next step a web leaves it.
    pub stuck: Vec3,
    /// The last paddle input a client sent for a boat.
    pub boat: Option<crate::vehicle::BoatState>,
    /// Scoreboard tags (`/tag`), which entity selectors match with `tag=`.
    pub tags: BTreeSet<String>,
    /// Saved fields of the vanilla layout that nothing here simulates. They are kept so that a
    /// save, `/data` and `/summon` lose nothing; empty for most entities.
    pub extra: ferrite_nbt::Compound,
    /// Section the entity is listed under in the index.
    cell: Cell,
    /// Region section (chunk coordinates shifted by the store's shift) the entity was in when
    /// it entered this store.
    home: (i32, i32),
}

/// Metadata values as clients get them: a carried item brings its components along, so an
/// enchanted item glints and a framed map shows its picture.
pub(crate) fn with_item_components(
    mut values: Vec<MetaEntry>,
    item: Option<&ItemState>,
    framed: Option<&ferrite_item::ComponentPatch>,
    potion: Option<&ferrite_item::ItemStack>,
) -> Vec<MetaEntry> {
    let (index, components) = if let Some(item) = item {
        (crate::metadata::item::ITEM, &item.components)
    } else if let Some(framed) = framed {
        (crate::non_mob::ITEM_FRAME_ITEM_INDEX, framed)
    } else if let Some(potion) = potion {
        (crate::metadata::thrown::ITEM, &potion.components)
    } else {
        return values;
    };
    if !components.is_empty()
        && let Some(entry) = values.iter_mut().find(|entry| entry.index == index)
        && let MetaValue::ItemStack(plain) = entry.value
        && let Ok(id) = u16::try_from(plain.item_id)
        && plain.count > 0
    {
        let mut stack = ferrite_item::ItemStack::with_count(id, plain.count);
        stack.components = components.clone();
        let mut bytes = Vec::new();
        stack.encode(&mut bytes);
        entry.value = MetaValue::EncodedItemStack(bytes.into());
    }
    values
}

impl EntityData {
    pub fn new(id: i32, uuid: Uuid, kind: u16, width: f64, height: f64) -> Self {
        Self {
            id,
            uuid,
            kind,
            width,
            height,
            yaw: 0.0,
            pitch: 0.0,
            head_yaw: 0.0,
            tick_count: 0,
            metadata: Metadata::default(),
            tracker: TrackerState::default(),
            item: None,
            arrow: None,
            mob: None,
            path: Vec::new(),
            orb: None,
            villager: None,
            bobber: None,
            spawn_data: 0,
            effects: ActiveEffects::default(),
            block_state: None,
            falling: None,
            fuse: None,
            origin_owner: None,
            firework: None,
            eye: None,
            bolt: None,
            thrown_potion: None,
            framed: None,
            custom_name: None,
            equipment: crate::equipment::Equipment::new(),
            piglin_inventory: None,
            allay: None,
            absorbed: Vec::new(),
            minecart: None,
            burning: 0,
            stuck: Vec3::ZERO,
            boat: None,
            tags: BTreeSet::new(),
            extra: ferrite_nbt::Compound::new(),
            cell: Cell::new(0, 0, 0),
            home: (0, 0),
        }
    }

    /// Clones persistent entity state for command NBT snapshots without copying transient
    /// network tracking pairings (`seen_by`) or the path being walked.
    pub fn clone_for_snapshot(&self) -> Self {
        Self {
            id: self.id,
            uuid: self.uuid,
            kind: self.kind,
            width: self.width,
            height: self.height,
            yaw: self.yaw,
            pitch: self.pitch,
            head_yaw: self.head_yaw,
            tick_count: self.tick_count,
            metadata: self.metadata.clone(),
            tracker: TrackerState::default(),
            item: self.item.clone(),
            arrow: self.arrow,
            mob: self.mob.clone(),
            path: Vec::new(),
            orb: self.orb,
            villager: self.villager.clone(),
            bobber: self.bobber,
            spawn_data: self.spawn_data,
            effects: self.effects.clone(),
            block_state: self.block_state,
            falling: self.falling.clone(),
            fuse: self.fuse,
            origin_owner: self.origin_owner,
            firework: self.firework.clone(),
            eye: self.eye.clone(),
            bolt: self.bolt.clone(),
            thrown_potion: self.thrown_potion.clone(),
            framed: self.framed.clone(),
            custom_name: self.custom_name.clone(),
            equipment: self.equipment.clone(),
            piglin_inventory: self.piglin_inventory.clone(),
            allay: self.allay.clone(),
            absorbed: self.absorbed.clone(),
            minecart: self.minecart.clone(),
            burning: self.burning,
            stuck: self.stuck,
            boat: self.boat,
            tags: self.tags.clone(),
            extra: self.extra.clone(),
            cell: self.cell,
            home: self.home,
        }
    }

    /// Takes over the state of `other`, a changed copy of this entity, but stays the same entity:
    /// its ids, its viewers, the path it walks and its place in the store remain. Viewers get
    /// every synched value that differs.
    pub fn replace_state(&mut self, other: Self) {
        let old = std::mem::replace(self, other);
        self.id = old.id;
        self.uuid = old.uuid;
        self.tracker = old.tracker;
        // A snapshot says how far along the path the mob is, but leaves the path itself out.
        self.path = old.path;
        self.cell = old.cell;
        self.home = old.home;
        let new = std::mem::replace(&mut self.metadata, old.metadata);
        self.metadata.take_values(&new);
    }

    /// The bounding box of an entity of this size standing at `pos`.
    pub fn bounding_box(&self, pos: Vec3) -> AABB {
        let half = self.width / 2.0;
        AABB::new(
            pos.x - half,
            pos.y,
            pos.z - half,
            pos.x + half,
            pos.y + self.height,
            pos.z + half,
        )
    }
}

/// One entity by value: what moves between stores.
#[derive(Debug, Clone)]
pub struct EntityRecord {
    pub pos: Vec3,
    pub vel: Vec3,
    pub flags: Flags,
    pub data: EntityData,
}

impl EntityRecord {
    /// The chunk the entity stands in.
    pub fn chunk(&self) -> (i32, i32) {
        chunk_of(self.pos)
    }
}

/// The chunk containing a position.
pub fn chunk_of(pos: Vec3) -> (i32, i32) {
    ((pos.x.floor_i32()) >> 4, (pos.z.floor_i32()) >> 4)
}

#[derive(Debug, Clone, Copy)]
struct Slot {
    generation: u32,
    /// Dense index, or [`FREE`] when the slot is unused.
    dense: u32,
}

const FREE: u32 = u32::MAX;

/// Per-category entity counts maintained on `insert`/`remove` so per-tick subsystem passes
/// (items, arrows, vehicles, TNT, lightning, etc.) can skip empty categories in O(1) with zero
/// `keys().to_vec()` allocations.
#[derive(Debug, Default, Clone, Copy)]
struct CategoryCounts {
    items: u32,
    arrows: u32,
    orbs: u32,
    villagers: u32,
    falling: u32,
    tnt: u32,
    fireworks: u32,
    eyes: u32,
    vehicles: u32,
    lightning: u32,
    fangs: u32,
    dragons: u32,
}

impl CategoryCounts {
    fn adjust(&mut self, data: &EntityData, delta: i32) {
        let apply = |slot: &mut u32| {
            if delta > 0 {
                *slot = slot.saturating_add(delta as u32);
            } else {
                *slot = slot.saturating_sub((-delta) as u32);
            }
        };
        if data.item.is_some() {
            apply(&mut self.items);
        }
        if data.arrow.is_some() {
            apply(&mut self.arrows);
        }
        if data.orb.is_some() {
            apply(&mut self.orbs);
        }
        if data.villager.is_some() {
            apply(&mut self.villagers);
        }
        if data.block_state.is_some() {
            apply(&mut self.falling);
        }
        if data.fuse.is_some() {
            apply(&mut self.tnt);
        }
        if data.firework.is_some() {
            apply(&mut self.fireworks);
        }
        if data.eye.is_some() {
            apply(&mut self.eyes);
        }
        if data.minecart.is_some()
            || data.boat.is_some()
            || crate::vehicle::is_vehicle_name(ferrite_data::entity_props::get(data.kind).key)
        {
            apply(&mut self.vehicles);
        }
        if data.kind == crate::lightning::lightning_type() {
            apply(&mut self.lightning);
        }
        if data.kind == crate::fangs::fangs_type() {
            apply(&mut self.fangs);
        }
        if data
            .mob
            .as_ref()
            .is_some_and(|m| m.kind == MobKind::EnderDragon)
        {
            apply(&mut self.dragons);
        }
    }
}

/// The entities of one region; see the module documentation.
#[derive(Debug)]
pub struct EntityStore {
    shift: u32,
    slots: Vec<Slot>,
    free: Vec<u32>,
    keys: Vec<EntityKey>,
    pos: Vec<Vec3>,
    vel: Vec<Vec3>,
    bbox: Vec<AABB>,
    flags: Vec<Flags>,
    data: Vec<EntityData>,
    /// Keys of entities carrying a falling block state, so the falling pass does not scan
    /// every mob and item in the region each tick.
    falling_keys: Vec<EntityKey>,
    by_id: ferrite_math::fx::FxMap<i32, EntityKey>,
    index: SectionIndex,
    /// Hurt and death sounds queued by `mob::hurt_with` for the owning region to play.
    mob_sounds: Vec<MobSound>,
    /// Entity events (`Level.broadcastEntityEvent`) queued outside the AI's event list.
    statuses: Vec<(EntityKey, u8)>,
    /// Landed hits, for the damage event every viewer's client animates.
    hurts: Vec<MobHurt>,
    /// Mobs that just bit another one, for their arm swing and attack sound.
    bites: Vec<EntityKey>,
    /// Hits a player is to blame for, in order.
    credits: Vec<(EntityKey, Uuid)>,
    /// Asked before a hit lands, while somebody wants to know.
    guard: Option<DamageGuard>,
    questions: Option<EntityGuard>,
    /// The entities inserted since somebody last asked, while anybody wants to know.
    newcomers: Option<Vec<EntityKey>>,
    /// What deals the next hit.
    blame: Blame,
    /// What hurt each mob last; only kept while there is a guard.
    blames: HashMap<EntityKey, Blame>,
    categories: CategoryCounts,
}

/// A queued `LivingEntity` hurt or death sound (`getHurtSound` / `getDeathSound`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MobSound {
    pub pos: Vec3,
    pub kind: MobKind,
    pub baby: bool,
    pub death: bool,
    pub cube_size: u8,
    /// The mob's own cry when it differs from its kind's ([`crate::voice::own`]).
    pub own: Option<&'static str>,
}

/// A landed hit that starts the hurt animation (`Level.broadcastDamageEvent`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MobHurt {
    pub key: EntityKey,
    /// The mob that did it, if one did.
    pub attacker: Option<EntityKey>,
}

/// Cap on queued sounds so an unattended store cannot grow without bound.
const MOB_SOUND_CAP: usize = 512;

impl Default for EntityStore {
    fn default() -> Self {
        Self::new(DEFAULT_REGION_SHIFT)
    }
}

impl EntityStore {
    /// An empty store for regions made of `2^shift` x `2^shift` chunk sections.
    pub fn new(shift: u32) -> Self {
        Self {
            shift,
            slots: Vec::new(),
            free: Vec::new(),
            keys: Vec::new(),
            pos: Vec::new(),
            vel: Vec::new(),
            bbox: Vec::new(),
            flags: Vec::new(),
            data: Vec::new(),
            falling_keys: Vec::new(),
            by_id: Default::default(),
            index: SectionIndex::default(),
            mob_sounds: Vec::new(),
            statuses: Vec::new(),
            hurts: Vec::new(),
            bites: Vec::new(),
            credits: Vec::new(),
            guard: None,
            questions: None,
            newcomers: None,
            blame: Blame::default(),
            blames: HashMap::new(),
            categories: CategoryCounts::default(),
        }
    }

    #[inline]
    pub fn has_items(&self) -> bool {
        self.categories.items > 0
    }
    #[inline]
    pub fn has_arrows(&self) -> bool {
        self.categories.arrows > 0
    }
    #[inline]
    pub fn has_orbs(&self) -> bool {
        self.categories.orbs > 0
    }
    #[inline]
    pub fn has_villagers(&self) -> bool {
        self.categories.villagers > 0
    }
    #[inline]
    pub fn has_falling(&self) -> bool {
        self.categories.falling > 0
    }
    #[inline]
    pub fn has_tnt(&self) -> bool {
        self.categories.tnt > 0
    }
    #[inline]
    pub fn has_fireworks(&self) -> bool {
        self.categories.fireworks > 0
    }
    #[inline]
    pub fn has_eyes(&self) -> bool {
        self.categories.eyes > 0
    }
    #[inline]
    pub fn has_vehicles(&self) -> bool {
        self.categories.vehicles > 0
    }
    #[inline]
    pub fn has_lightning(&self) -> bool {
        self.categories.lightning > 0
    }
    #[inline]
    pub fn has_fangs(&self) -> bool {
        self.categories.fangs > 0
    }
    #[inline]
    pub fn has_dragons(&self) -> bool {
        self.categories.dragons > 0
    }

    /// Queues a hurt or death sound; dropped when the queue is full.
    pub fn push_mob_sound(&mut self, sound: MobSound) {
        if self.mob_sounds.len() < MOB_SOUND_CAP {
            self.mob_sounds.push(sound);
        }
    }

    /// Takes every queued hurt and death sound.
    pub fn take_mob_sounds(&mut self) -> Vec<MobSound> {
        std::mem::take(&mut self.mob_sounds)
    }

    /// Queues an entity event for the owning region to broadcast.
    pub fn push_status(&mut self, key: EntityKey, status: u8) {
        if self.statuses.len() < MOB_SOUND_CAP {
            self.statuses.push((key, status));
        }
    }

    pub fn take_statuses(&mut self) -> Vec<(EntityKey, u8)> {
        std::mem::take(&mut self.statuses)
    }

    /// Queues the damage event of a landed hit.
    pub fn push_hurt(&mut self, key: EntityKey) {
        if self.hurts.len() < MOB_SOUND_CAP {
            self.hurts.push(MobHurt {
                key,
                attacker: None,
            });
        }
    }

    /// Queues a mob's attack on another mob; the hit it just landed becomes its own.
    pub fn push_bite(&mut self, attacker: EntityKey, victim: EntityKey) {
        if let Some(hurt) = self.hurts.last_mut().filter(|h| h.key == victim) {
            hurt.attacker = Some(attacker);
        }
        if self.bites.len() < MOB_SOUND_CAP {
            self.bites.push(attacker);
        }
    }

    pub fn take_hurts(&mut self) -> Vec<MobHurt> {
        std::mem::take(&mut self.hurts)
    }

    pub fn take_bites(&mut self) -> Vec<EntityKey> {
        std::mem::take(&mut self.bites)
    }

    /// Remembers that `player` is to blame for a hit on this mob.
    pub fn push_credit(&mut self, key: EntityKey, player: Uuid) {
        if self.credits.len() < MOB_SOUND_CAP {
            self.credits.push((key, player));
        }
    }

    pub fn take_credits(&mut self) -> Vec<(EntityKey, Uuid)> {
        std::mem::take(&mut self.credits)
    }

    /// Sets who decides whether entities may hit and pick up things.
    pub fn set_questions(&mut self, guard: Option<EntityGuard>) {
        self.questions = guard;
    }

    /// Whether anybody decides about what entities do.
    pub fn questioned(&self) -> bool {
        self.questions.is_some()
    }

    pub fn allows(&self, question: Question) -> bool {
        (self.questions.as_ref()).is_none_or(|guard| guard.0(self, &question))
    }

    /// Remembers the entities that are inserted from now on, or stops doing so.
    pub fn watch_newcomers(&mut self, watch: bool) {
        self.newcomers = watch.then(Vec::new);
    }

    /// The entities inserted since the last call.
    pub fn take_newcomers(&mut self) -> Vec<EntityKey> {
        self.newcomers
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    pub fn set_guard(&mut self, guard: Option<DamageGuard>) {
        if guard.is_none() && !self.blames.is_empty() {
            self.blames = HashMap::new();
        }
        self.guard = guard;
    }

    pub fn guarded(&self) -> bool {
        self.guard.is_some()
    }

    /// Says what deals the next hit.
    pub fn blame(&mut self, blame: Blame) {
        self.blame = blame;
    }

    pub(crate) fn take_blame(&mut self) -> Blame {
        std::mem::take(&mut self.blame)
    }

    /// The damage a hit does now that the guard heard of it; `None` when it does not land.
    pub(crate) fn judge(&mut self, blow: &Blow) -> Option<f32> {
        let Some(guard) = self.guard.clone() else {
            return Some(blow.amount);
        };
        let amount = guard.judge(self, blow)?;
        self.blames.insert(blow.key, blow.blame);
        Some(amount)
    }

    /// What hurt this mob last, if that was while there was a guard.
    pub fn last_blame(&self, key: EntityKey) -> Option<Blame> {
        self.blames.get(&key).copied()
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    fn region_section(&self, pos: Vec3) -> (i32, i32) {
        let (x, z) = chunk_of(pos);
        (x >> self.shift, z >> self.shift)
    }

    /// Adds an entity and returns its key.
    pub fn insert(&mut self, record: EntityRecord) -> EntityKey {
        let EntityRecord {
            pos,
            vel,
            flags,
            mut data,
        } = record;
        let dense = self.keys.len() as u32;
        let key = match self.free.pop() {
            Some(index) => {
                let slot = &mut self.slots[index as usize];
                slot.dense = dense;
                EntityKey {
                    index,
                    generation: slot.generation,
                }
            }
            None => {
                self.slots.push(Slot {
                    generation: 0,
                    dense,
                });
                EntityKey {
                    index: self.slots.len() as u32 - 1,
                    generation: 0,
                }
            }
        };
        data.cell = Cell::containing(pos);
        data.home = self.region_section(pos);
        self.index.insert(data.cell, key);
        self.by_id.insert(data.id, key);
        self.keys.push(key);
        self.bbox.push(data.bounding_box(pos));
        self.pos.push(pos);
        self.vel.push(vel);
        self.flags.push(flags);
        self.categories.adjust(&data, 1);
        if data.block_state.is_some() {
            self.falling_keys.push(key);
        }
        self.data.push(data);
        if let Some(newcomers) = &mut self.newcomers {
            newcomers.push(key);
        }
        key
    }

    /// Dense column index of a live entity.
    #[inline]
    pub fn dense(&self, key: EntityKey) -> Option<usize> {
        let slot = self.slots.get(key.index as usize)?;
        (slot.generation == key.generation && slot.dense != FREE).then_some(slot.dense as usize)
    }

    pub fn contains(&self, key: EntityKey) -> bool {
        self.dense(key).is_some()
    }

    /// Key of the entity with a network id.
    pub fn key_of(&self, id: i32) -> Option<EntityKey> {
        self.by_id.get(&id).copied()
    }

    /// Removes an entity and returns it by value.
    pub fn remove(&mut self, key: EntityKey) -> Option<EntityRecord> {
        let dense = self.dense(key)?;
        let slot = &mut self.slots[key.index as usize];
        slot.dense = FREE;
        slot.generation = slot.generation.wrapping_add(1);
        self.free.push(key.index);
        self.keys.swap_remove(dense);
        if let Some(moved) = self.keys.get(dense) {
            self.slots[moved.index as usize].dense = dense as u32;
        }
        self.bbox.swap_remove(dense);
        let data = self.data.swap_remove(dense);
        self.categories.adjust(&data, -1);
        if data.block_state.is_some()
            && let Some(i) = self.falling_keys.iter().position(|&k| k == key)
        {
            self.falling_keys.swap_remove(i);
        }
        self.index.remove(data.cell, key);
        self.by_id.remove(&data.id);
        if !self.blames.is_empty() {
            self.blames.remove(&key);
        }
        Some(EntityRecord {
            pos: self.pos.swap_remove(dense),
            vel: self.vel.swap_remove(dense),
            flags: self.flags.swap_remove(dense),
            data,
        })
    }

    /// Keys in dense order. Collect them before mutating the store while iterating.
    pub fn keys(&self) -> &[EntityKey] {
        &self.keys
    }

    pub fn positions(&self) -> &[Vec3] {
        &self.pos
    }

    pub fn velocities(&self) -> &[Vec3] {
        &self.vel
    }

    pub fn boxes(&self) -> &[AABB] {
        &self.bbox
    }

    pub fn all_flags(&self) -> &[Flags] {
        &self.flags
    }

    /// The data column in dense order, parallel to [`EntityStore::keys`].
    pub fn data_slice(&self) -> &[EntityData] {
        &self.data
    }

    /// Keys of entities that carry a falling block state.
    #[inline]
    pub fn falling_keys(&self) -> &[EntityKey] {
        &self.falling_keys
    }

    /// Dense slices needed by the entity tracker, allowing parallel disjoint iteration.
    pub fn tracking_slices_mut(&mut self) -> (&[Vec3], &[Vec3], &mut [Flags], &mut [EntityData]) {
        (&self.pos, &self.vel, &mut self.flags, &mut self.data)
    }

    #[inline]
    pub fn pos(&self, key: EntityKey) -> Option<Vec3> {
        self.dense(key).map(|i| self.pos[i])
    }

    #[inline]
    pub fn pos_at(&self, dense: usize) -> Vec3 {
        self.pos[dense]
    }

    #[inline]
    pub fn vel(&self, key: EntityKey) -> Option<Vec3> {
        self.dense(key).map(|i| self.vel[i])
    }

    #[inline]
    pub fn vel_at(&self, dense: usize) -> Vec3 {
        self.vel[dense]
    }

    #[inline]
    pub fn bbox(&self, key: EntityKey) -> Option<AABB> {
        self.dense(key).map(|i| self.bbox[i])
    }

    #[inline]
    pub fn bbox_at(&self, dense: usize) -> AABB {
        self.bbox[dense]
    }

    #[inline]
    pub fn flags(&self, key: EntityKey) -> Option<Flags> {
        self.dense(key).map(|i| self.flags[i])
    }

    /// `Entity.getGravity`: `default`, or nothing for an entity with `NoGravity`.
    #[inline]
    pub fn gravity(&self, key: EntityKey, default: f64) -> f64 {
        if self
            .flags(key)
            .is_some_and(|flags| flags.has(Flags::NO_GRAVITY))
        {
            0.0
        } else {
            default
        }
    }

    #[inline]
    pub fn flags_at(&self, dense: usize) -> Flags {
        self.flags[dense]
    }

    #[inline]
    pub fn flags_mut(&mut self, key: EntityKey) -> Option<&mut Flags> {
        self.dense(key).map(|i| &mut self.flags[i])
    }

    #[inline]
    pub fn data(&self, key: EntityKey) -> Option<&EntityData> {
        self.dense(key).map(|i| &self.data[i])
    }

    /// The waypoints a mob walks along; empty for anything else.
    pub fn path(&self, key: EntityKey) -> &[[i32; 3]] {
        self.data(key).map_or(&[], |data| &data.path)
    }

    #[inline]
    pub fn data_at(&self, dense: usize) -> &EntityData {
        &self.data[dense]
    }

    #[inline]
    pub fn data_mut(&mut self, key: EntityKey) -> Option<&mut EntityData> {
        self.dense(key).map(|i| &mut self.data[i])
    }

    #[inline]
    pub fn data_at_mut(&mut self, dense: usize) -> &mut EntityData {
        &mut self.data[dense]
    }

    /// [`EntityStore::set_vel`] for a dense index the caller already resolved with
    /// [`EntityStore::dense`].
    pub fn set_vel_at(&mut self, dense: usize, vel: Vec3) {
        self.vel[dense] = vel;
    }

    /// Overwrites the flags column at a dense index resolved with [`EntityStore::dense`].
    pub fn set_flags_at(&mut self, dense: usize, flags: Flags) {
        self.flags[dense] = flags;
    }

    pub fn set_vel(&mut self, key: EntityKey, vel: Vec3) {
        if let Some(i) = self.dense(key) {
            self.vel[i] = vel;
        }
    }

    /// Moves an entity, keeping its box and section listing in step.
    pub fn set_pos(&mut self, key: EntityKey, pos: Vec3) {
        let Some(i) = self.dense(key) else { return };
        self.set_pos_at(key, i, pos);
    }

    /// [`EntityStore::set_pos`] for a dense index the caller already resolved.
    pub fn set_pos_at(&mut self, key: EntityKey, i: usize, pos: Vec3) {
        self.pos[i] = pos;
        self.bbox[i] = self.data[i].bounding_box(pos);
        let cell = Cell::containing(pos);
        if cell != self.data[i].cell {
            self.index.remove(self.data[i].cell, key);
            self.index.insert(cell, key);
            self.data[i].cell = cell;
        }
    }

    /// Calls `f` for every entity whose box intersects `area`.
    pub fn query(&self, area: AABB, mut f: impl FnMut(EntityKey)) {
        self.index.for_each_near(area, |key| {
            if let Some(i) = self.dense(key)
                && self.bbox[i].intersects(area)
            {
                f(key);
            }
        });
    }

    /// Entities whose box intersects `area`.
    pub fn query_vec(&self, area: AABB) -> Vec<EntityKey> {
        let mut out = Vec::new();
        self.query(area, |key| out.push(key));
        out
    }

    /// Whether any entity whose box intersects `area` satisfies `pred`, without allocating.
    pub fn query_any(&self, area: AABB, mut pred: impl FnMut(EntityKey) -> bool) -> bool {
        let mut found = false;
        self.query(area, |key| {
            if !found && pred(key) {
                found = true;
            }
        });
        found
    }

    /// The section index, for callers that want raw section lists.
    pub fn index(&self) -> &SectionIndex {
        &self.index
    }

    /// Removes and returns every entity standing in a chunk for which `take` is true; used by
    /// `RegionData::split`.
    pub fn split(&mut self, take: impl Fn((i32, i32)) -> bool) -> Self {
        let mut out = Self::new(self.shift);
        let leaving: Vec<_> = self
            .keys
            .iter()
            .zip(&self.pos)
            .filter(|(_, pos)| take(chunk_of(**pos)))
            .map(|(key, _)| *key)
            .collect();
        for key in leaving {
            if let Some(record) = self.remove(key) {
                out.insert(record);
            }
        }
        out
    }

    /// Moves every entity of `other` into this store; used by `RegionData::merge`. The moved
    /// entities get new keys.
    pub fn merge(&mut self, mut other: Self) {
        while let Some(&key) = other.keys.last() {
            if let Some(record) = other.remove(key) {
                self.insert(record);
            }
        }
    }

    /// Removes and returns the entities that moved into a different region section since they
    /// entered this store. The new section may belong to another region, so the caller hands
    /// each record to the owner of [`EntityRecord::chunk`] (Folia: via that region's task
    /// queue); re-inserting a record that came back to this region is harmless.
    pub fn take_crossing(&mut self) -> Vec<EntityRecord> {
        let mut out = Vec::new();
        for i in (0..self.keys.len()).rev() {
            if self.region_section(self.pos[i]) != self.data[i].home {
                let key = self.keys[i];
                if let Some(record) = self.remove(key) {
                    out.push(record);
                }
            }
        }
        out
    }

    /// Like [`Self::take_crossing`], but entities whose destination chunk is still owned by this
    /// region simply update their `home` section in place instead of round-tripping through the
    /// coordinator.
    pub fn take_crossing_outside(&mut self, owned: impl Fn(i32, i32) -> bool) -> Vec<EntityRecord> {
        let mut out = Vec::new();
        for i in (0..self.keys.len()).rev() {
            let section = self.region_section(self.pos[i]);
            if section != self.data[i].home {
                let (cx, cz) = chunk_of(self.pos[i]);
                if owned(cx, cz) {
                    self.data[i].home = section;
                } else {
                    let key = self.keys[i];
                    if let Some(record) = self.remove(key) {
                        out.push(record);
                    }
                }
            }
        }
        out
    }

    /// Removes and returns entities flagged [`Flags::REMOVED`].
    pub fn sweep_removed(&mut self) -> Vec<EntityRecord> {
        let mut out = Vec::new();
        for i in (0..self.keys.len()).rev() {
            if self.flags[i].has(Flags::REMOVED) {
                let key = self.keys[i];
                if let Some(record) = self.remove(key) {
                    out.push(record);
                }
            }
        }
        out
    }

    /// Checks that slots, columns, the id map and the section index agree.
    pub fn check_invariants(&self) -> Result<(), String> {
        let n = self.keys.len();
        if [
            self.pos.len(),
            self.vel.len(),
            self.bbox.len(),
            self.flags.len(),
            self.data.len(),
        ]
        .iter()
        .any(|len| *len != n)
        {
            return Err("column lengths differ".into());
        }
        if self.by_id.len() != n {
            return Err("id map size differs from entity count".into());
        }
        if self.index.total() != n {
            return Err("section index lists stale entities".into());
        }
        for (i, key) in self.keys.iter().enumerate() {
            if self.dense(*key) != Some(i) {
                return Err(format!("slot of dense entity {i} is stale"));
            }
            let data = &self.data[i];
            if data.cell != Cell::containing(self.pos[i]) {
                return Err(format!("entity {} listed in the wrong section", data.id));
            }
            if !self.index.get(data.cell).contains(key) {
                return Err(format!("entity {} missing from its section", data.id));
            }
            if self.by_id.get(&data.id) != Some(key) {
                return Err(format!("entity {} missing from the id map", data.id));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::{allocate_id, random_uuid};

    fn record(x: f64, y: f64, z: f64) -> EntityRecord {
        EntityRecord {
            pos: Vec3::new(x, y, z),
            vel: Vec3::ZERO,
            flags: Flags::default(),
            data: EntityData::new(allocate_id(), random_uuid(), 71, 0.25, 0.25),
        }
    }

    #[test]
    fn a_snapshot_leaves_the_path_out_and_writing_it_back_keeps_the_path() {
        let waypoints = vec![[1, 64, 0], [2, 64, 0], [3, 64, 0]];
        let mut mob = crate::mob::new_mob(
            MobKind::Zombie,
            Vec3::new(0.5, 64.0, 0.5),
            &mut crate::Rng::new(1),
        );
        mob.data.path.clone_from(&waypoints);
        let state = mob.data.mob.as_mut().unwrap();
        (state.path_len, state.path_index) = (3, 1);

        let snapshot = mob.data.clone_for_snapshot();
        assert!(snapshot.path.is_empty());
        mob.data.replace_state(snapshot);
        // Without its path the mob would walk towards the world origin.
        assert_eq!(mob.data.path, waypoints);
        let state = mob.data.mob.as_ref().unwrap();
        assert_eq!((state.path_len, state.path_index), (3, 1));
    }

    #[test]
    fn removed_keys_never_resolve_again() {
        let mut store = EntityStore::default();
        let a = store.insert(record(0.5, 64.0, 0.5));
        let b = store.insert(record(1.5, 64.0, 0.5));
        let id_b = store.data(b).unwrap().id;
        assert!(store.remove(a).is_some());
        assert!(store.remove(a).is_none());
        // `b` was swapped into the hole and still resolves.
        assert_eq!(store.data(b).unwrap().id, id_b);
        let c = store.insert(record(2.5, 64.0, 0.5));
        assert_ne!(a, c);
        assert!(!store.contains(a));
        assert_eq!(store.key_of(id_b), Some(b));
        store.check_invariants().unwrap();
    }

    #[test]
    fn moving_entities_updates_sections_and_queries() {
        let mut store = EntityStore::default();
        let a = store.insert(record(0.5, 64.0, 0.5));
        let far = store.insert(record(100.5, 64.0, 100.5));
        let near = AABB::new(0.0, 63.0, 0.0, 1.0, 65.0, 1.0);
        assert_eq!(store.query_vec(near), vec![a]);
        store.set_pos(a, Vec3::new(-20.5, 10.0, 40.0));
        assert!(store.query_vec(near).is_empty());
        let moved = AABB::new(-21.0, 9.0, 39.5, -20.0, 11.0, 40.5);
        assert_eq!(store.query_vec(moved), vec![a]);
        // An entity listed in the neighbouring section is still found through the margin.
        store.set_pos(far, Vec3::new(16.05, 64.0, 0.5));
        let edge = AABB::new(15.8, 64.0, 0.0, 15.95, 64.2, 1.0);
        assert_eq!(store.query_vec(edge), vec![far]);
        store.check_invariants().unwrap();
    }

    #[test]
    fn split_and_merge_follow_chunks() {
        let mut store = EntityStore::default();
        for x in 0..20 {
            store.insert(record(f64::from(x) * 40.0, 64.0, 0.0));
        }
        let east = store.split(|(cx, _)| (cx >> 4) >= 2);
        assert!(east.positions().iter().all(|p| p.x >= 512.0));
        assert!(store.positions().iter().all(|p| p.x < 512.0));
        assert_eq!(store.len() + east.len(), 20);
        store.check_invariants().unwrap();
        east.check_invariants().unwrap();
        store.merge(east);
        assert_eq!(store.len(), 20);
        store.check_invariants().unwrap();
    }

    #[test]
    fn crossing_a_region_section_hands_the_entity_out() {
        let mut store = EntityStore::default();
        let key = store.insert(record(250.0, 64.0, 0.0));
        let stay = store.insert(record(10.0, 64.0, 0.0));
        store.set_pos(key, Vec3::new(255.9, 64.0, 0.0));
        assert!(store.take_crossing().is_empty());
        store.set_pos(key, Vec3::new(256.1, 64.0, 0.0));
        let out = store.take_crossing();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].chunk(), (16, 0));
        assert!(store.contains(stay));
        assert!(!store.contains(key));
        // The receiving store records the new section as home.
        let mut other = EntityStore::default();
        other.insert(out.into_iter().next().unwrap());
        assert!(other.take_crossing().is_empty());
        store.check_invariants().unwrap();
    }

    #[test]
    fn removed_flag_is_swept() {
        let mut store = EntityStore::default();
        let a = store.insert(record(0.0, 64.0, 0.0));
        store.insert(record(1.0, 64.0, 0.0));
        store.flags_mut(a).unwrap().set(Flags::REMOVED, true);
        assert_eq!(store.sweep_removed().len(), 1);
        assert_eq!(store.len(), 1);
        store.check_invariants().unwrap();
    }

    #[test]
    fn metadata_and_equipment_survive_region_split_and_merge() {
        use crate::equipment::{Equipment, EquipmentSlot};
        use crate::metadata::base;
        use ferrite_item::ItemStack;
        use ferrite_protocol::packets::play::MetaValue;

        let mut store = EntityStore::default();
        let mut rec = record(32.0, 64.0, 0.0);
        rec.data.custom_name = Some("Guard".into());
        rec.data.metadata.set_custom_name_visible(true);
        rec.data.metadata.set_pose(5);
        let mut eq = Equipment::new();
        eq.set(
            EquipmentSlot::MainHand,
            Some(ItemStack::from_name("minecraft:iron_sword").unwrap()),
        );
        eq.set(
            EquipmentSlot::Head,
            Some(ItemStack::from_name("minecraft:iron_helmet").unwrap()),
        );
        rec.data.equipment = eq.clone();

        let key = store.insert(rec);
        let entity_id = store.data(key).unwrap().id;

        let split_out = store.split(|(cx, _)| cx >= 2);
        assert_eq!(store.len(), 0);
        assert_eq!(split_out.len(), 1);
        let split_key = split_out.key_of(entity_id).unwrap();
        let split_data = split_out.data(split_key).unwrap();
        assert_eq!(split_data.custom_name.as_deref(), Some("Guard"));
        assert_eq!(
            split_data.metadata.get(base::CUSTOM_NAME_VISIBLE),
            Some(&MetaValue::Boolean(true))
        );
        assert_eq!(split_data.metadata.pose(), 5);
        assert_eq!(split_data.equipment, eq);

        store.merge(split_out);
        assert_eq!(store.len(), 1);
        let merged_key = store.key_of(entity_id).unwrap();
        let merged_data = store.data(merged_key).unwrap();
        assert_eq!(merged_data.custom_name.as_deref(), Some("Guard"));
        assert_eq!(merged_data.equipment, eq);
        store.check_invariants().unwrap();
    }
}
