//! What a client is told about a player: synched entity data, attributes and equipment.
//!
//! Vanilla sends every change to the player and to everyone tracking them, and the whole state
//! again to a player who comes into view (`ServerEntity.sendPairingData`). [`Player::sync_look`]
//! does the first part each tick and leaves the packets of the second in [`SharedLook`], which
//! the entity tracker sends right after it adds the player.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use ferrite_entity::{effect::Effect, game_event::Event};
use ferrite_protocol::VarInt;
use ferrite_protocol::packets::play::{
    AttributeModifier, AttributeSnapshot, DamageEvent, HurtAnimation, MetaEntry, MetaValue,
    SetEntityData, SetEntityMotion, SetEquipment, SoundEffect, UpdateAttributes,
};
use ferrite_protocol::types::ParticleOptions;

use super::super::attributes::{self, Operation, Stored};
use super::{Outbound, Player, packet, send, swing_packet};

/// The packets that show a player to someone who has just started to see them.
pub type SharedLook = Arc<Mutex<Vec<Outbound>>>;

/// Poses (`Pose` ordinals).
const STANDING: i32 = 0;
const FALL_FLYING: i32 = 1;
const SLEEPING: i32 = 2;
const SWIMMING: i32 = 3;
const SPIN_ATTACK: i32 = 4;
const CROUCHING: i32 = 5;
const DYING: i32 = 7;

/// Height of a player's eyes in a pose (`Avatar.POSES`).
pub fn eye_height(pose: i32) -> f64 {
    match pose {
        FALL_FLYING | SWIMMING | SPIN_ATTACK => 0.4,
        SLEEPING | DYING => 0.2,
        CROUCHING => 1.27,
        _ => 1.62,
    }
}

/// Synched entity data of a player, starting from what a new client entity holds.
#[derive(Clone, Debug, PartialEq)]
struct Meta {
    flags: u8,
    air: i32,
    pose: i32,
    frozen: i32,
    living: i8,
    health: f32,
    particles: Vec<ParticleOptions>,
    ambient: bool,
    bed: Option<i64>,
    main_hand: i32,
    skin_parts: u8,
    absorption: f32,
    /// Arrows sticking in the body.
    arrows: i32,
}

impl Default for Meta {
    fn default() -> Self {
        Self {
            flags: 0,
            air: 300,
            pose: STANDING,
            frozen: 0,
            living: 0,
            health: 1.0,
            particles: Vec::new(),
            ambient: false,
            bed: None,
            main_hand: 1,
            skin_parts: 0,
            absorption: 0.0,
            arrows: 0,
        }
    }
}

impl Meta {
    /// The entries in which `self` differs from `old`.
    fn since(&self, old: &Self) -> Vec<MetaEntry> {
        let mut out = Vec::new();
        let mut put = |changed: bool, index: u8, value: MetaValue| {
            if changed {
                out.push(MetaEntry { index, value });
            }
        };
        put(
            self.flags != old.flags,
            0,
            MetaValue::Byte(self.flags as i8),
        );
        put(self.air != old.air, 1, MetaValue::Int(self.air));
        put(self.pose != old.pose, 6, MetaValue::Pose(self.pose));
        put(self.frozen != old.frozen, 7, MetaValue::Int(self.frozen));
        put(self.living != old.living, 8, MetaValue::Byte(self.living));
        put(self.health != old.health, 9, MetaValue::Float(self.health));
        if self.particles != old.particles {
            put(true, 10, MetaValue::Particles(self.particles.clone()));
        }
        put(
            self.ambient != old.ambient,
            11,
            MetaValue::Boolean(self.ambient),
        );
        put(self.arrows != old.arrows, 12, MetaValue::Int(self.arrows));
        put(
            self.bed != old.bed,
            14,
            MetaValue::OptionalBlockPos(self.bed),
        );
        put(
            self.main_hand != old.main_hand,
            15,
            MetaValue::HumanoidArm(self.main_hand),
        );
        put(
            self.skin_parts != old.skin_parts,
            16,
            MetaValue::Byte(self.skin_parts as i8),
        );
        put(
            self.absorption != old.absorption,
            17,
            MetaValue::Float(self.absorption),
        );
        out
    }
}

/// Equipment in packet order: main hand, off hand, feet, legs, chest, head.
type Gear = [ferrite_item::ItemStack; 6];

/// What decides the attributes; they are worked out again only when it changes.
#[derive(Clone, Debug, Default, PartialEq)]
struct AttributeKey {
    inventory: u64,
    selected: usize,
    effects: u64,
    commands: u64,
    max_health: u32,
    creative: bool,
    sprinting: bool,
    frozen: i32,
    soul_speed: i32,
}

/// The state of [`Player::sync_look`].
#[derive(Default)]
pub struct Look {
    pub shared: SharedLook,
    meta: Meta,
    pub(super) attributes: BTreeMap<String, Stored>,
    attribute_key: Option<AttributeKey>,
    /// How often the attributes were worked out anew.
    pub(in super::super) attribute_changes: u64,
    /// What `/data` was last told of the parts that seldom change.
    pub(in super::super) kept: super::super::player_nbt::Kept,
    /// Ticks for which nothing hurts the player, because the client has not said yet that it
    /// shows the world (`ServerGamePacketListenerImpl.clientLoadedTimeoutTimer`).
    pub(in super::super) loading: u8,
    /// Ticks for which the shield has been up.
    pub(in super::super) raised: u8,
    /// The world's difficulty, once a region has ticked the player.
    pub(in super::super) difficulty: Option<i32>,
    /// `/attribute` values of this player, as of the revision in the attribute key.
    commanded: BTreeMap<String, Stored>,
    commanded_rev: Option<u64>,
    gear: Gear,
    gear_key: Option<(u64, usize)>,
    changed: bool,
    /// Ticks since the arm last started to swing.
    swing_age: u32,
    /// The arm swung without an attack this tick, which empties the attack strength.
    swung: bool,
    main_hand_item: Option<u16>,
    /// The face the player mines the block at (`ServerPlayerGameMode.destroyDirection`).
    pub(super) breaking_face: i32,
    /// A block the client reported as mined before the server's count got there, with the ticks
    /// since it was started (`ServerPlayerGameMode.delayedDestroyPos`).
    pub(super) delayed_break: Option<(i64, u32)>,
    /// The block click being handled.
    pub(in super::super) clicked: Option<super::super::block_use::Click>,
    /// The dragon's breath is within reach of a bottle.
    pub(in super::super) breath_near: bool,
    /// The world and game time of the last report that the player is awake, and whether it was
    /// a spectator then.
    pub(super) awake_told: Option<(super::super::WorldId, bool, i64)>,
    /// The inventory revision and slot that `main_hand_item` was read from.
    main_hand_seen: Option<(u64, usize)>,
    /// The Frost Walker level of the boots, and the inventory revision it was read from.
    pub(in super::super) frost_walker: Option<(u64, i32)>,
    /// The revision of the inventory in which no map was found.
    pub(in super::super) no_maps_in: Option<u64>,
    /// `ferrite_net::settings::revision` when the next two were read.
    settings_seen: Option<u64>,
    left_handed: bool,
    skin_parts: u8,
    /// What keeps blocks out around a player who is about to place one.
    pub(super) obstacles: Vec<ferrite_math::AABB>,
    /// Arrows sticking in the body, and the ticks until one falls out.
    pub(super) arrows: i32,
    pub(super) arrow_ticks: i32,
    pub(super) pace: super::events::Pace,
    /// Where the damage dealt next comes from; [`Player::hurt`] takes it.
    pub(super) hit: Option<Hit>,
    /// What hurt the player last, while there are plugins.
    pub(in super::super) blame: ferrite_entity::guard::Blame,
    /// `LivingEntity.deathTime`.
    pub(in super::super) death_ticks: u32,
    /// What plugins read of the player.
    pub(in super::super) shown: super::super::player_view::Shown,
    /// The hand of the last click on a block, and whether plugins let its item be used.
    pub(super) used_on: Option<(i32, bool)>,
    /// What plugins made of the blocks the player broke in this tick.
    pub(in super::super) broken:
        std::collections::HashMap<[i32; 3], super::super::plugin_events::Broken>,
    /// The abilities a plugin gave the player on top of those of the game mode.
    pub(in super::super) granted: Option<ferrite_protocol::packets::play::PlayerAbilities>,
}

impl Look {
    /// `BellBlock.isProperHit`: a bell only rings when it is hit below its top on a side it can
    /// swing from. Returns the side as the block event wants it.
    pub(in super::super) fn bell_hit(&self, state: u16) -> Option<u8> {
        let (face, height) = self.clicked.map(|click| (click.face, click.cursor[1]))?;
        let (_, properties) = ferrite_data::blocks::state(state)?;
        let property = |name: &str| {
            properties
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| *value)
        };
        if !(2..=5).contains(&face) || height > 0.8124 {
            return None;
        }
        let along_z = matches!(property("facing"), Some("north" | "south"));
        let same_axis = (face < 4) == along_z;
        let rings = match property("attachment") {
            Some("floor") => same_axis,
            Some("single_wall" | "double_wall") => !same_axis,
            _ => true,
        };
        rings.then_some(face as u8)
    }
}

/// The `DamageSource` of a hit, as far as clients and the knockback care.
#[derive(Clone, Copy, Default)]
pub struct Hit {
    /// The damage type, when it is not the one of the damage kind.
    pub kind: Option<&'static str>,
    /// Entity ids of the attacker and of what touched the victim.
    pub causing: Option<i32>,
    pub direct: Option<i32>,
    /// The attacker and what touched the victim, for plugins.
    pub by: Option<uuid::Uuid>,
    pub touched: Option<uuid::Uuid>,
    /// From the victim towards the attacker; zero pushes in a random direction.
    pub towards: [f64; 2],
    /// Knockback on top of the 0.4 every hit has: its strength, and the upward launch.
    pub extra: f64,
    pub launch: f64,
    /// The caller moves the victim itself.
    pub moved: bool,
}

/// `LivingEntity.knockback` of a player hit on foot: the velocity it gets. A second push (a
/// sprint attack, the knockback enchantment, a punch bow) halves what the first one gave.
fn hit_velocity(hit: &Hit, ground: bool, resistance: f64) -> [f64; 3] {
    // `Entity.getDeltaMovement` of a standing player: one tick of gravity.
    const FALLING: f64 = -0.078_4;
    let length = hit.towards[0].hypot(hit.towards[1]).max(1.0e-9);
    let away = [-hit.towards[0] / length, -hit.towards[1] / length];
    let mut velocity = [0.0, FALLING, 0.0];
    for strength in [0.4, hit.extra] {
        let strength = strength * (1.0 - resistance);
        if strength <= 0.0 {
            continue;
        }
        velocity = [
            velocity[0] / 2.0 + away[0] * strength,
            if ground {
                (velocity[1] / 2.0 + strength).min(0.4)
            } else {
                velocity[1]
            },
            velocity[2] / 2.0 + away[1] * strength,
        ];
    }
    velocity[1] += hit.launch * (1.0 - resistance);
    velocity
}

fn add(
    map: &mut BTreeMap<String, Stored>,
    attribute: &str,
    id: String,
    amount: f64,
    operation: Operation,
) {
    let path = attribute.strip_prefix("minecraft:").unwrap_or(attribute);
    map.entry(path.to_owned())
        .or_default()
        .modifiers
        .insert(id, (amount, operation));
}

/// How long the server waits for a client to say that it shows the world.
pub(in super::super) const LOADING_TICKS: u8 = 60;

/// The base value a client starts a player's attribute with.
pub(in super::super) fn default_base(path: &str) -> Option<f64> {
    if path == "movement_speed" {
        return Some(f64::from(0.1f32));
    }
    attributes::default_for(path, true).map(|range| range.default)
}

/// Attributes the client is not told about (`Attribute.isClientSyncable`).
fn server_only(path: &str) -> bool {
    matches!(
        path,
        "attack_damage"
            | "attack_knockback"
            | "follow_range"
            | "knockback_resistance"
            | "spawn_reinforcements"
            | "tempt_range"
            | "waypoint_transmit_range"
            | "waypoint_receive_range"
    )
}

fn snapshot(path: &str, stored: &Stored) -> Option<AttributeSnapshot> {
    if server_only(path) {
        return None;
    }
    let id = ferrite_data::registries::id("minecraft:attribute", &format!("minecraft:{path}"))?;
    Some(AttributeSnapshot {
        attribute: VarInt(id),
        base: stored.base.or_else(|| default_base(path))?,
        modifiers: stored
            .modifiers
            .iter()
            .map(|(id, (amount, operation))| AttributeModifier {
                id: id.clone(),
                amount: *amount,
                operation: VarInt(match operation {
                    Operation::AddValue => 0,
                    Operation::AddMultipliedBase => 1,
                    Operation::AddMultipliedTotal => 2,
                }),
            })
            .collect(),
    })
}

/// `MobEffects`: the attribute an effect changes, and by how much per level.
fn effect_attribute(effect: Effect) -> Option<(&'static str, f64, Operation)> {
    use Operation::{AddMultipliedTotal as Total, AddValue as Value};
    Some(match effect {
        Effect::Speed => ("movement_speed", f64::from(0.2f32), Total),
        Effect::Slowness => ("movement_speed", f64::from(-0.15f32), Total),
        Effect::Haste => ("attack_speed", f64::from(0.1f32), Total),
        Effect::MiningFatigue => ("attack_speed", f64::from(-0.1f32), Total),
        Effect::Strength => ("attack_damage", 3.0, Value),
        Effect::Weakness => ("attack_damage", -4.0, Value),
        Effect::JumpBoost => ("safe_fall_distance", 1.0, Value),
        Effect::HealthBoost => ("max_health", 4.0, Value),
        Effect::Absorption => ("max_absorption", 4.0, Value),
        Effect::Luck => ("luck", 1.0, Value),
        Effect::Unluck => ("luck", -1.0, Value),
        _ => return None,
    })
}

/// Enchantments with an `attributes` effect: name, whether any armour slot counts, the one slot
/// otherwise, and the change at a level.
fn enchantment_attribute(
    name: &str,
    slot: &str,
    level: i32,
) -> Option<(&'static str, f64, Operation)> {
    let level = f64::from(level);
    let armor = matches!(slot, "head" | "chest" | "legs" | "feet");
    Some(match name {
        "aqua_affinity" if slot == "head" => (
            "submerged_mining_speed",
            4.0 * level,
            Operation::AddMultipliedTotal,
        ),
        "respiration" if slot == "head" => ("oxygen_bonus", level, Operation::AddValue),
        "blast_protection" if armor => (
            "explosion_knockback_resistance",
            f64::from(0.15f32 * level as f32),
            Operation::AddValue,
        ),
        "fire_protection" if armor => (
            "burning_time",
            f64::from(-0.15f32 * level as f32),
            Operation::AddMultipliedBase,
        ),
        "depth_strider" if slot == "feet" => (
            "water_movement_efficiency",
            f64::from(0.333_333_34f32 * level as f32),
            Operation::AddValue,
        ),
        "swift_sneak" if slot == "legs" => (
            "sneaking_speed",
            f64::from(0.15f32 * level as f32),
            Operation::AddValue,
        ),
        "efficiency" if slot == "mainhand" => (
            "mining_efficiency",
            level * level + 1.0,
            Operation::AddValue,
        ),
        "sweeping_edge" if slot == "mainhand" => (
            "sweeping_damage_ratio",
            f64::from((level / (level + 1.0)) as f32),
            Operation::AddValue,
        ),
        _ => return None,
    })
}

/// Whether an item attribute modifier for `group` applies in `slot`.
fn slot_applies(group: &str, slot: &str) -> bool {
    match group {
        "any" => true,
        "hand" => matches!(slot, "mainhand" | "offhand"),
        "armor" => matches!(slot, "head" | "chest" | "legs" | "feet"),
        _ => group == slot,
    }
}

impl Player {
    /// Tells the player's client and everyone who sees the player what changed about them.
    pub(super) fn sync_look(&mut self) {
        self.sync_gear();
        self.sync_attributes();
        self.sync_meta();
        if std::mem::take(&mut self.look.changed) {
            self.rebuild_look();
        }
        self.look.swing_age = self.look.swing_age.saturating_add(1);
    }

    /// The client has thrown its player entity away and starts from the defaults again.
    pub(super) fn forget_look(&mut self) {
        self.look.meta = Meta::default();
        self.look.attributes.clear();
        self.look.attribute_key = None;
    }

    /// `ServerLevel.broadcastDamageEvent`, `Entity.markHurt` and
    /// `LivingEntity.dealDefaultKnockback` for damage that went through.
    pub(super) fn show_hit(&mut self, kind: super::DamageKind, hit: Hit) {
        let id = VarInt(self.entity);
        let entity = |id: Option<i32>| VarInt(id.map_or(0, |id| id + 1));
        let damage = packet(&DamageEvent {
            entity_id: id,
            source_type: VarInt(super::damage_type_id(
                hit.kind
                    .unwrap_or_else(|| super::damage_kind_registry_key(kind)),
            )),
            source_cause_id: entity(hit.causing),
            source_direct_id: entity(hit.direct),
            source_position: None,
        });
        let _ = self.outbound.send(damage.clone());
        self.broadcast_chunk_others(damage);
        let velocity = if kind.no_knockback() {
            // The hit still stops the player where it stands (`Entity.hurtMarked`), except for
            // drowning; an explosion pushes with its own packet.
            let still = matches!(
                kind,
                super::DamageKind::Drown | super::DamageKind::Explosion
            ) || self.gliding
                || self.flying
                || super::super::ride::vehicle_of(self.uuid).is_some();
            (!still).then_some([0.0, -0.078_4, 0.0])
        } else {
            // `ServerPlayer.indicateDamage`: only the player's own view tilts, away from the hit.
            let tilt = hit.towards[1].atan2(hit.towards[0]).to_degrees() as f32 - self.yaw;
            let _ = self.outbound.send(packet(&HurtAnimation { id, yaw: tilt }));
            let mut hit = hit;
            if hit.towards[0].hypot(hit.towards[1]) < 1.0e-5 {
                hit.towards = std::array::from_fn(|_| self.rng.next_f64() - self.rng.next_f64());
            }
            let resistance = self.attribute("knockback_resistance");
            Some(hit_velocity(&hit, self.ground, resistance))
        };
        if let Some(velocity) = velocity.filter(|_| !hit.moved && !self.survival.dead) {
            let motion = packet(&SetEntityMotion {
                id,
                velocity: ferrite_protocol::types::LpVec3(velocity),
            });
            let _ = self.outbound.send(motion.clone());
            self.broadcast_chunk_others(motion);
        }
    }

    /// The value of an attribute with everything that changes it.
    pub(in super::super) fn attribute(&self, path: &str) -> f64 {
        let Some(mut limits) = attributes::default_for(path, true) else {
            return 0.0;
        };
        limits.default = default_base(path).unwrap_or(limits.default);
        self.look
            .attributes
            .get(path)
            .map_or(limits.default, |stored| {
                stored.value(limits, limits.default)
            })
    }

    /// Empties the attack strength if the arm swung or the held item changed, before the tick
    /// adds to it.
    pub(super) fn settle_attack_strength(&mut self) {
        let seen = Some((self.inventory.revision(), self.inventory.selected_slot()));
        let changed = self.look.main_hand_seen != seen && {
            self.look.main_hand_seen = seen;
            let held = self.inventory.selected_item();
            let item = (!held.is_empty()).then_some(held.item);
            std::mem::replace(&mut self.look.main_hand_item, item) != item
        };
        if std::mem::take(&mut self.look.swung) || changed {
            self.attack_ticks = 0;
        }
    }

    /// `ServerPlayer.swingAndResetAttackStrength`: everyone who sees the player gets the swing,
    /// and with `to_self` the player too, when their client did not predict it.
    pub(in super::super) fn swing_arm(
        &mut self,
        off_hand: bool,
        stack: Option<&ferrite_item::ItemStack>,
        to_self: bool,
    ) {
        self.look.swung = true;
        // `LivingEntity.swing`: a swing in its first half goes on.
        if self.look.swing_age < 3 {
            return;
        }
        self.look.swing_age = 0;
        let swing = swing_packet(self.entity, off_hand, stack);
        if to_self {
            let _ = self.outbound.send(swing.clone());
        }
        self.broadcast_chunk_others(swing);
    }

    fn gear(&self) -> Gear {
        [
            self.inventory.selected_item().clone(),
            self.inventory.get(ferrite_inventory::OFFHAND).clone(),
            self.inventory.get(ferrite_inventory::FEET).clone(),
            self.inventory.get(ferrite_inventory::LEGS).clone(),
            self.inventory.get(ferrite_inventory::CHEST).clone(),
            self.inventory.get(ferrite_inventory::HEAD).clone(),
        ]
    }

    /// `LivingEntity.detectEquipmentUpdates`: shows changed equipment to the others and plays
    /// the equip sound of a piece that was put on.
    pub(super) fn sync_gear(&mut self) {
        let key = (self.inventory.revision(), self.inventory.selected);
        if self.look.gear_key == Some(key) {
            return;
        }
        let first = self.look.gear_key.is_none();
        self.look.gear_key = Some(key);
        let gear = self.gear();
        let mut slots = Vec::new();
        for (index, (new, old)) in gear.iter().zip(&self.look.gear).enumerate() {
            if new == old {
                continue;
            }
            slots.push((index as u8, new.clone()));
            let same_item = new.item == old.item && new.components == old.components;
            if !first && !same_item && index >= 2 {
                let worn = Equippable::of(new).is_some();
                self.post(if worn { Event::Equip } else { Event::Unequip });
            }
            if first || self.gamemode == 3 || new.is_empty() || same_item {
                continue;
            }
            if let Some(equippable) = Equippable::of(new)
                && equippable.slot
                    == ["mainhand", "offhand", "feet", "legs", "chest", "head"][index]
            {
                self.play_own_sound(&equippable.sound, 1.0, 1.0);
            }
        }
        if slots.is_empty() {
            return;
        }
        self.look.gear = gear;
        self.look.changed = true;
        self.broadcast_chunk_others(packet(&SetEquipment {
            entity_id: VarInt(self.entity),
            slots,
        }));
    }

    /// A sound at the player that everyone near hears, the player included.
    pub(super) fn play_own_sound(&self, name: &str, volume: f32, pitch: f32) {
        if let Some(sound) = self.own_sound(name, volume, pitch) {
            let _ = self.outbound.send(sound.clone());
            self.broadcast_chunk_others(sound);
        }
    }

    /// `Player.playSound` of something the player's own client plays by itself.
    pub(super) fn sound_to_others(&self, name: &str, volume: f32, pitch: f32) {
        if let Some(sound) = self.own_sound(name, volume, pitch) {
            self.broadcast_chunk_others(sound);
        }
    }

    fn own_sound(
        &self,
        name: &str,
        volume: f32,
        pitch: f32,
    ) -> Option<ferrite_net::game::Outbound> {
        let sound = ferrite_data::registries::id("minecraft:sound_event", name)?;
        Some(packet(&SoundEffect {
            sound: super::super::commands_extras::sound_holder(sound),
            source: VarInt(7),
            x: (self.pos[0] * 8.0) as i32,
            y: (self.pos[1] * 8.0) as i32,
            z: (self.pos[2] * 8.0) as i32,
            volume,
            pitch,
            seed: super::super::commands_extras::sound_seed(),
        }))
    }

    /// `/attribute` changes of this player.
    fn read_commanded_attributes(&mut self, rev: u64) {
        if self.look.commanded_rev == Some(rev) {
            return;
        }
        self.look.commanded_rev = Some(rev);
        let state = self.recipe_state.lock().unwrap_or_else(|e| e.into_inner());
        self.look.commanded = state
            .more
            .attributes
            .range((self.uuid, String::new())..)
            .take_while(|((uuid, _), _)| *uuid == self.uuid)
            .map(|((_, path), stored)| (path.clone(), stored.clone()))
            .collect();
    }

    /// The level of soul speed that acts right now.
    fn soul_speed_level(&self) -> i32 {
        let boots = self.inventory.get(ferrite_inventory::FEET);
        if boots.is_empty() || self.flying {
            return 0;
        }
        let level = super::combat::enchantment_level(boots, "minecraft:soul_speed");
        if level <= 0 || super::super::ride::vehicle_of(self.uuid).is_some() {
            return 0;
        }
        if !self.ground {
            // In the air the boost stays as it was on the ground.
            return self
                .look
                .attribute_key
                .as_ref()
                .map_or(0, |key| key.soul_speed);
        }
        let below = self.source.as_ref().and_then(|source| {
            source.block(
                self.pos[0].floor() as i32,
                (self.pos[1] - 0.500_001).floor() as i32,
                self.pos[2].floor() as i32,
            )
        });
        let on_soul = below
            .and_then(|state| u16::try_from(state).ok())
            .and_then(ferrite_data::blocks::state)
            .is_some_and(|(name, _)| {
                ferrite_data::tags::contains("block", "soul_speed_blocks", name)
            });
        if on_soul { level } else { 0 }
    }

    /// The attributes a save holds: those of equipment and movement come back by themselves.
    pub(in super::super) fn saved_attributes(&self) -> BTreeMap<String, Stored> {
        let mut map = self.look.commanded.clone();
        for path in self.look.attributes.keys() {
            map.entry(path.clone()).or_default();
        }
        self.add_effect_attributes(&mut map);
        map
    }

    fn add_effect_attributes(&self, map: &mut BTreeMap<String, Stored>) {
        for effect in self.effects.iter() {
            let kind = effect.kind();
            if let Some((attribute, amount, operation)) = effect_attribute(kind) {
                add(
                    map,
                    attribute,
                    format!("minecraft:effect.{}", kind.name()),
                    amount * f64::from(effect.amplifier + 1),
                    operation,
                );
            }
        }
    }

    fn work_out_attributes(&self, key: &AttributeKey) -> BTreeMap<String, Stored> {
        let mut map = self.look.commanded.clone();
        // The health bar follows the survival state, which also takes plugin changes.
        map.remove("max_health");
        if self.survival.base_max_health != super::super::survival::MAX_HEALTH {
            map.entry("max_health".into()).or_default().base =
                Some(f64::from(self.survival.base_max_health));
        }
        let worn = [
            ("mainhand", self.inventory.selected_item()),
            ("offhand", self.inventory.get(ferrite_inventory::OFFHAND)),
            ("feet", self.inventory.get(ferrite_inventory::FEET)),
            ("legs", self.inventory.get(ferrite_inventory::LEGS)),
            ("chest", self.inventory.get(ferrite_inventory::CHEST)),
            ("head", self.inventory.get(ferrite_inventory::HEAD)),
        ];
        for (slot, stack) in worn {
            if stack.is_empty() {
                continue;
            }
            if let Some(ferrite_item::Component::AttributeModifiers(modifiers)) =
                stack.effective_component(ferrite_item::component_ids::ATTRIBUTE_MODIFIERS)
            {
                for modifier in modifiers {
                    if slot_applies(modifier.slot.name(), slot) {
                        let operation = match modifier.operation.name() {
                            "add_value" => Operation::AddValue,
                            "add_multiplied_base" => Operation::AddMultipliedBase,
                            _ => Operation::AddMultipliedTotal,
                        };
                        add(
                            &mut map,
                            &modifier.attribute,
                            modifier.id.clone(),
                            modifier.amount,
                            operation,
                        );
                    }
                }
            }
            if let Some(ferrite_item::Component::Enchantments(enchantments)) = stack
                .components
                .get(ferrite_item::component_ids::ENCHANTMENTS)
            {
                for (name, level) in &enchantments.levels {
                    let name = name.strip_prefix("minecraft:").unwrap_or(name);
                    if let Some((attribute, amount, operation)) =
                        enchantment_attribute(name, slot, *level)
                    {
                        let id = format!("minecraft:enchantment.{name}/{slot}");
                        add(&mut map, attribute, id, amount, operation);
                    }
                }
            }
        }
        self.add_effect_attributes(&mut map);
        if key.sprinting {
            add(
                &mut map,
                "movement_speed",
                "minecraft:sprinting".into(),
                f64::from(0.3f32),
                Operation::AddMultipliedTotal,
            );
        }
        if key.frozen > 0 {
            // `LivingEntity.tryAddFrost`.
            let part = key.frozen.min(140) as f32 / 140.0;
            add(
                &mut map,
                "movement_speed",
                "minecraft:powder_snow".into(),
                f64::from(-0.05f32 * part),
                Operation::AddValue,
            );
        }
        if key.soul_speed > 0 {
            let id = "minecraft:enchantment.soul_speed/feet";
            let amount = 0.0405f32 + 0.0105f32 * (key.soul_speed - 1) as f32;
            add(
                &mut map,
                "movement_speed",
                id.into(),
                f64::from(amount),
                Operation::AddValue,
            );
            add(
                &mut map,
                "movement_efficiency",
                id.into(),
                1.0,
                Operation::AddValue,
            );
        }
        if key.creative {
            add(
                &mut map,
                "block_interaction_range",
                "minecraft:creative_mode_block_range".into(),
                0.5,
                Operation::AddValue,
            );
            add(
                &mut map,
                "entity_interaction_range",
                "minecraft:creative_mode_entity_range".into(),
                2.0,
                Operation::AddValue,
            );
        }
        map
    }

    /// Works the attributes out and sends the changed ones: walking speed, armour points, the
    /// speed of attacking and mining all come from the server's values.
    pub(super) fn sync_attributes(&mut self) {
        let rev = attributes::REVISION.load(std::sync::atomic::Ordering::Acquire);
        self.read_commanded_attributes(rev);
        let key = AttributeKey {
            inventory: self.inventory.revision(),
            selected: self.inventory.selected,
            effects: self.effects.revision(),
            commands: rev,
            max_health: self.survival.base_max_health.to_bits(),
            creative: self.gamemode == 1,
            sprinting: self.survival.sprinting,
            frozen: self.survival.freeze_ticks,
            soul_speed: self.soul_speed_level(),
        };
        if self.look.attribute_key.as_ref() == Some(&key) {
            return;
        }
        let now = self.work_out_attributes(&key);
        self.look.attribute_key = Some(key);
        self.look.attribute_changes += 1;
        let unset = Stored::default();
        let old = std::mem::take(&mut self.look.attributes);
        let mut paths: Vec<&String> = old.keys().chain(now.keys()).collect();
        paths.sort_unstable();
        paths.dedup();
        let changed: Vec<AttributeSnapshot> = paths
            .into_iter()
            .filter_map(|path| {
                let new = now.get(path).unwrap_or(&unset);
                (new != old.get(path).unwrap_or(&unset))
                    .then(|| snapshot(path, new))
                    .flatten()
            })
            .collect();
        self.look.attributes = now;
        if changed.is_empty() {
            return;
        }
        self.look.changed = true;
        let update = packet(&UpdateAttributes {
            entity_id: VarInt(self.entity),
            attributes: changed,
        });
        let _ = self.outbound.send(update.clone());
        self.broadcast_chunk_others(update);
    }

    /// Whether a player `height` tall fits here (`canPlayerFitWithinBlocksAndEntitiesWhen`).
    fn fits(&self, height: f64) -> bool {
        let Some(source) = &self.source else {
            return true;
        };
        const EDGE: f64 = 1.0e-7;
        let [x, y, z] = self.pos;
        let low = [x - 0.3 + EDGE, y + EDGE, z - 0.3 + EDGE];
        let high = [x + 0.3 - EDGE, y + height - EDGE, z + 0.3 - EDGE];
        let cell = |v: f64| v.floor() as i32;
        for by in cell(low[1])..=cell(high[1]) {
            for bz in cell(low[2])..=cell(high[2]) {
                for bx in cell(low[0])..=cell(high[0]) {
                    let Some(state) = source
                        .block(bx, by, bz)
                        .and_then(|state| u16::try_from(state).ok())
                        .filter(|state| *state != 0)
                    else {
                        continue;
                    };
                    let at = [f64::from(bx), f64::from(by), f64::from(bz)];
                    if ferrite_data::block_props::collision_shape(state)
                        .iter()
                        .any(|b| {
                            (0..3).all(|i| at[i] + b[i] < high[i] && at[i] + b[i + 3] > low[i])
                        })
                    {
                        return false;
                    }
                }
            }
        }
        true
    }

    /// `Entity.updateSwimming`.
    fn update_swimming(&mut self) {
        let sprinting = self.survival.sprinting && !self.flying;
        if !sprinting && !self.swimming {
            return;
        }
        let wet = |y: f64| {
            let state = self.source.as_ref().and_then(|source| {
                source.block(
                    self.pos[0].floor() as i32,
                    y.floor() as i32,
                    self.pos[2].floor() as i32,
                )
            });
            state.is_some_and(|state| {
                ferrite_fluid::fluid_state(state).kind == ferrite_fluid::FluidKind::Water
            })
        };
        let riding = super::super::ride::vehicle_of(self.uuid).is_some();
        let feet = self.pos[1];
        self.swimming = sprinting
            && !riding
            && wet(feet)
            && (self.swimming || wet(feet + eye_height(self.survival.sent_pose)));
    }

    /// `Player.updatePlayerPose`.
    fn pose(&self) -> i32 {
        if self.survival.dead {
            // `ServerPlayer.die` keeps the pose; the client lays the body down by itself.
            return self.survival.sent_pose;
        }
        let desired = if self.sleeping.is_some() {
            SLEEPING
        } else if self.swimming {
            SWIMMING
        } else if self.gliding {
            FALL_FLYING
        } else if self.spin_ticks > 0 {
            SPIN_ATTACK
        } else if self.sneaking && !self.flying {
            CROUCHING
        } else {
            STANDING
        };
        let height = match desired {
            STANDING => 1.8,
            CROUCHING => 1.5,
            _ => return desired,
        };
        if self.gamemode == 3
            || super::super::ride::vehicle_of(self.uuid).is_some()
            || self.fits(height)
        {
            desired
        } else if desired == STANDING && self.fits(1.5) {
            CROUCHING
        } else if self.fits(0.6) {
            SWIMMING
        } else {
            // Stuck inside a block: the pose stays as it was.
            self.survival.sent_pose
        }
    }

    /// How far the eyes are above the feet.
    pub(in super::super) fn eye_height(&self) -> f64 {
        eye_height(self.survival.sent_pose)
    }

    fn sync_meta(&mut self) {
        // The combat kill packet goes out before a dead player's health does.
        if self.survival.dead && !self.survival.death_processed {
            return;
        }
        // `LivingEntity.tick`: the arrows fall out one after another, the sooner the more.
        if self.survival.dead {
            self.look.arrows = 0;
        } else if self.look.arrows > 0 {
            if self.look.arrow_ticks <= 0 {
                self.look.arrow_ticks = 20 * (30 - self.look.arrows);
            }
            self.look.arrow_ticks -= 1;
            if self.look.arrow_ticks <= 0 {
                self.look.arrows -= 1;
            }
        }
        self.update_swimming();
        let pose = self.pose();
        self.survival.sent_pose = pose;
        let revision = ferrite_net::settings::revision();
        if self.look.settings_seen != Some(revision) {
            self.look.settings_seen = Some(revision);
            (self.look.left_handed, self.look.skin_parts) =
                ferrite_net::settings::appearance(self.uuid).unwrap_or_default();
        }
        let particles_now = self.effects.particles();
        let flags = u8::from(self.survival.fire_ticks > 0)
            | (u8::from(self.sneaking) << 1)
            | (u8::from(self.survival.sprinting) << 3)
            | (u8::from(self.swimming) << 4)
            | (u8::from(self.effects.invisibility() || self.gamemode == 3) << 5)
            | (u8::from(self.effects.glowing()) << 6)
            | (u8::from(self.gliding) << 7);
        let now = Meta {
            flags,
            air: self.survival.air.max(0),
            pose,
            frozen: self.survival.freeze_ticks,
            living: if self.spin_ticks > 0 {
                4
            } else {
                self.item_use_flags()
            },
            health: self.survival.health,
            ambient: !self.effects.is_empty() && self.effects.iter().all(|e| e.ambient),
            particles: particles_now,
            bed: self
                .sleeping
                .map(|at| ferrite_protocol::types::BlockPos::new(at[0], at[1], at[2]).pack()),
            main_hand: i32::from(!self.look.left_handed),
            skin_parts: self.look.skin_parts,
            absorption: self.survival.absorption,
            arrows: self.look.arrows,
        };
        if now == self.look.meta {
            return;
        }
        let values = now.since(&self.look.meta);
        self.look.meta = now;
        self.look.changed = true;
        send(
            self,
            &SetEntityData {
                id: VarInt(self.entity),
                values: values.clone(),
            },
        );
        self.broadcast_chunk_others(packet(&SetEntityData {
            id: VarInt(self.entity),
            values,
        }));
    }

    /// `ServerEntity.sendPairingData`: entity data, attributes and equipment.
    fn rebuild_look(&mut self) {
        let mut packets = Vec::with_capacity(3);
        let values = self.look.meta.since(&Meta::default());
        if !values.is_empty() {
            packets.push(packet(&SetEntityData {
                id: VarInt(self.entity),
                values,
            }));
        }
        let attributes: Vec<AttributeSnapshot> = self
            .look
            .attributes
            .iter()
            .filter_map(|(path, stored)| snapshot(path, stored))
            .collect();
        if !attributes.is_empty() {
            packets.push(packet(&UpdateAttributes {
                entity_id: VarInt(self.entity),
                attributes,
            }));
        }
        let slots: Vec<_> = self
            .look
            .gear
            .iter()
            .enumerate()
            .filter(|(_, stack)| !stack.is_empty())
            .map(|(slot, stack)| (slot as u8, stack.clone()))
            .collect();
        if !slots.is_empty() {
            packets.push(packet(&SetEquipment {
                entity_id: VarInt(self.entity),
                slots,
            }));
        }
        *self.look.shared.lock().unwrap_or_else(|e| e.into_inner()) = packets;
    }

    /// `Equippable.swapWithEquipmentSlot`: a right-click puts the held armour on. `None` when
    /// the stack is not something to wear, else whether it was put on.
    pub(super) fn wear_held(&mut self, slot: usize) -> Option<bool> {
        let held = self.inventory.get(slot).clone();
        let equippable = Equippable::of(&held)?;
        let target = match equippable.slot.as_str() {
            "head" => ferrite_inventory::HEAD,
            "chest" => ferrite_inventory::CHEST,
            "legs" => ferrite_inventory::LEGS,
            "feet" => ferrite_inventory::FEET,
            "offhand" => ferrite_inventory::OFFHAND,
            _ => return None,
        };
        if !equippable.swappable || !equippable.for_players {
            return None;
        }
        let creative = self.gamemode == 1;
        let worn = self.inventory.get(target).clone();
        let cursed = ferrite_entity::combat::has_binding_curse(&worn);
        if (cursed && !creative) || (worn.item == held.item && worn.components == held.components) {
            return Some(false);
        }
        if held.count <= 1 {
            let back = if worn.is_empty() && creative {
                held.clone()
            } else {
                worn
            };
            self.inventory.set(target, held);
            self.inventory.set(slot, back);
        } else {
            self.inventory.set(target, held.copy_with_count(1));
            if !creative {
                self.inventory
                    .set(slot, held.copy_with_count(held.count - 1));
            }
            if !worn.is_empty() {
                let mut worn = worn;
                self.inventory.add(&mut worn, creative);
                if !worn.is_empty() {
                    self.menus.thrown.push(worn);
                }
            }
        }
        self.sync_containers();
        Some(true)
    }
}

/// The parts of `minecraft:equippable` that wearing a piece needs.
struct Equippable {
    slot: String,
    sound: String,
    swappable: bool,
    for_players: bool,
}

impl Equippable {
    fn of(stack: &ferrite_item::ItemStack) -> Option<Self> {
        if stack.is_empty() {
            return None;
        }
        let id = ferrite_item::component_ids::EQUIPPABLE;
        let tag = stack.effective_component(id)?.to_nbt().ok()?;
        let ferrite_nbt::Tag::Compound(fields) = tag else {
            return None;
        };
        let text = |key: &str| match fields.get(key) {
            Some(ferrite_nbt::Tag::String(value)) => Some(value.clone()),
            _ => None,
        };
        let allowed = match fields.get("allowed_entities") {
            None => true,
            Some(ferrite_nbt::Tag::String(name)) => {
                name.strip_prefix("minecraft:").unwrap_or(name) == "player"
            }
            Some(ferrite_nbt::Tag::List(ferrite_nbt::List::String(names))) => names
                .iter()
                .any(|name| name.strip_prefix("minecraft:").unwrap_or(name) == "player"),
            Some(_) => false,
        };
        Some(Self {
            slot: text("slot")?,
            sound: text("equip_sound")
                .unwrap_or_else(|| "minecraft:item.armor.equip_generic".into()),
            swappable: !matches!(fields.get("swappable"), Some(ferrite_nbt::Tag::Byte(0))),
            for_players: allowed,
        })
    }
}
