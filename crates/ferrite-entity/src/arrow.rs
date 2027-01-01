//! Arrow projectiles (vanilla `AbstractArrow`): the flight physics, block collision and hit
//! detection used by skeleton bows and player bows.
//!
//! An arrow is an ordinary entity of type `minecraft:arrow` with an [`ArrowState`] carrying the
//! damage and owner; the tracker sends it like any other entity. [`tick_arrows`] advances every
//! arrow against the region's blocks and entities and reports player hits, which the region
//! applies because players are not in the entity store.

use crate::game_event::{self, Event, Source, post, post_block, post_from};
use crate::guard::{Meets, Question};
use crate::id::EntityKey;
use crate::metadata::thrown;
use crate::mob;
use crate::physics::{self, BlockGetter};
use crate::rng::Rng;
use crate::store::{EntityData, EntityRecord, EntityStore, Flags};
use crate::{allocate_id, random_uuid};
use ferrite_math::{AABB, Vec3};
use ferrite_protocol::packets::play::{ItemStack, MetaValue};
use std::sync::OnceLock;
use uuid::Uuid;

/// Vanilla `AbstractArrow` gravity per tick.
pub const GRAVITY: f64 = 0.05;
/// Vanilla `LlamaSpit` gravity per tick.
pub const LLAMA_SPIT_GRAVITY: f64 = 0.06;
/// Vanilla arrow drag (`0.99`).
pub const DRAG: f64 = 0.99_f32 as f64;
/// The drag of thrown things in water.
const WATER_DRAG: f64 = 0.8_f32 as f64;
/// Vanilla `AbstractArrow` despawn age (`1200` ticks).
pub const LIFETIME: u32 = 1200;
/// Vanilla full-draw arrow speed.
pub const SPEED: f64 = 3.0;
pub const WIDTH: f64 = 0.5;
pub const HEIGHT: f64 = 0.5;
/// Ticks before an arrow can hit its shooter.
pub const OWNER_GRACE: u32 = 5;
/// Vanilla `Stray.getArrow`: Slowness I for 30 seconds (600 ticks).
pub const STRAY_SLOWNESS_TICKS: i32 = 600;
/// Vanilla `Bogged.getArrow`: Poison I for 5 seconds (100 ticks).
pub const BOGGED_POISON_TICKS: i32 = 100;
/// Vanilla `AbstractHurtingProjectile.accelerationPower`.
pub const SMALL_FIREBALL_ACCELERATION: f64 = 0.1;
/// Vanilla `AbstractHurtingProjectile.getInertia()` in air and liquid.
pub const SMALL_FIREBALL_INERTIA: f64 = 0.95;
pub const SMALL_FIREBALL_WATER_INERTIA: f64 = 0.8;

/// `AbstractArrow.Pickup`: who may take a landed arrow.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Pickup {
    #[default]
    Disallowed,
    Allowed,
    /// It cost nothing: it only disappears, for players who need no items.
    CreativeOnly,
}

impl Pickup {
    /// `Pickup.byOrdinal`.
    pub fn from_ordinal(ordinal: i32) -> Self {
        match ordinal {
            1 => Self::Allowed,
            2 => Self::CreativeOnly,
            _ => Self::Disallowed,
        }
    }

    pub fn ordinal(self) -> i8 {
        self as i8
    }
}

/// Per-arrow state beside the entity columns.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArrowState {
    /// Damage on the next hit.
    pub damage: f32,
    /// Shooter UUID, so an arrow does not hit its owner immediately.
    pub owner: Option<Uuid>,
    pub critical: bool,
    pub age: u32,
    /// A channeling trident calls lightning on the mob it hits during a thunderstorm.
    pub channeling: bool,
    /// Optional potion effect applied to struck living entities (Stray Slowness, Bogged Poison).
    pub effect: Option<crate::effect::MobEffectInstance>,
    /// The arrow hit a block and rests there (`IN_GROUND`), so a player can pick it up.
    pub stuck: bool,
    /// `minecraft:flame` bow enchantment: ignites struck entities for 100 ticks (5 seconds).
    pub flame: bool,
    /// `minecraft:punch` bow enchantment level: extra horizontal knockback on hit.
    pub punch: i32,
    /// `minecraft:piercing` crossbow enchantment level: remaining mobs the arrow can pierce through.
    pub pierce_level: i32,
    /// `damage` is `AbstractArrow.baseDamage`: the hit is that times the arrow's speed.
    pub by_speed: bool,
    pub pickup: Pickup,
    /// Ticks in the ground (`AbstractArrow.inGroundTime`), counted up to 5.
    pub in_ground: u8,
    pub trident: TridentState,
    /// `LargeFireball.explosionPower`; nothing else has it.
    pub explosion_power: i8,
}

/// What `ThrownTrident` adds to an arrow.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TridentState {
    /// It hit something or came to rest, and hurts nobody any more.
    pub dealt_damage: bool,
    /// The level of `minecraft:loyalty`.
    pub loyalty: u8,
    /// The level of `minecraft:impaling`.
    pub impaling: u8,
    /// It flies back to its owner through everything.
    pub returning: bool,
}

impl ArrowState {
    /// `AbstractArrow.onHitEntity`: `ceil(speed * baseDamage)`, and a critical arrow adds up to
    /// half of it again.
    fn hit_damage(&self, speed: f64, entity: i32) -> f32 {
        if !self.by_speed {
            return self.damage;
        }
        // `f32` base damage such as 2.5 is exact; the speed is a `float` in vanilla too.
        let mut damage = (f64::from(speed as f32) * f64::from(self.damage))
            .clamp(0.0, 2_147_483_647.0)
            .ceil();
        if self.critical {
            let seed = (entity as u64) << 32 | u64::from(self.age);
            let bonus =
                Rng::new(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15)).next_int(damage as i32 / 2 + 2);
            damage += f64::from(bonus);
        }
        damage as f32
    }
}

/// What a tipped arrow item does to whoever it hits: its potion contents, shortened by
/// `minecraft:potion_duration_scale` (`Arrow.doPostHurtEffects`).
pub fn tipped_effects(stack: &ferrite_item::ItemStack) -> Vec<crate::effect::MobEffectInstance> {
    let Some(ferrite_item::Component::PotionContents(contents)) =
        stack.effective_component(ferrite_item::component_ids::POTION_CONTENTS)
    else {
        return Vec::new();
    };
    let scale = match stack
        .effective_component(ferrite_item::component_ids::POTION_DURATION_SCALE)
        .and_then(|component| component.to_nbt().ok())
    {
        Some(ferrite_nbt::Tag::Float(scale)) => scale,
        Some(ferrite_nbt::Tag::Double(scale)) => scale as f32,
        _ => 1.0,
    };
    crate::potion::effects_from_component(&contents)
        .into_iter()
        .map(|mut effect| {
            // `MobEffectInstance.withScaledDuration`; an endless effect (-1) stays endless.
            if effect.duration != -1 {
                effect.duration = ((effect.duration as f32 * scale).floor() as i32).max(1);
            }
            effect
        })
        .collect()
}

/// Puts the arrow item on a flying arrow (`AbstractArrow.setPickupItemStack`): what is picked up
/// again, the effects of a tipped one and its colour (`Arrow.updateColor`).
pub fn set_pickup_item(record: &mut EntityRecord, stack: &ferrite_item::ItemStack) {
    let mut stack = stack.copy_with_count(1);
    if stack
        .components
        .unset(ferrite_item::component_ids::INTANGIBLE_PROJECTILE)
        .is_some()
        && let Some(state) = record.data.arrow.as_mut()
    {
        state.pickup = Pickup::CreativeOnly;
    }
    record.data.thrown_potion = Some(stack.clone());
    if record.data.kind != arrow_type() {
        return;
    }
    let color = match stack.effective_component(ferrite_item::component_ids::POTION_CONTENTS) {
        Some(ferrite_item::Component::PotionContents(contents)) => {
            contents.custom_color.unwrap_or_else(|| {
                let effects = crate::potion::effects_from_component(&contents);
                crate::potion::PotionCloud::blended_color(&effects)
                    .unwrap_or(crate::potion::PotionCloud::DEFAULT_COLOR)
                    | 0xFF00_0000_u32 as i32
            })
        }
        _ => -1,
    };
    record
        .data
        .metadata
        .set(crate::metadata::arrow::EFFECT_COLOR, MetaValue::Int(color));
}

/// The arrow a bow, crossbow or dispenser shoots for an arrow item (`ArrowItem.createArrow`):
/// plain, spectral or tipped. `base_damage` is multiplied by the speed when it hits.
pub fn new_arrow_of(
    stack: &ferrite_item::ItemStack,
    pos: Vec3,
    vel: Vec3,
    base_damage: f32,
    owner: Option<Uuid>,
    rng: &mut Rng,
) -> EntityRecord {
    let mut record = if stack.name() == Some("minecraft:spectral_arrow") {
        new_spectral_arrow(pos, vel, base_damage, owner, rng)
    } else {
        new_arrow(pos, vel, base_damage, owner, rng)
    };
    if let Some(state) = record.data.arrow.as_mut() {
        state.by_speed = true;
        state.pickup = Pickup::Allowed;
    }
    set_pickup_item(&mut record, stack);
    record
}

/// Shows whether an arrow is critical and how far it pierces.
pub fn sync_flight_metadata(record: &mut EntityRecord) {
    let Some(state) = record.data.arrow else {
        return;
    };
    let metadata = &mut record.data.metadata;
    metadata.set(
        crate::metadata::arrow::FLAGS,
        MetaValue::Byte(i8::from(state.critical)),
    );
    metadata.set(
        crate::metadata::arrow::PIERCE_LEVEL,
        MetaValue::Byte(state.pierce_level as i8),
    );
}

/// Where channeling tridents hit a mob since the region last looked, and who threw them.
pub static CHANNELED: std::sync::Mutex<Vec<(Vec3, Option<Uuid>)>> =
    std::sync::Mutex::new(Vec::new());

/// Entity type id of `minecraft:arrow`.
/// Entity type id of `minecraft:spectral_arrow`.
pub fn spectral_arrow_type() -> u16 {
    static KIND: OnceLock<u16> = OnceLock::new();
    *KIND.get_or_init(|| {
        ferrite_data::entity_props::by_name("spectral_arrow")
            .expect("vanilla has a spectral_arrow entity type")
            .id
    })
}

/// Defines 26.3 per-type metadata for a projectile [`Kind`] (replacing any previous projectile
/// definitions on `metadata`).
pub fn define_projectile_metadata(metadata: &mut crate::Metadata, kind: Kind, critical: bool) {
    use crate::metadata::{arrow as meta, wither_skull};

    *metadata = crate::Metadata::default();
    match kind {
        Kind::Arrow | Kind::SpectralArrow => {
            metadata.define(meta::FLAGS, MetaValue::Byte(0));
            metadata.define(meta::PIERCE_LEVEL, MetaValue::Byte(0));
            metadata.define(meta::IN_GROUND, MetaValue::Boolean(false));
            if kind == Kind::Arrow {
                metadata.define(meta::EFFECT_COLOR, MetaValue::Int(-1));
            }
            if critical {
                metadata.set(meta::FLAGS, MetaValue::Byte(meta::FLAG_CRITICAL));
            }
        }
        Kind::Trident => {
            metadata.define(meta::FLAGS, MetaValue::Byte(0));
            metadata.define(meta::PIERCE_LEVEL, MetaValue::Byte(0));
            metadata.define(meta::IN_GROUND, MetaValue::Boolean(false));
            metadata.define(meta::TRIDENT_LOYALTY, MetaValue::Byte(0));
            metadata.define(meta::TRIDENT_FOIL, MetaValue::Boolean(false));
            if critical {
                metadata.set(meta::FLAGS, MetaValue::Byte(meta::FLAG_CRITICAL));
            }
        }
        Kind::WitherSkull => {
            metadata.define(wither_skull::DANGEROUS, MetaValue::Boolean(false));
        }
        Kind::Snowball
        | Kind::Egg
        | Kind::EnderPearl
        | Kind::ExperienceBottle
        | Kind::SplashPotion
        | Kind::LingeringPotion
        | Kind::Fireball
        | Kind::SmallFireball => {
            let item_name = match kind {
                Kind::Fireball | Kind::SmallFireball => "minecraft:fire_charge",
                Kind::Snowball => "minecraft:snowball",
                Kind::Egg => "minecraft:egg",
                Kind::EnderPearl => "minecraft:ender_pearl",
                Kind::ExperienceBottle => "minecraft:experience_bottle",
                Kind::SplashPotion => "minecraft:splash_potion",
                Kind::LingeringPotion => "minecraft:lingering_potion",
                _ => unreachable!(),
            };
            let stack = ferrite_item::item_id(item_name)
                .map(|id| ItemStack {
                    count: 1,
                    item_id: i32::from(id),
                })
                .unwrap_or_default();
            metadata.define(thrown::ITEM, MetaValue::ItemStack(stack));
        }
        Kind::DragonFireball
        | Kind::ShulkerBullet
        | Kind::LlamaSpit
        | Kind::WindCharge
        | Kind::BreezeWindCharge => {}
    }
    metadata.clear_dirty();
}

/// A spectral arrow: flies like an arrow and makes the mob it hits glow for ten seconds.
pub fn new_spectral_arrow(
    pos: Vec3,
    vel: Vec3,
    damage: f32,
    owner: Option<Uuid>,
    rng: &mut Rng,
) -> EntityRecord {
    let mut record = new_arrow(pos, vel, damage, owner, rng);
    record.data.kind = spectral_arrow_type();
    define_projectile_metadata(&mut record.data.metadata, Kind::SpectralArrow, false);
    record
}

/// `Arrow.EXPOSED_POTION_DECAY_TIME`.
const EXPOSED_POTION_DECAY_TICKS: u32 = 600;

/// `SpectralArrow.DEFAULT_DURATION`.
pub const SPECTRAL_GLOW_TICKS: i32 = 200;

pub fn arrow_type() -> u16 {
    static KIND: OnceLock<u16> = OnceLock::new();
    *KIND.get_or_init(|| {
        ferrite_data::entity_props::by_name("arrow")
            .expect("vanilla has an arrow entity type")
            .id
    })
}

/// A new arrow at `pos` flying with `vel`.
pub fn new_arrow(
    pos: Vec3,
    vel: Vec3,
    damage: f32,
    owner: Option<Uuid>,
    _rng: &mut Rng,
) -> EntityRecord {
    let mut data = EntityData::new(allocate_id(), random_uuid(), arrow_type(), WIDTH, HEIGHT);
    let horizontal = (vel.x * vel.x + vel.z * vel.z).sqrt();
    data.yaw = vel.x.atan2(vel.z).to_degrees() as f32;
    data.pitch = vel.y.atan2(horizontal).to_degrees() as f32;
    data.head_yaw = data.yaw;
    define_projectile_metadata(&mut data.metadata, Kind::Arrow, false);
    data.arrow = Some(ArrowState {
        damage,
        owner,
        critical: false,
        age: 0,
        channeling: false,
        effect: None,
        stuck: false,
        flame: false,
        punch: 0,
        pierce_level: 0,
        by_speed: false,
        pickup: Pickup::Disallowed,
        in_ground: 0,
        trident: TridentState::default(),
        explosion_power: 1,
    });
    // Vanilla arrows do not randomise their start inside the block.
    EntityRecord {
        pos,
        vel,
        flags: Flags::default(),
        data,
    }
}

/// Vanilla `ThrowableProjectile` gravity per tick (snowball, egg, ender pearl, potion).
pub const THROWN_GRAVITY: f64 = 0.03;
/// `ThrownExperienceBottle.getDefaultGravity`.
pub const EXPERIENCE_BOTTLE_GRAVITY: f64 = 0.07;
/// `ThrownPotion.getDefaultGravity`.
pub const POTION_GRAVITY: f64 = 0.05;
/// Box size of a thrown snowball, egg, ender pearl or bottle.
pub const THROWN_SIZE: f64 = 0.25;
/// `WindCharge` disappears after five seconds (`AbstractWindCharge.getLifetime`).
pub const WIND_CHARGE_LIFETIME: u32 = 100;
/// How far a wind charge bursts and how hard it pushes.
pub const WIND_CHARGE_RADIUS: f64 = 3.0;
pub const WIND_CHARGE_PUSH: f64 = 1.2;
/// Vanilla wind charges deal one point of damage.
pub const WIND_CHARGE_DAMAGE: f32 = 1.0;

/// Which projectile an entity of this module is, told apart by its entity type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Arrow,
    Snowball,
    Egg,
    EnderPearl,
    /// `minecraft:fireball` (the large one): flies straight and explodes where it lands.
    Fireball,
    /// `minecraft:small_fireball` (blaze, fire charge): flies straight; the region burns what it hits.
    SmallFireball,
    /// `minecraft:dragon_fireball`: flies straight; the region leaves a breath cloud where it lands.
    DragonFireball,
    /// `minecraft:wither_skull`: flies straight and explodes where it lands.
    WitherSkull,
    /// `minecraft:shulker_bullet`: flies straight (no homing) and hurts what it hits for 4.
    ShulkerBullet,
    /// `minecraft:spectral_arrow`: an arrow whose mob target glows.
    SpectralArrow,
    /// `minecraft:trident`: flies like an arrow for 8 damage; the region drops the item where it ends.
    Trident,
    /// `minecraft:llama_spit`: flies like an arrow for 1 damage.
    LlamaSpit,
    /// `minecraft:experience_bottle`: arcs like a thrown item and drops experience where it lands.
    ExperienceBottle,
    /// `minecraft:wind_charge`: flies straight, then bursts and pushes nearby entities.
    WindCharge,
    /// `minecraft:breeze_wind_charge`: flies and bursts like a wind charge.
    BreezeWindCharge,
    /// `minecraft:splash_potion`: arcs like a thrown item; the region bursts the potion where it lands.
    SplashPotion,
    /// `minecraft:lingering_potion`: arcs like a splash potion; the region leaves a cloud where it lands.
    LingeringPotion,
}

impl Kind {
    pub const ALL: [Self; 17] = [
        Self::Arrow,
        Self::Snowball,
        Self::Egg,
        Self::EnderPearl,
        Self::Fireball,
        Self::SmallFireball,
        Self::DragonFireball,
        Self::WitherSkull,
        Self::ShulkerBullet,
        Self::SpectralArrow,
        Self::Trident,
        Self::LlamaSpit,
        Self::ExperienceBottle,
        Self::WindCharge,
        Self::BreezeWindCharge,
        Self::SplashPotion,
        Self::LingeringPotion,
    ];

    fn entity_types() -> &'static [u16; Self::ALL.len()] {
        static IDS: OnceLock<[u16; Kind::ALL.len()]> = OnceLock::new();
        IDS.get_or_init(|| {
            Kind::ALL.map(|kind| {
                ferrite_data::entity_props::by_name(kind.entity_name())
                    .expect("vanilla has the projectile entity types")
                    .id
            })
        })
    }

    pub fn entity_name(self) -> &'static str {
        match self {
            Self::Arrow => "arrow",
            Self::Snowball => "snowball",
            Self::Egg => "egg",
            Self::EnderPearl => "ender_pearl",
            Self::Fireball => "fireball",
            Self::SmallFireball => "small_fireball",
            Self::DragonFireball => "dragon_fireball",
            Self::WitherSkull => "wither_skull",
            Self::ShulkerBullet => "shulker_bullet",
            Self::SpectralArrow => "spectral_arrow",
            Self::Trident => "trident",
            Self::LlamaSpit => "llama_spit",
            Self::ExperienceBottle => "experience_bottle",
            Self::WindCharge => "wind_charge",
            Self::BreezeWindCharge => "breeze_wind_charge",
            Self::SplashPotion => "splash_potion",
            Self::LingeringPotion => "lingering_potion",
        }
    }

    /// The projectile for a `minecraft:` entity key; arrows are not "thrown".
    pub fn thrown_from_name(name: &str) -> Option<Self> {
        match name.strip_prefix("minecraft:").unwrap_or(name) {
            "snowball" => Some(Self::Snowball),
            "egg" | "brown_egg" | "blue_egg" => Some(Self::Egg),
            "ender_pearl" => Some(Self::EnderPearl),
            "fireball" => Some(Self::Fireball),
            "small_fireball" => Some(Self::SmallFireball),
            "wither_skull" => Some(Self::WitherSkull),
            "shulker_bullet" => Some(Self::ShulkerBullet),
            "experience_bottle" => Some(Self::ExperienceBottle),
            "wind_charge" => Some(Self::WindCharge),
            "breeze_wind_charge" => Some(Self::BreezeWindCharge),
            "splash_potion" => Some(Self::SplashPotion),
            "lingering_potion" => Some(Self::LingeringPotion),
            _ => None,
        }
    }

    /// A thrown potion bottle, whose contents the region keeps beside the projectile.
    pub fn is_potion(self) -> bool {
        matches!(self, Self::SplashPotion | Self::LingeringPotion)
    }

    pub fn entity_type(self) -> u16 {
        Self::entity_types()[self as usize]
    }
}

/// The egg item of each chicken variant that is not temperate (0 cold, 2 warm).
const VARIANT_EGGS: [(u8, &str); 2] = [(0, "minecraft:blue_egg"), (2, "minecraft:brown_egg")];

/// The chicken variant an egg item hatches; `None` for the plain temperate egg.
pub fn egg_variant_of(item: &str) -> Option<u8> {
    VARIANT_EGGS
        .iter()
        .find(|(_, egg)| *egg == item)
        .map(|(variant, _)| *variant)
}

/// Gives a thrown egg the look (and so the hatch variant) of a brown or blue egg.
pub fn set_egg_variant(record: &mut EntityRecord, variant: Option<u8>) {
    let Some((_, egg)) = VARIANT_EGGS.iter().find(|(id, _)| Some(*id) == variant) else {
        return;
    };
    if let Some(id) = ferrite_item::item_id(egg) {
        let stack = ItemStack {
            count: 1,
            item_id: i32::from(id),
        };
        record
            .data
            .metadata
            .set(thrown::ITEM, MetaValue::ItemStack(stack));
    }
}

/// The variant of a thrown egg, read back from the item it shows.
fn thrown_egg_variant(data: &EntityData) -> Option<u8> {
    let Some(MetaValue::ItemStack(stack)) = data.metadata.get(thrown::ITEM) else {
        return None;
    };
    VARIANT_EGGS
        .iter()
        .find(|(_, egg)| ferrite_item::item_id(egg).map(i32::from) == Some(stack.item_id))
        .map(|(variant, _)| *variant)
}

/// Which projectile `data` is, when its type is one of ours.
pub fn kind_of(data: &EntityData) -> Option<Kind> {
    static BY_TYPE: OnceLock<Box<[Option<Kind>]>> = OnceLock::new();
    let table = BY_TYPE.get_or_init(|| {
        let max = Kind::ALL
            .iter()
            .map(|kind| usize::from(kind.entity_type()))
            .max()
            .unwrap_or(0);
        let mut table = vec![None; max + 1];
        for kind in Kind::ALL {
            table[usize::from(kind.entity_type())] = Some(kind);
        }
        table.into_boxed_slice()
    });
    table.get(usize::from(data.kind)).copied().flatten()
}

/// A llama's spit: an arrow in flight for one point of damage.
pub fn new_spit(pos: Vec3, vel: Vec3) -> EntityRecord {
    let mut record = new_arrow(pos, vel, 1.0, None, &mut Rng::new(0));
    record.data.kind = Kind::LlamaSpit.entity_type();
    record.data.width = 0.25;
    record.data.height = 0.25;
    define_projectile_metadata(&mut record.data.metadata, Kind::LlamaSpit, false);
    record
}

/// A thrown trident: an arrow in flight with a bigger box and a trident damage.
pub fn new_trident(pos: Vec3, vel: Vec3, owner: Option<Uuid>) -> EntityRecord {
    let mut record = new_arrow(pos, vel, TRIDENT_DAMAGE, owner, &mut Rng::new(0));
    record.data.kind = Kind::Trident.entity_type();
    record.data.width = 0.5;
    record.data.height = 0.5;
    define_projectile_metadata(&mut record.data.metadata, Kind::Trident, false);
    record
}

/// Puts the trident item on a thrown trident: what comes back, and its enchantments.
pub fn set_trident_item(record: &mut EntityRecord, stack: &ferrite_item::ItemStack) {
    set_pickup_item(record, stack);
    let level =
        |name: &str| match stack.effective_component(ferrite_item::component_ids::ENCHANTMENTS) {
            Some(ferrite_item::Component::Enchantments(enchantments)) => {
                enchantments.level(name).unwrap_or(0).clamp(0, 127) as u8
            }
            _ => 0,
        };
    let loyalty = level("minecraft:loyalty");
    if let Some(state) = record.data.arrow.as_mut() {
        state.channeling = level("minecraft:channeling") > 0;
        state.trident.loyalty = loyalty;
        state.trident.impaling = level("minecraft:impaling");
    }
    let foil = match stack
        .effective_component(ferrite_item::component_ids::ENCHANTMENT_GLINT_OVERRIDE)
        .and_then(|component| component.to_nbt().ok())
    {
        Some(ferrite_nbt::Tag::Byte(shown)) => shown != 0,
        _ => matches!(
            stack.effective_component(ferrite_item::component_ids::ENCHANTMENTS),
            Some(ferrite_item::Component::Enchantments(enchantments)) if !enchantments.is_empty()
        ),
    };
    let metadata = &mut record.data.metadata;
    metadata.set(
        crate::metadata::arrow::TRIDENT_LOYALTY,
        MetaValue::Byte(loyalty as i8),
    );
    metadata.set(
        crate::metadata::arrow::TRIDENT_FOIL,
        MetaValue::Boolean(foil),
    );
}

/// `ThrownTrident.onHitEntity`: it bounces off what it hit and hurts nobody else.
/// `Projectile.tick`: the first tick of a projectile is heard as its shot.
pub fn post_shot(store: &EntityStore, key: EntityKey, owner: Option<Uuid>) {
    if game_event::heard()
        && let Some(at) = store.pos(key)
    {
        post(Event::ProjectileShoot, at, owner.map(Source::new), None);
    }
}

fn bounce_trident(store: &mut EntityStore, key: EntityKey, vel: Vec3, mut arrow: ArrowState) {
    // `ProjectileDeflection.REVERSE` turns it round at half the speed.
    let mut back = Vec3::new(
        vel.x * -0.5 * 0.02 * DRAG,
        vel.y * -0.5 * 0.2 * DRAG,
        vel.z * -0.5 * 0.02 * DRAG,
    );
    back.y -= store.gravity(key, GRAVITY);
    store.set_vel(key, back);
    arrow.trident.dealt_damage = true;
    if let Some(data) = store.data_mut(key) {
        data.arrow = Some(arrow);
    }
}

/// Damage of a thrown trident (`ThrownTrident.BASE_DAMAGE`).
pub const TRIDENT_DAMAGE: f32 = 8.0;
/// A trident is thrown after being drawn this many ticks (`TridentItem.releaseUsing`).
pub const TRIDENT_MIN_DRAW: i32 = 10;
/// Launch speed of a thrown trident.
pub const TRIDENT_SPEED: f64 = 2.5;

/// Attaches a mob effect to an arrow projectile record (used by Strays and Bogged).
pub fn with_effect(
    mut record: EntityRecord,
    effect: crate::effect::MobEffectInstance,
) -> EntityRecord {
    if let Some(arrow) = record.data.arrow.as_mut() {
        arrow.effect = Some(effect);
    }
    record
}

/// A new snowball, egg or ender pearl at `pos` flying with `vel`.
pub fn new_thrown(kind: Kind, pos: Vec3, vel: Vec3, owner: Option<Uuid>) -> EntityRecord {
    let mut record = new_arrow(pos, vel, 0.0, owner, &mut Rng::new(0));
    record.data.kind = kind.entity_type();
    record.data.width = THROWN_SIZE;
    record.data.height = THROWN_SIZE;
    define_projectile_metadata(&mut record.data.metadata, kind, false);
    record
}

/// A thrown splash or lingering potion that carries its bottle stack on the entity record so
/// region handoffs keep the potion contents.
pub fn new_thrown_potion(
    kind: Kind,
    pos: Vec3,
    vel: Vec3,
    owner: Option<Uuid>,
    stack: ferrite_item::ItemStack,
) -> EntityRecord {
    let mut record = new_thrown(kind, pos, vel, owner);
    record.data.thrown_potion = Some(stack);
    record
}

/// What a thrown projectile hit when its flight ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitTarget {
    /// Collided with a solid block; `adjacent` is the air block outside the struck face.
    Block { adjacent: [i32; 3] },
    /// Collided with a player in the local region.
    Player(Uuid),
    /// Collided with a mob in the local region.
    Mob(EntityKey),
    /// Collided with a painting, a frame, a knot, an armor stand, a boat or a minecart.
    Thing(EntityKey),
}

/// Where a thrown projectile ended.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Landing {
    pub kind: Kind,
    /// The projectile entity's uuid, for state the region keeps beside it (a potion's contents).
    pub uuid: Uuid,
    pub owner: Option<Uuid>,
    pub pos: Vec3,
    pub hit: HitTarget,
    /// The block cell the projectile collided with, when the hit was a block.
    pub block: Option<[i32; 3]>,
    /// The chicken variant of a brown or blue egg.
    pub egg_variant: Option<u8>,
    /// [`ArrowState::explosion_power`].
    pub explosion_power: i8,
}

/// Advances every snowball, egg and ender pearl one tick and reports where each one landed.
/// Mobs are pushed away (they take no damage); the region teleports pearl owners.
pub fn tick_thrown(
    store: &mut EntityStore,
    blocks: &impl BlockGetter,
    players: &[(Uuid, AABB)],
) -> Vec<Landing> {
    if !store.has_arrows() {
        return Vec::new();
    }
    let keys = store.keys().to_vec();
    let mut landings = Vec::new();
    for key in keys {
        let Some(data) = store.data(key) else {
            continue;
        };
        let (Some(mut state), Some(kind)) = (data.arrow, kind_of(data)) else {
            continue;
        };
        let data_uuid = data.uuid;
        if matches!(
            kind,
            Kind::Arrow | Kind::SpectralArrow | Kind::Trident | Kind::LlamaSpit
        ) || store
            .flags(key)
            .is_some_and(|flags| flags.has(Flags::REMOVED))
        {
            continue;
        }
        let shot = state.age == 0;
        if shot && kind == Kind::ShulkerBullet {
            post_shot(store, key, state.owner);
        }
        state.age += 1;
        let lifetime = match kind {
            Kind::WindCharge | Kind::BreezeWindCharge => WIND_CHARGE_LIFETIME,
            _ => LIFETIME,
        };
        if state.age > lifetime {
            remove(store, key);
            continue;
        }
        let mut vel = store.vel(key).unwrap_or_default();
        // A fireball and a wind charge keep their speed and ignore gravity; a thrown bottle
        // falls faster than a snowball; the rest arc like thrown items.
        match kind {
            Kind::SmallFireball | Kind::Fireball | Kind::DragonFireball | Kind::WitherSkull => {
                // `AbstractHurtingProjectile.applyInertia`: constant directional acceleration (0.1)
                // damped by 0.95 in air or 0.8 in water.
                let len_sq = vel.length_sqr();
                if len_sq > 1.0e-12 {
                    let dir = vel * (1.0 / len_sq.sqrt());
                    let in_water = store
                        .bbox(key)
                        .is_some_and(|area| physics::fluid_height(blocks, area, false) > 0.0);
                    let inertia = if in_water {
                        SMALL_FIREBALL_WATER_INERTIA
                    } else {
                        SMALL_FIREBALL_INERTIA
                    };
                    vel = (vel + dir * SMALL_FIREBALL_ACCELERATION) * inertia;
                }
            }
            Kind::ShulkerBullet => {
                // Vanilla `ShulkerBullet.selectNextMoveDirection`: steer along the dominant axis
                // toward the nearest target player within 24 blocks.
                let pos = store.pos(key).unwrap_or_default();
                let mut best: Option<(f64, Vec3)> = None;
                for (_, aabb) in players {
                    let center = Vec3::new(
                        (aabb.min.x + aabb.max.x) * 0.5,
                        (aabb.min.y + aabb.max.y) * 0.5,
                        (aabb.min.z + aabb.max.z) * 0.5,
                    );
                    let d2 = pos.distance_to_sqr(center);
                    if d2 <= 24.0 * 24.0 && best.is_none_or(|(bd, _)| d2 < bd) {
                        best = Some((d2, center));
                    }
                }
                if let Some((_, target)) = best {
                    // `selectNextMoveDirection`: every 10 to 50 ticks along one axis that
                    // brings it closer, or straight on when within 2 blocks.
                    let delta = target - pos;
                    let open = |axis: usize| {
                        let d = [delta.x, delta.y, delta.z][axis];
                        let mut cell = [pos.x, pos.y, pos.z].map(|v| v.floor() as i32);
                        cell[axis] += d.signum() as i32;
                        d.abs() >= 1.0
                            && blocks
                                .block_state(cell[0], cell[1], cell[2])
                                .is_none_or(|s| {
                                    ferrite_data::block_props::collision_shape(s).is_empty()
                                })
                    };
                    let turns = (state.age / 20) as usize;
                    let axes: Vec<usize> = (0..3).filter(|&axis| open(axis)).collect();
                    let target_vel = if delta.length_sqr() < 4.0 || axes.is_empty() {
                        delta.normalize() * 0.15
                    } else {
                        let axis = axes[(turns + data_uuid.as_u128() as usize) % axes.len()];
                        let mut v = [0.0; 3];
                        v[axis] = [delta.x, delta.y, delta.z][axis].signum() * 0.15;
                        Vec3::new(v[0], v[1], v[2])
                    };
                    vel = vel + (target_vel - vel) * 0.2;
                } else {
                    // `ShulkerBullet.tick`: without a target it just falls.
                    vel.y -= store.gravity(key, 0.04);
                }
            }
            Kind::WindCharge | Kind::BreezeWindCharge => {
                vel.x *= DRAG;
                vel.z *= DRAG;
            }
            Kind::SplashPotion | Kind::LingeringPotion => {
                let in_water = store
                    .bbox(key)
                    .is_some_and(|area| physics::fluid_height(blocks, area, false) > 0.0);
                let drag = if in_water { WATER_DRAG } else { DRAG };
                vel.y -= store.gravity(key, POTION_GRAVITY);
                vel.x *= drag;
                vel.y *= drag;
                vel.z *= drag;
            }
            Kind::ExperienceBottle => {
                let in_water = store
                    .bbox(key)
                    .is_some_and(|area| physics::fluid_height(blocks, area, false) > 0.0);
                let drag = if in_water { WATER_DRAG } else { DRAG };
                vel.y -= store.gravity(key, EXPERIENCE_BOTTLE_GRAVITY);
                vel.x *= drag;
                vel.y *= drag;
                vel.z *= drag;
            }
            _ => {
                let in_water = store
                    .bbox(key)
                    .is_some_and(|area| physics::fluid_height(blocks, area, false) > 0.0);
                let drag = if in_water { WATER_DRAG } else { DRAG };
                vel.y -= store.gravity(key, THROWN_GRAVITY);
                vel.x *= drag;
                vel.y *= drag;
                vel.z *= drag;
            }
        }
        store.set_vel(key, vel);
        let from = store.pos(key).unwrap_or_default();
        // `ThrowableProjectile.tick`: it flies along a line up to the first block.
        let wall = block_on_path(blocks, from, from + vel);
        let pos = wall.as_ref().map_or(from + vel, |wall| wall.at);
        store.set_pos(key, pos);
        turn(store, key, vel);
        if shot && kind != Kind::ShulkerBullet {
            // `ThrowableProjectile.tick` moves it before `Projectile.tick` tells of the shot.
            post_shot(store, key, state.owner);
        }
        let block = wall.as_ref().map(|wall| wall.block);
        let cell = [
            pos.x.floor() as i32,
            pos.y.floor() as i32,
            pos.z.floor() as i32,
        ];
        let land = |store: &mut EntityStore,
                    landings: &mut Vec<Landing>,
                    hit: HitTarget,
                    block: Option<[i32; 3]>| {
            let egg_variant = (kind == Kind::Egg)
                .then(|| store.data(key).and_then(thrown_egg_variant))
                .flatten();
            let source = store.data(key).map(Source::of);
            match hit {
                HitTarget::Block { .. } => {
                    let at = block.unwrap_or(cell);
                    let state = blocks.block_state(at[0], at[1], at[2]);
                    post_block(Event::ProjectileLand, at, source, state);
                }
                _ => post(Event::ProjectileLand, pos, source, None),
            }
            landings.push(Landing {
                egg_variant,
                kind,
                uuid: data_uuid,
                owner: state.owner,
                pos,
                hit,
                block,
                explosion_power: state.explosion_power,
            });
            remove(store, key);
        };
        // `ProjectileUtil.getHitResultOnMoveVector`: the nearest thing on this tick's path, so a
        // fast throw does not skip what stands between two ticks.
        let margin = ((f64::from(state.age) - 2.0) / 20.0).clamp(0.0, 0.3);
        let struck = |target: AABB| {
            let target = target.inflate(margin, margin, margin);
            if target.contains(from) {
                return Some(0.0);
            }
            target
                .clip(from, pos)
                .map(|hit| (hit.location - from).length())
        };
        let grace = state.age <= OWNER_GRACE;
        let near = store.query_vec(
            AABB::new(from.x, from.y, from.z, from.x, from.y, from.z)
                .union(AABB::new(pos.x, pos.y, pos.z, pos.x, pos.y, pos.z))
                .inflate(1.0, 1.0, 1.0),
        );
        let hit_player = players
            .iter()
            .filter(|(uuid, _)| !(grace && state.owner == Some(*uuid)))
            .filter_map(|(uuid, box_)| Some((struck(*box_)?, HitTarget::Player(*uuid))));
        let hit_other = near
            .into_iter()
            .filter(|&other| other != key)
            .filter_map(|other| {
                let data = store.data(other)?;
                let what = if mob::is_mob(store, other) {
                    if grace && state.owner == Some(data.uuid) {
                        return None;
                    }
                    HitTarget::Mob(other)
                } else if stops_projectiles(store, other) && !(grace && is_vehicle(data)) {
                    HitTarget::Thing(other)
                } else {
                    return None;
                };
                Some((struck(store.bbox(other)?)?, what))
            });
        let hit = hit_player
            .chain(hit_other)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, what)| what);
        let allows = |what: Meets| {
            store.allows(Question::Strikes {
                projectile: key,
                what,
            })
        };
        let hit = hit.filter(|hit| match *hit {
            HitTarget::Player(uuid) => allows(Meets::Player(uuid)),
            HitTarget::Mob(target) | HitTarget::Thing(target) => allows(Meets::Entity(target)),
            HitTarget::Block { .. } => true,
        });
        // The edge of the loaded world stops it too, but is no block.
        if let Some(wall) = wall.filter(|_| hit.is_none())
            && let at = wall.block
            && (blocks.block_state(at[0], at[1], at[2]).is_none()
                || allows(Meets::Block(at, Some(wall.face))))
        {
            let (dx, dy, dz) = wall.face.step();
            let adjacent = [at[0] + dx, at[1] + dy, at[2] + dz];
            land(store, &mut landings, HitTarget::Block { adjacent }, block);
            continue;
        }
        if let Some(HitTarget::Player(uuid)) = hit {
            land(store, &mut landings, HitTarget::Player(uuid), None);
            continue;
        }
        let target = match hit {
            Some(HitTarget::Mob(target)) => Some(target),
            _ => None,
        };
        if let Some(target) = target {
            // Vanilla `Snowball.onHitEntity`: blazes take 3 damage from snowballs.
            if kind == Kind::Snowball
                && mob::state(store, target).is_some_and(|s| s.kind == mob::MobKind::Blaze)
            {
                store.blame(crate::guard::Blame {
                    cause: "PROJECTILE",
                    by: state.owner,
                    direct: Some(data_uuid),
                });
                mob::hurt(store, target, 3.0, Some(pos));
            }
            if matches!(
                kind,
                Kind::Snowball | Kind::Egg | Kind::EnderPearl | Kind::ExperienceBottle
            ) {
                // Vanilla knockback of a thrown item: 0.4 away from the projectile's heading.
                let length = (vel.x * vel.x + vel.z * vel.z).sqrt().max(1.0e-4);
                let mut push = store.vel(target).unwrap_or_default();
                push.x += vel.x / length * 0.4;
                push.z += vel.z / length * 0.4;
                push.y = push.y.max(0.3);
                store.set_vel(target, push);
            }
            land(store, &mut landings, HitTarget::Mob(target), None);
            continue;
        }
        if let Some(HitTarget::Thing(thing)) = hit {
            land(store, &mut landings, HitTarget::Thing(thing), None);
            continue;
        }
        if let Some(data) = store.data_mut(key) {
            data.arrow = Some(state);
        }
    }
    landings
}

/// A wind charge burst: pushes every nearby mob away from the impact and hurts it for one.
/// Players are handled by the region through `player_hits`, because they are not stored here.
pub fn wind_burst(store: &mut EntityStore, center: Vec3) -> Vec<PlayerHit> {
    let area = AABB::new(
        center.x - WIND_CHARGE_RADIUS,
        center.y - WIND_CHARGE_RADIUS,
        center.z - WIND_CHARGE_RADIUS,
        center.x + WIND_CHARGE_RADIUS,
        center.y + WIND_CHARGE_RADIUS,
        center.z + WIND_CHARGE_RADIUS,
    );
    for key in store.query_vec(area) {
        if !mob::is_mob(store, key) {
            continue;
        }
        let Some(pos) = store.pos(key) else {
            continue;
        };
        let dx = pos.x - center.x;
        let dy = pos.y - center.y;
        let dz = pos.z - center.z;
        let length = (dx * dx + dy * dy + dz * dz).sqrt().max(1.0e-4);
        let mut vel = store.vel(key).unwrap_or_default();
        vel.x += dx / length * WIND_CHARGE_PUSH;
        vel.y += (dy / length).max(0.2) * WIND_CHARGE_PUSH;
        vel.z += dz / length * WIND_CHARGE_PUSH;
        store.set_vel(key, vel);
        if let Some(flags) = store.flags_mut(key) {
            flags.set(Flags::NEEDS_SYNC, true);
        }
        store.blame(crate::guard::Blame::of("PROJECTILE"));
        mob::hurt(store, key, WIND_CHARGE_DAMAGE, Some(center));
    }
    Vec::new()
}

/// A player an arrow hit; the region applies the damage.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerHit {
    pub kind: Kind,
    pub uuid: Uuid,
    pub damage: f32,
    pub effects: Vec<crate::effect::MobEffectInstance>,
    pub flame: bool,
    pub punch: i32,
    /// The horizontal flight direction the victim is knocked along.
    pub push: [f64; 2],
    /// The projectile's entity id.
    pub entity: i32,
    /// The shooter (`AbstractArrow.getOwner`), named in the victim's death message.
    pub owner: Option<Uuid>,
}

/// A block an arrow, trident or llama spit collided with. The region decides whether the
/// projectile breaks it (`#minecraft:impact_projectiles` and the gamerule).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlockImpact {
    pub kind: Kind,
    pub uuid: Uuid,
    pub owner: Option<Uuid>,
    pub pos: Vec3,
    pub block: [i32; 3],
    /// The projectile's speed on impact, for `SpeleothemBlock.onProjectileHit`'s `> 0.6` test.
    pub speed: f64,
}

/// A player hitting a flying fireball (`Fireball.hurtServer`): it flies along the player's look
/// direction and the player becomes its owner. Only the ghast and blaze fireballs can be
/// deflected; wither skulls and dragon fireballs are not pickable. Returns whether it applied.
pub fn deflect(store: &mut EntityStore, key: EntityKey, look: Vec3, owner: Uuid) -> bool {
    let Some(data) = store.data(key) else {
        return false;
    };
    let (Some(mut state), Some(kind)) = (data.arrow, kind_of(data)) else {
        return false;
    };
    if !matches!(kind, Kind::Fireball | Kind::SmallFireball) {
        return false;
    }
    state.owner = Some(owner);
    if let Some(data) = store.data_mut(key) {
        data.arrow = Some(state);
    }
    store.set_vel(key, look);
    true
}

fn is_mob_uuid(store: &EntityStore, uuid: Uuid) -> bool {
    store.keys().iter().any(|&key| {
        store
            .data(key)
            .is_some_and(|d| d.uuid == uuid && d.mob.is_some())
    })
}

thread_local! {
    /// Mobs a player's arrow killed on this region worker thread since last drained.
    static KILLS: std::cell::RefCell<Vec<(Uuid, &'static str)>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// What neither lives nor is a block and an arrow hit on this region worker thread since
    /// last drained.
    static THING_HITS: std::cell::RefCell<Vec<ThingHit>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// Mobs a player's projectile hurt on this region worker thread since last drained.
    static HURT: std::cell::RefCell<Vec<(Uuid, &'static str)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// An arrow that struck a vehicle or something placed; the region hurts it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThingHit {
    pub thing: EntityKey,
    pub kind: Kind,
    pub owner: Option<Uuid>,
    pub damage: f32,
    /// A burning arrow sets off a TNT minecart, the faster the stronger.
    pub burning: bool,
    pub speed_sqr: f64,
}

/// Drains the hits on vehicles and placed things recorded on the current region thread.
pub fn take_thing_hits() -> Vec<ThingHit> {
    THING_HITS.with(|cell| std::mem::take(&mut *cell.borrow_mut()))
}

/// Drains arrow-kill credits recorded on the current region thread (race-free across regions).
pub fn take_kills() -> Vec<(Uuid, &'static str)> {
    KILLS.with(|cell| std::mem::take(&mut *cell.borrow_mut()))
}

/// Drains projectile-hurt credits recorded on the current region thread (race-free across regions).
pub fn take_hurt() -> Vec<(Uuid, &'static str)> {
    HURT.with(|cell| std::mem::take(&mut *cell.borrow_mut()))
}

fn remove(store: &mut EntityStore, key: EntityKey) {
    if let Some(flags) = store.flags_mut(key) {
        flags.set(Flags::REMOVED, true);
    }
}

/// `Projectile.updateRotation`: it turns a fifth of the way towards where it flies.
fn turn(store: &mut EntityStore, key: EntityKey, vel: Vec3) {
    let Some(data) = store.data_mut(key) else {
        return;
    };
    let nearer = |from: f32, to: f64| {
        let to = to.to_degrees() as f32;
        let from = if to - from < -180.0 {
            from - 360.0
        } else if to - from >= 180.0 {
            from + 360.0
        } else {
            from
        };
        from + 0.2 * (to - from)
    };
    data.pitch = nearer(data.pitch, vel.y.atan2(vel.x.hypot(vel.z)));
    data.yaw = nearer(data.yaw, vel.x.atan2(vel.z));
    data.head_yaw = data.yaw;
}

/// Where the segment `from..to` first meets a block (`Level.clip` with the collision shapes).
pub(crate) fn block_on_path(
    blocks: &impl BlockGetter,
    from: Vec3,
    to: Vec3,
) -> Option<BlockOnPath> {
    let path = to - from;
    let hit = ferrite_math::raycast_shapes(from, path, path.length(), |at| {
        physics::shape(blocks.block_state(at.x, at.y, at.z))
            .iter()
            .map(|b| AABB::new(b[0], b[1], b[2], b[3], b[4], b[5]))
            .collect::<Vec<_>>()
    })?;
    Some(BlockOnPath {
        block: [hit.pos.x, hit.pos.y, hit.pos.z],
        face: hit.face,
        at: hit.location,
    })
}

pub(crate) struct BlockOnPath {
    pub(crate) block: [i32; 3],
    face: ferrite_math::Direction,
    pub(crate) at: Vec3,
}

/// What an arrow met on its path.
enum Struck {
    Player(Uuid),
    Mob(EntityKey, Option<crate::dragon::DragonPart>),
    /// Whatever else [`stops_projectiles`].
    Thing(EntityKey),
}

/// `ArmorStand.DATA_CLIENT_FLAGS` and its `CLIENT_FLAG_MARKER`.
const ARMOR_STAND_FLAGS: u8 = 15;
const ARMOR_STAND_MARKER: i8 = 16;

pub fn is_vehicle(data: &EntityData) -> bool {
    crate::vehicle::is_vehicle_name(ferrite_data::entity_props::get(data.kind).key)
}

/// `Entity.canBeHitByProjectile` for what is neither a mob nor a player: vehicles, everything
/// that hangs on a block and armor stands without the marker flag.
pub(crate) fn stops_projectiles(store: &EntityStore, key: EntityKey) -> bool {
    if store
        .flags(key)
        .is_none_or(|flags| flags.has(Flags::REMOVED))
    {
        return false;
    }
    store.data(key).is_some_and(|data| {
        let name = ferrite_data::entity_props::get(data.kind).key;
        match name {
            "minecraft:painting"
            | "minecraft:item_frame"
            | "minecraft:glow_item_frame"
            | "minecraft:leash_knot" => true,
            "minecraft:armor_stand" => !matches!(
                data.metadata.get(ARMOR_STAND_FLAGS),
                Some(MetaValue::Byte(flags)) if flags & ARMOR_STAND_MARKER != 0
            ),
            _ => crate::vehicle::is_vehicle_name(name),
        }
    })
}

/// `Math.signum`: zero stays zero.
fn signum(value: f64) -> f64 {
    if value == 0.0 { 0.0 } else { value.signum() }
}

/// Advances every arrow one tick: gravity, drag, block collision and entity/player hits.
///
/// Mobs in `store` are hurt directly (vanilla `AbstractArrow.onHitEntity`), players are
/// returned for the region to damage. An arrow that hits anything is removed.
pub fn tick_arrows(
    store: &mut EntityStore,
    blocks: &impl BlockGetter,
    players: &[(Uuid, AABB)],
) -> Vec<PlayerHit> {
    tick_arrows_with_parts(store, blocks, players, &[])
}

/// [`tick_arrows`] with the eight vanilla dragon sub-hitboxes. Arrows only hit a dragon on one of
/// these parts, and non-head parts reduce the damage exactly like `EnderDragon.hurt`.
pub fn tick_arrows_with_parts(
    store: &mut EntityStore,
    blocks: &impl BlockGetter,
    players: &[(Uuid, AABB)],
    parts: &[(EntityKey, Vec<(crate::dragon::DragonPart, AABB)>)],
) -> Vec<PlayerHit> {
    tick_arrows_with_parts_and_blocks(store, blocks, players, parts).0
}

/// [`tick_arrows_with_parts`], also reporting every block an arrow struck so the region can run
/// vanilla `BlockState.onProjectileHit` (chorus flowers, decorated pots, pointed dripstone).
pub fn tick_arrows_with_parts_and_blocks(
    store: &mut EntityStore,
    blocks: &impl BlockGetter,
    players: &[(Uuid, AABB)],
    parts: &[(EntityKey, Vec<(crate::dragon::DragonPart, AABB)>)],
) -> (Vec<PlayerHit>, Vec<BlockImpact>) {
    tick_arrows_with_parts_blocks_and_anger(store, blocks, players, parts, false)
}

/// [`tick_arrows_with_parts_and_blocks`] with the `universal_anger` game rule for mob
/// retaliation: an angered neutral mob may turn on the nearest player instead of the shooter.
pub fn tick_arrows_with_parts_blocks_and_anger(
    store: &mut EntityStore,
    blocks: &impl BlockGetter,
    players: &[(Uuid, AABB)],
    parts: &[(EntityKey, Vec<(crate::dragon::DragonPart, AABB)>)],
    universal_anger: bool,
) -> (Vec<PlayerHit>, Vec<BlockImpact>) {
    if !store.has_arrows() {
        return (Vec::new(), Vec::new());
    }
    let player_centers: Vec<(Uuid, Vec3)> = players
        .iter()
        .map(|(uuid, aabb)| {
            (
                *uuid,
                Vec3::new(
                    (aabb.min.x + aabb.max.x) * 0.5,
                    (aabb.min.y + aabb.max.y) * 0.5,
                    (aabb.min.z + aabb.max.z) * 0.5,
                ),
            )
        })
        .collect();
    let keys = store.keys().to_vec();
    let mut hits = Vec::new();
    let mut block_hits = Vec::new();
    for key in keys {
        let Some(data) = store.data(key) else {
            continue;
        };
        let Some(kind) = kind_of(data) else {
            continue;
        };
        if !matches!(
            kind,
            Kind::Arrow | Kind::SpectralArrow | Kind::Trident | Kind::LlamaSpit
        ) {
            continue;
        }
        let data_uuid = data.uuid;
        let Some(mut arrow) = data.arrow else {
            continue;
        };
        if store
            .flags(key)
            .is_some_and(|flags| flags.has(Flags::REMOVED))
        {
            continue;
        }
        if arrow.trident.returning {
            // `ThrownTrident.tick` set its course; nothing stops it on the way.
            let drag = |vel: Vec3| Vec3::new(vel.x * DRAG, vel.y * DRAG, vel.z * DRAG);
            let vel = store.vel(key).unwrap_or_default();
            let at = store.pos(key).unwrap_or_default();
            store.set_pos(key, at + vel);
            store.set_vel(key, drag(vel));
            continue;
        }
        if arrow.stuck {
            // `AbstractArrow.startFalling`: the block it stuck in is gone.
            let at = store.pos(key).unwrap_or_default();
            let point = AABB::new(at.x, at.y, at.z, at.x, at.y, at.z).inflate(0.06, 0.06, 0.06);
            if physics::no_collision(blocks, point) {
                if let Some(flags) = store.flags_mut(key) {
                    flags.set(Flags::NO_PHYSICS, false);
                }
                if let Some(data) = store.data_mut(key) {
                    data.arrow = Some(ArrowState {
                        stuck: false,
                        // It was shot already.
                        age: 1,
                        in_ground: 0,
                        ..arrow
                    });
                    if kind != Kind::LlamaSpit {
                        data.metadata.set(
                            crate::metadata::arrow::IN_GROUND,
                            ferrite_protocol::packets::play::MetaValue::Boolean(false),
                        );
                    }
                }
                continue;
            }
            // A landed arrow no longer moves, but still ages out like vanilla, except for a
            // loyal trident that somebody may pick up.
            arrow.in_ground = arrow.in_ground.saturating_add(1);
            if kind == Kind::Trident && arrow.in_ground > 4 {
                arrow.trident.dealt_damage = true;
            }
            if arrow.trident.loyalty == 0 || arrow.pickup != Pickup::Allowed {
                arrow.age += 1;
            }
            if arrow.age > LIFETIME {
                remove(store, key);
            } else if let Some(data) = store.data_mut(key) {
                data.arrow = Some(arrow);
                // `Arrow.tick`: a potion on the tip evaporates after half a minute in the ground.
                if arrow.age >= EXPOSED_POTION_DECAY_TICKS
                    && data.kind == arrow_type()
                    && data.thrown_potion.as_ref().is_some_and(|stack| {
                        stack
                            .effective_component(ferrite_item::component_ids::POTION_CONTENTS)
                            .is_some()
                    })
                {
                    data.thrown_potion = ferrite_item::ItemStack::from_name("minecraft:arrow");
                    data.metadata
                        .set(crate::metadata::arrow::EFFECT_COLOR, MetaValue::Int(-1));
                }
            }
            continue;
        }
        let shot = arrow.age == 0;
        if shot && kind == Kind::LlamaSpit {
            post_shot(store, key, arrow.owner);
        }
        arrow.age += 1;
        if arrow.age > LIFETIME && (arrow.trident.loyalty == 0 || arrow.pickup != Pickup::Allowed) {
            remove(store, key);
            continue;
        }
        let in_water = store
            .bbox(key)
            .is_some_and(|area| physics::fluid_height(blocks, area, false) > 0.0);
        // Vanilla `AbstractArrow`: water extinguishes flame arrows and applies 0.6x drag
        // (tridents keep 0.99x inertia underwater).
        if in_water && kind == Kind::LlamaSpit {
            remove(store, key);
            continue;
        }
        if in_water && arrow.flame {
            arrow.flame = false;
            if let Some(data) = store.data_mut(key) {
                data.arrow = Some(arrow);
            }
        }
        // `AbstractArrow.tick`: water slows the arrow before it moves and air after, and gravity
        // only shows from the next tick on.
        let scale = |vel: Vec3, drag: f64| Vec3::new(vel.x * drag, vel.y * drag, vel.z * drag);
        let mut vel = store.vel(key).unwrap_or_default();
        if in_water {
            vel = scale(
                vel,
                if kind == Kind::Trident {
                    DRAG
                } else {
                    f64::from(0.6_f32)
                },
            );
        }
        store.set_vel(key, vel);
        turn(store, key, vel);
        // `AbstractArrow.stepMoveAndHit`: the path of this tick is a line; the nearest thing on it
        // is hit, however fast the arrow flies.
        let from = store.pos(key).unwrap_or_default();
        let to = from + vel;
        let wall = block_on_path(blocks, from, to);
        let end = wall.as_ref().map_or(to, |wall| wall.at);
        // `ProjectileUtil.computeMargin`: targets grow while the arrow flies.
        let margin = ((f64::from(arrow.age) - 2.0) / 20.0).clamp(0.0, 0.3);
        let struck = |target: AABB| {
            let target = target.inflate(margin, margin, margin);
            if target.contains(from) {
                return Some(0.0);
            }
            target
                .clip(from, end)
                .map(|hit| (hit.location - from).length())
        };
        // `AbstractArrow.onHitEntity` ignores only its shooter, and only during the first
        // [`OWNER_GRACE`] ticks.
        let owner_grace = arrow.age <= OWNER_GRACE;
        let nearest = |a: &(f64, Struck), b: &(f64, Struck)| a.0.total_cmp(&b.0);
        let player = players
            .iter()
            .filter(|(uuid, _)| !(owner_grace && arrow.owner == Some(*uuid)))
            .filter_map(|(uuid, box_)| Some((struck(*box_)?, Struck::Player(*uuid))));
        let part = parts.iter().flat_map(|(target, boxes)| {
            boxes.iter().filter_map(|(part, part_box)| {
                Some((struck(*part_box)?, Struck::Mob(*target, Some(*part))))
            })
        });
        let area = AABB::new(from.x, from.y, from.z, from.x, from.y, from.z)
            .union(AABB::new(end.x, end.y, end.z, end.x, end.y, end.z))
            .inflate(1.0, 1.0, 1.0);
        let near = store.query_vec(area);
        let mobs = near
            .iter()
            .copied()
            .filter(|other| {
                *other != key
                    && mob::is_mob(store, *other)
                    && !parts.iter().any(|(target, _)| target == other)
                    && !(owner_grace
                        && store
                            .data(*other)
                            .is_some_and(|d| arrow.owner == Some(d.uuid)))
            })
            .filter_map(|other| Some((struck(store.bbox(other)?)?, Struck::Mob(other, None))));
        let things = near
            .iter()
            .copied()
            .filter(|&other| stops_projectiles(store, other))
            // The archer's own boat does not catch the arrow that leaves it.
            .filter(|&other| !owner_grace || store.data(other).is_none_or(|data| !is_vehicle(data)))
            .filter_map(|other| Some((struck(store.bbox(other)?)?, Struck::Thing(other))));
        let struck = player.chain(part).chain(mobs).chain(things).min_by(nearest);
        // `ThrownTrident.findHitEntity`.
        let struck = struck.filter(|_| !arrow.trident.dealt_damage);
        let allows = |what: Meets| {
            store.allows(Question::Strikes {
                projectile: key,
                what,
            })
        };
        let struck = struck.filter(|(_, struck)| {
            allows(match struck {
                Struck::Player(uuid) => Meets::Player(*uuid),
                Struck::Mob(target, _) | Struck::Thing(target) => Meets::Entity(*target),
            })
        });
        let wall = wall.filter(|wall| {
            let [x, y, z] = wall.block;
            struck.is_some()
                || blocks.block_state(x, y, z).is_none()
                || allows(Meets::Block(wall.block, Some(wall.face)))
        });
        let end = wall.as_ref().map_or(to, |wall| wall.at);
        if shot && kind != Kind::LlamaSpit {
            // `AbstractArrow.tick` tells of the shot once the arrow has moved.
            let at = match &struck {
                Some((distance, _)) => from + vel.normalize() * *distance,
                None => end,
            };
            post(
                Event::ProjectileShoot,
                at,
                arrow.owner.map(Source::new),
                None,
            );
        }
        if let (None, Some(BlockOnPath { block, at, .. })) = (&struck, wall) {
            // `AbstractArrow.onHitBlock` backs out of the block a little.
            let pos = Vec3::new(
                at.x - signum(vel.x) * 0.05,
                at.y - signum(vel.y) * 0.05,
                at.z - signum(vel.z) * 0.05,
            );
            store.set_pos(key, pos);
            if kind == Kind::LlamaSpit {
                // `LlamaSpit.onHitBlock`
                remove(store, key);
                continue;
            }
            post_block(
                Event::ProjectileLand,
                block,
                store.data(key).map(Source::of),
                blocks.block_state(block[0], block[1], block[2]),
            );
            block_hits.push(BlockImpact {
                kind,
                uuid: data_uuid,
                owner: arrow.owner,
                pos,
                block,
                speed: vel.length(),
            });
            store.set_vel(key, Vec3::ZERO);
            if let Some(flags) = store.flags_mut(key) {
                flags.set(Flags::NO_PHYSICS, true);
            }
            if let Some(data) = store.data_mut(key) {
                if matches!(
                    kind_of(data),
                    Some(Kind::Arrow | Kind::SpectralArrow | Kind::Trident)
                ) {
                    data.metadata.set(
                        crate::metadata::arrow::IN_GROUND,
                        ferrite_protocol::packets::play::MetaValue::Boolean(true),
                    );
                }
                data.arrow = Some(ArrowState {
                    stuck: true,
                    ..arrow
                });
            }
            continue;
        }
        let mut next = if in_water { vel } else { scale(vel, DRAG) };
        let gravity = if kind == Kind::LlamaSpit {
            LLAMA_SPIT_GRAVITY
        } else {
            GRAVITY
        };
        next.y -= store.gravity(key, gravity);
        store.set_vel(key, next);
        store.set_pos(
            key,
            struck
                .as_ref()
                .map_or(end, |(distance, _)| from + vel.normalize() * *distance),
        );
        let hit_damage = arrow.hit_damage(vel.length(), store.data(key).map_or(0, |data| data.id));
        // `Arrow.doPostHurtEffects`: the effects a mob's or a tipped arrow carries.
        let hit_effects = if struck.is_some() {
            let tipped = store
                .data(key)
                .and_then(|data| data.thrown_potion.as_ref())
                .map(tipped_effects)
                .unwrap_or_default();
            arrow.effect.into_iter().chain(tipped).collect()
        } else {
            Vec::new()
        };
        if struck.is_some() {
            post_from(Event::ProjectileLand, store, key, None);
        }
        if let Some((_, Struck::Player(uuid))) = &struck {
            hits.push(PlayerHit {
                kind,
                uuid: *uuid,
                damage: hit_damage,
                effects: hit_effects,
                flame: arrow.flame,
                punch: arrow.punch,
                push: [vel.x, vel.z],
                entity: store.data(key).map_or(0, |data| data.id),
                owner: arrow.owner,
            });
            if kind == Kind::Trident {
                bounce_trident(store, key, vel, arrow);
            } else {
                remove(store, key);
            }
            continue;
        }
        if let Some((_, Struck::Thing(thing))) = struck {
            let hit = ThingHit {
                thing,
                kind,
                owner: arrow.owner,
                damage: hit_damage,
                burning: arrow.flame,
                speed_sqr: vel.length_sqr(),
            };
            THING_HITS.with(|cell| cell.borrow_mut().push(hit));
            if kind == Kind::Trident {
                bounce_trident(store, key, vel, arrow);
            } else {
                remove(store, key);
            }
            continue;
        }
        if let Some((_, Struck::Mob(target, part))) = struck {
            // `minecraft:impaling`: 2.5 a level against what lives in water.
            let hit_damage = if arrow.trident.impaling > 0
                && store.data(target).is_some_and(|data| {
                    ferrite_data::tags::contains(
                        "entity_type",
                        "sensitive_to_impaling",
                        ferrite_data::entity_props::get(data.kind).key,
                    )
                }) {
                hit_damage + 2.5 * f32::from(arrow.trident.impaling)
            } else {
                hit_damage
            };
            let damage = part.map_or(hit_damage, |part| {
                crate::dragon::damage_on_part(part, hit_damage)
            });
            // Vanilla `WitherBoss.isPowered()` (immune to arrows at <= 50% HP) and `Breeze`
            // projectile deflection (reverses arrow velocity without taking damage).
            let breeze_deflect =
                mob::state(store, target).is_some_and(|s| s.kind == crate::mob::MobKind::Breeze);
            if breeze_deflect {
                if let Some(vel) = store.vel(key) {
                    store.set_vel(key, Vec3::new(-vel.x, -vel.y.min(-0.1), -vel.z));
                }
                continue;
            }
            let wither_armored = mob::state(store, target).is_some_and(|s| {
                s.kind == crate::mob::MobKind::Wither && s.health <= s.kind.max_health() * 0.5
            });
            let hurt = if wither_armored {
                Some(mob::Hurt::Immune)
            } else {
                store.blame(crate::guard::Blame {
                    cause: "PROJECTILE",
                    by: arrow.owner,
                    direct: store.data(key).map(|data| data.uuid),
                });
                mob::hurt(store, target, damage, None)
            };
            if hurt.is_some_and(|h| !matches!(h, mob::Hurt::Immune)) {
                // `DamageSource.getEntity` is the shooter and `getDirectEntity` the projectile;
                // `entities/creeper` reads the shooter's type (`#minecraft:skeletons`).
                let projectile = store.data(key).and_then(kind_of);
                let attacker = arrow.owner.map(|owner| {
                    mob::kind_of_uuid(store, owner).map_or("player", |kind| {
                        let name = kind.name();
                        name.strip_prefix("minecraft:").unwrap_or(name)
                    })
                });
                mob::record_damage(
                    store,
                    target,
                    mob::LastDamage {
                        damage_type: if projectile == Some(Kind::Trident) {
                            "minecraft:trident"
                        } else {
                            "minecraft:arrow"
                        },
                        attacker,
                        direct: projectile.map(Kind::entity_name),
                    },
                );
            }
            if arrow.pierce_level == 0
                && hurt.is_some_and(|h| !matches!(h, mob::Hurt::Immune))
                && matches!(kind, Kind::Arrow | Kind::SpectralArrow)
                && let Some(data) = store.data_mut(target)
            {
                // `LivingEntity.setArrowCount`: the arrow stays in the body.
                use crate::metadata::living::ARROW_COUNT;
                if let Some(MetaValue::Int(count)) = data.metadata.get(ARROW_COUNT).cloned() {
                    data.metadata.set(ARROW_COUNT, MetaValue::Int(count + 1));
                }
            }
            if store.data(key).and_then(kind_of) == Some(Kind::SpectralArrow) {
                mob::add_effect(
                    store,
                    target,
                    crate::effect::MobEffectInstance::new(23, SPECTRAL_GLOW_TICKS, 0),
                );
            }
            if hurt.is_some_and(|h| !matches!(h, mob::Hurt::Immune)) {
                for effect in hit_effects {
                    if effect.kind().is_instant() {
                        mob::apply_instant_scaled(store, target, effect, 1.0);
                    } else {
                        mob::add_effect(store, target, effect);
                    }
                }
            }
            if hurt.is_some_and(|h| !matches!(h, mob::Hurt::Immune)) {
                if arrow.flame
                    && mob::state(store, target).is_some_and(|s| !s.kind.is_fire_immune())
                {
                    mob::ignite(store, target, 100);
                }
                if arrow.punch > 0 {
                    let horiz = (vel.x * vel.x + vel.z * vel.z).sqrt();
                    if horiz > 1.0e-4 {
                        let scale = 0.6 * f64::from(arrow.punch) / horiz;
                        let mut push = store.vel(target).unwrap_or_default();
                        push.x += vel.x * scale;
                        push.z += vel.z * scale;
                        push.y = push.y.max(0.1);
                        store.set_vel(target, push);
                    }
                }
            }
            if arrow.channeling
                && let Some(at) = store.pos(target)
            {
                CHANNELED
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push((at, arrow.owner));
            }
            if let Some(owner) = arrow.owner
                && !is_mob_uuid(store, owner)
            {
                if hurt.is_some_and(|h| !matches!(h, mob::Hurt::Immune))
                    && let Some(kind) = store.data(key).and_then(kind_of)
                {
                    HURT.with(|cell| cell.borrow_mut().push((owner, kind.entity_name())));
                }
                mob::credit(store, target, owner);
                mob::retaliate_with(store, target, owner, universal_anger, &player_centers);
                if matches!(hurt, Some(mob::Hurt::Died))
                    && let Some(state) = mob::state(store, target)
                {
                    KILLS.with(|cell| cell.borrow_mut().push((owner, state.kind.name())));
                }
            }
            if arrow.pierce_level > 0 {
                arrow.pierce_level -= 1;
                if let Some(data) = store.data_mut(key) {
                    data.arrow = Some(arrow);
                }
                // It flies on behind its victim.
                store.set_pos(key, end);
                continue;
            }
            if kind == Kind::Trident {
                bounce_trident(store, key, vel, arrow);
            } else {
                remove(store, key);
            }
            continue;
        }
        if let Some(data) = store.data_mut(key) {
            data.arrow = Some(arrow);
        }
    }
    (hits, block_hits)
}

/// `AbstractArrow.getPickupItem`: the item it was shot from, or the plain item of its type.
pub fn pickup_stack(data: &EntityData) -> Option<ferrite_item::ItemStack> {
    data.thrown_potion.clone().or_else(|| {
        let name = match kind_of(data)? {
            Kind::Arrow => "minecraft:arrow",
            Kind::SpectralArrow => "minecraft:spectral_arrow",
            Kind::Trident => "minecraft:trident",
            _ => return None,
        };
        ferrite_item::ItemStack::from_name(name)
    })
}

/// Picks up landed arrows a player touches (vanilla `AbstractArrow.playerTouch`). A tipped arrow
/// keeps its custom potion effect as `minecraft:potion_contents`; a spectral arrow is recovered
/// as a spectral arrow.
pub fn pick_up_arrows(
    store: &mut EntityStore,
    picker: &mut crate::item::Picker<'_>,
    sink: &mut crate::tracker::Sink<'_>,
) -> bool {
    let area = picker.area();
    let mut changed = false;
    for key in store.query_vec(area) {
        let Some(data) = store.data(key) else {
            continue;
        };
        let Some(arrow) = data.arrow else {
            continue;
        };
        if !(arrow.stuck || arrow.trident.returning) || data.mob.is_some() {
            continue;
        }
        let Some(kind) = kind_of(data) else {
            continue;
        };
        if !matches!(kind, Kind::Arrow | Kind::SpectralArrow | Kind::Trident) {
            continue;
        }
        // `ThrownTrident.playerTouch`: a trident waits for whoever threw it.
        if kind == Kind::Trident && arrow.owner.is_some_and(|owner| owner != picker.uuid) {
            continue;
        }
        // `AbstractArrow.tryPickup`.
        let free = arrow.pickup == Pickup::CreativeOnly;
        if arrow.pickup == Pickup::Disallowed || free && !picker.infinite {
            continue;
        }
        let Some(mut stack) = pickup_stack(data) else {
            continue;
        };
        if let Some(effect) = arrow.effect {
            let effect_kind = crate::effect::Effect::from_id(effect.effect);
            let Some(component) = ferrite_item::component_id("minecraft:potion_contents") else {
                continue;
            };
            stack.components.insert(
                component,
                ferrite_item::Component::PotionContents(ferrite_item::PotionContents {
                    potion: None,
                    custom_color: None,
                    custom_effects: vec![ferrite_item::PotionEffect {
                        effect: format!("minecraft:{}", effect_kind.name()),
                        amplifier: effect.amplifier,
                        duration: effect.duration,
                        ambient: effect.ambient,
                        visible: effect.visible,
                        show_icon: effect.show_icon,
                    }],
                    custom_name: None,
                }),
            );
        }
        if !store.allows(Question::Collects {
            arrow: key,
            by: picker.uuid,
            stack: &stack,
        }) {
            continue;
        }
        let Some(data) = store.data(key) else {
            continue;
        };
        let mut full = stack;
        if !free && !picker.inventory.add(&mut full, picker.infinite) {
            continue;
        }
        changed = true;
        crate::tracker::broadcast(
            store,
            key,
            &ferrite_protocol::packets::play::TakeItemEntity {
                item: ferrite_protocol::VarInt(data.id),
                collector: ferrite_protocol::VarInt(picker.entity_id),
                amount: ferrite_protocol::VarInt(1),
            },
            sink,
        );
        store.flags_mut(key).unwrap().set(Flags::REMOVED, true);
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mob::{MobKind, new_mob};
    use crate::physics::tests::TestWorld;
    use ferrite_inventory::PlayerInventory;

    fn spawn_arrow(store: &mut EntityStore, pos: Vec3, vel: Vec3) -> EntityKey {
        store.insert(new_arrow(pos, vel, 4.0, None, &mut Rng::new(1)))
    }

    fn spawn_arrow_from(store: &mut EntityStore, pos: Vec3, vel: Vec3, owner: Uuid) -> EntityKey {
        store.insert(new_arrow(pos, vel, 4.0, Some(owner), &mut Rng::new(1)))
    }

    #[test]
    fn kind_table_matches_every_projectile_entity_type() {
        for kind in Kind::ALL {
            let mut data =
                EntityData::new(allocate_id(), random_uuid(), kind.entity_type(), 0.25, 0.25);
            assert_eq!(kind_of(&data), Some(kind));
            data.kind = ferrite_data::entity_props::by_name("cow").unwrap().id;
            assert_eq!(kind_of(&data), None);
        }
    }

    #[test]
    fn a_block_collision_reports_the_block_for_on_projectile_hit() {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        let key = spawn_arrow(
            &mut store,
            Vec3::new(0.5, 65.0, 0.5),
            Vec3::new(0.0, -1.0, 0.0),
        );
        let mut impacts = Vec::new();
        for _ in 0..20 {
            let (_, hit) = tick_arrows_with_parts_and_blocks(&mut store, &world, &[], &[]);
            impacts.extend(hit);
        }
        assert_eq!(impacts.len(), 1, "the arrow reports its one collision");
        assert_eq!(impacts[0].block, [0, 63, 0]);
        assert_eq!(impacts[0].kind, Kind::Arrow);
        assert_eq!(impacts[0].uuid, store.data(key).unwrap().uuid);
    }

    /// A full-draw arrow covers three blocks in a tick: it hits what stands between its two
    /// positions, not only what it ends in.
    #[test]
    fn a_fast_arrow_does_not_pass_through_its_target() {
        let world = TestWorld::flat(64);
        for start in [0.0, 0.7, 1.4, 2.1] {
            let mut store = EntityStore::default();
            let cow = store.insert(new_mob(
                MobKind::Cow,
                Vec3::new(0.5, 64.0, 10.0),
                &mut Rng::new(2),
            ));
            spawn_arrow(
                &mut store,
                Vec3::new(0.5, 65.0, start),
                Vec3::new(0.0, 0.0, 3.0),
            );
            for _ in 0..5 {
                tick_arrows(&mut store, &world, &[]);
            }
            let health = mob::state(&store, cow).unwrap().health;
            assert!(health < 10.0, "missed from {start}");
        }
        // A wall in front of the target stops it.
        let mut store = EntityStore::default();
        let key = spawn_arrow(
            &mut store,
            Vec3::new(0.5, 65.0, 0.5),
            Vec3::new(0.0, -3.0, 0.0),
        );
        tick_arrows(&mut store, &world, &[]);
        let landed = store.pos(key).unwrap();
        assert!((landed.y - 64.05).abs() < 1.0e-6, "{landed:?}");
    }

    #[test]
    fn an_arrow_falls_when_its_block_is_gone() {
        let mut store = EntityStore::default();
        let key = spawn_arrow(
            &mut store,
            Vec3::new(0.5, 65.0, 0.5),
            Vec3::new(0.0, -1.5, 0.0),
        );
        tick_arrows(&mut store, &TestWorld::flat(64), &[]);
        assert!(store.data(key).unwrap().arrow.unwrap().stuck);
        for _ in 0..40 {
            tick_arrows(&mut store, &TestWorld::flat(60), &[]);
        }
        assert!(store.data(key).unwrap().arrow.unwrap().stuck);
        assert!(store.pos(key).unwrap().y < 60.2);
    }

    /// Drops an arrow made by `arrow` onto the floor and lets a player stand on it.
    fn picked_up(
        arrow: impl Fn(Vec3, Vec3, &mut Rng) -> EntityRecord,
        infinite: bool,
    ) -> Option<ferrite_item::ItemStack> {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        let mut rng = Rng::new(3);
        let key = store.insert(arrow(
            Vec3::new(0.5, 65.0, 0.5),
            Vec3::new(0.0, -1.0, 0.0),
            &mut rng,
        ));
        for _ in 0..40 {
            tick_arrows(&mut store, &world, &[]);
        }
        assert!(
            store.data(key).unwrap().arrow.unwrap().stuck,
            "the arrow is resting in the block"
        );
        let mut inventory = PlayerInventory::new();
        let mut sink = |_: crate::tracker::ViewerKey, _: &[u8]| ();
        let mut picker = crate::item::Picker {
            uuid: Uuid::from_u128(2),
            entity_id: 9,
            pos: Vec3::new(0.5, 64.0, 0.5),
            inventory: &mut inventory,
            infinite,
        };
        let taken = pick_up_arrows(&mut store, &mut picker, &mut sink);
        assert_eq!(taken, store.flags(key).unwrap().has(Flags::REMOVED));
        taken.then(|| inventory.get(0).clone())
    }

    #[test]
    fn a_stuck_arrow_is_picked_up_as_the_item_it_was() {
        for name in ["minecraft:arrow", "minecraft:spectral_arrow"] {
            let stack = ferrite_item::ItemStack::from_name(name).unwrap();
            let shot = |pos, vel, rng: &mut Rng| new_arrow_of(&stack, pos, vel, 2.0, None, rng);
            assert_eq!(picked_up(shot, false).as_ref(), Some(&stack));
        }
        let mut tipped = ferrite_item::ItemStack::from_name("minecraft:tipped_arrow").unwrap();
        tipped.components.insert(
            ferrite_item::component_ids::POTION_CONTENTS,
            ferrite_item::Component::PotionContents(ferrite_item::PotionContents {
                potion: Some("minecraft:poison".into()),
                ..Default::default()
            }),
        );
        let shot = |pos, vel, rng: &mut Rng| new_arrow_of(&tipped, pos, vel, 2.0, None, rng);
        assert_eq!(picked_up(shot, false).as_ref(), Some(&tipped));
    }

    /// `AbstractArrow.Pickup`: a skeleton's arrow is nobody's, and one from an infinity bow only
    /// disappears for creative players.
    #[test]
    fn free_and_mob_arrows_give_no_item() {
        let mob = |pos, vel, rng: &mut Rng| new_arrow(pos, vel, 4.0, None, rng);
        assert_eq!(picked_up(mob, false), None);
        let mut free = ferrite_item::ItemStack::from_name("minecraft:arrow").unwrap();
        free.components.insert(
            ferrite_item::component_ids::INTANGIBLE_PROJECTILE,
            ferrite_item::Component::Opaque(ferrite_nbt::Tag::Compound(Default::default())),
        );
        let shot = |pos, vel, rng: &mut Rng| new_arrow_of(&free, pos, vel, 2.0, None, rng);
        assert_eq!(picked_up(shot, false), None);
        assert!(picked_up(shot, true).is_some_and(|stack| stack.is_empty()));
    }

    /// `/summon arrow ~ ~ ~ {pickup:1b}`: the plain item of the type.
    #[test]
    fn an_allowed_arrow_without_an_item_gives_the_item_of_its_type() {
        let allowed = |mut record: EntityRecord| {
            record.data.arrow.as_mut().unwrap().pickup = Pickup::Allowed;
            record
        };
        let arrow = |pos, vel, rng: &mut Rng| allowed(new_arrow(pos, vel, 2.0, None, rng));
        assert_eq!(
            picked_up(arrow, false).unwrap().name(),
            Some("minecraft:arrow")
        );
        let spectral =
            |pos, vel, rng: &mut Rng| allowed(new_spectral_arrow(pos, vel, 2.0, None, rng));
        assert_eq!(
            picked_up(spectral, false).unwrap().name(),
            Some("minecraft:spectral_arrow")
        );
        let trident = |pos, vel, _: &mut Rng| allowed(new_trident(pos, vel, None));
        assert_eq!(
            picked_up(trident, false).unwrap().name(),
            Some("minecraft:trident")
        );
        let other = Uuid::from_u128(77);
        let theirs = |pos, vel, _: &mut Rng| allowed(new_trident(pos, vel, Some(other)));
        assert_eq!(picked_up(theirs, false), None);
    }

    #[test]
    fn an_experience_bottle_arcs_faster_and_lands() {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        let bottle = store.insert(new_thrown(
            Kind::ExperienceBottle,
            Vec3::new(0.5, 70.0, 0.5),
            Vec3::new(0.0, 0.0, 1.0),
            None,
        ));
        tick_thrown(&mut store, &world, &[]);
        let vel = store.vel(bottle).unwrap();
        assert!((vel.y + EXPERIENCE_BOTTLE_GRAVITY * DRAG).abs() < 1.0e-9);
        store.set_vel(bottle, Vec3::new(0.0, -8.0, 0.0));
        let landed = tick_thrown(&mut store, &world, &[]);
        assert_eq!(landed[0].kind, Kind::ExperienceBottle);
        assert!(store.flags(bottle).unwrap().has(Flags::REMOVED));
    }

    #[test]
    fn a_splash_potion_arcs_with_potion_gravity_and_reports_its_uuid_on_landing() {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        let potion = store.insert(new_thrown(
            Kind::SplashPotion,
            Vec3::new(0.5, 70.0, 0.5),
            Vec3::new(0.0, 0.0, 0.5),
            Some(Uuid::from_u128(4)),
        ));
        let uuid = store.data(potion).unwrap().uuid;
        assert_eq!(
            Kind::thrown_from_name("minecraft:splash_potion"),
            Some(Kind::SplashPotion)
        );
        assert_eq!(
            kind_of(store.data(potion).unwrap()),
            Some(Kind::SplashPotion)
        );
        tick_thrown(&mut store, &world, &[]);
        let vel = store.vel(potion).unwrap();
        assert!((vel.y + POTION_GRAVITY * DRAG).abs() < 1.0e-9);
        store.set_vel(potion, Vec3::new(0.0, -8.0, 0.0));
        let landed = tick_thrown(&mut store, &world, &[]);
        assert_eq!(landed.len(), 1);
        assert_eq!((landed[0].kind, landed[0].uuid), (Kind::SplashPotion, uuid));
        assert_eq!(landed[0].owner, Some(Uuid::from_u128(4)));
    }

    #[test]
    fn a_lingering_potion_flies_like_a_splash_potion_and_reports_its_kind() {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        let potion = store.insert(new_thrown(
            Kind::LingeringPotion,
            Vec3::new(0.5, 70.0, 0.5),
            Vec3::new(0.0, 0.0, 0.5),
            Some(Uuid::from_u128(5)),
        ));
        let uuid = store.data(potion).unwrap().uuid;
        assert_eq!(
            Kind::thrown_from_name("minecraft:lingering_potion"),
            Some(Kind::LingeringPotion)
        );
        assert_eq!(
            kind_of(store.data(potion).unwrap()),
            Some(Kind::LingeringPotion)
        );
        assert!(Kind::LingeringPotion.is_potion() && Kind::SplashPotion.is_potion());
        assert!(!Kind::Snowball.is_potion());
        tick_thrown(&mut store, &world, &[]);
        let vel = store.vel(potion).unwrap();
        assert!((vel.y + POTION_GRAVITY * DRAG).abs() < 1.0e-9);
        store.set_vel(potion, Vec3::new(0.0, -8.0, 0.0));
        let landed = tick_thrown(&mut store, &world, &[]);
        assert_eq!(landed.len(), 1);
        assert_eq!(
            (landed[0].kind, landed[0].uuid),
            (Kind::LingeringPotion, uuid)
        );
    }

    #[test]
    fn a_brown_egg_shows_itself_and_reports_its_variant_where_it_lands() {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        assert_eq!(
            Kind::thrown_from_name("minecraft:brown_egg"),
            Some(Kind::Egg)
        );
        let mut record = new_thrown(
            Kind::Egg,
            Vec3::new(0.5, 66.0, 0.5),
            Vec3::new(0.0, -8.0, 0.0),
            None,
        );
        set_egg_variant(&mut record, egg_variant_of("minecraft:brown_egg"));
        store.insert(record);
        let landed = tick_thrown(&mut store, &world, &[]);
        assert_eq!(landed.len(), 1);
        assert_eq!(landed[0].egg_variant, Some(2));
    }

    #[test]
    fn a_wind_charge_flies_level_and_expires_after_its_lifetime() {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        let charge = store.insert(new_thrown(
            Kind::WindCharge,
            Vec3::new(0.5, 70.0, 0.5),
            Vec3::new(0.0, 0.0, 1.0),
            None,
        ));
        tick_thrown(&mut store, &world, &[]);
        assert_eq!(store.vel(charge).unwrap().y, 0.0, "no gravity");
        let age = store.data_mut(charge).unwrap().arrow.as_mut().unwrap();
        age.age = WIND_CHARGE_LIFETIME;
        tick_thrown(&mut store, &world, &[]);
        assert!(
            store.flags(charge).unwrap().has(Flags::REMOVED),
            "a wind charge expires after 100 ticks"
        );
    }

    #[test]
    fn a_spectral_arrow_makes_the_mob_it_hits_glow() {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        let cow = store.insert(new_mob(
            MobKind::Cow,
            Vec3::new(0.5, 64.0, 3.5),
            &mut Rng::new(2),
        ));
        let arrow = store.insert(new_spectral_arrow(
            Vec3::new(0.5, 64.5, 0.5),
            Vec3::new(0.0, 0.0, 1.5),
            2.0,
            None,
            &mut Rng::new(1),
        ));
        assert_eq!(
            kind_of(store.data(arrow).unwrap()),
            Some(Kind::SpectralArrow)
        );
        for _ in 0..6 {
            tick_arrows(&mut store, &world, &[]);
        }
        assert!(
            store
                .data(cow)
                .unwrap()
                .effects
                .get(crate::effect::Effect::Glowing)
                .is_some()
        );
    }

    /// Vanilla `Arrow.onHitEntity` hurts with the `arrow` damage type, `getEntity` the shooter and
    /// `getDirectEntity` the arrow; `entities/creeper` reads the shooter's type.
    #[test]
    fn a_mob_hit_by_a_skeleton_arrow_records_the_shooter_and_the_arrow() {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        let mut rng = Rng::new(2);
        let creeper = store.insert(new_mob(
            MobKind::Creeper,
            Vec3::new(0.5, 64.0, 3.5),
            &mut rng,
        ));
        let skeleton = store.insert(new_mob(
            MobKind::Skeleton,
            Vec3::new(0.5, 64.0, -9.0),
            &mut rng,
        ));
        let owner = store.data(skeleton).unwrap().uuid;
        spawn_arrow_from(
            &mut store,
            Vec3::new(0.5, 64.5, 0.5),
            Vec3::new(0.0, 0.0, 1.5),
            owner,
        );
        for _ in 0..6 {
            tick_arrows(&mut store, &world, &[]);
        }
        let damage = mob::state(&store, creeper).unwrap().last_damage.unwrap();
        assert_eq!(damage.damage_type, "minecraft:arrow");
        assert_eq!(damage.attacker, Some("skeleton"));
        assert_eq!(damage.direct, Some("arrow"));
    }

    #[test]
    fn a_shulker_bullet_flies_straight_and_lands() {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        let bullet = store.insert(new_thrown(
            Kind::ShulkerBullet,
            Vec3::new(0.5, 66.0, 0.5),
            Vec3::new(0.0, -1.0, 0.0),
            None,
        ));
        assert_eq!(
            kind_of(store.data(bullet).unwrap()),
            Some(Kind::ShulkerBullet)
        );
        let mut landed = Vec::new();
        for _ in 0..10 {
            landed = tick_thrown(&mut store, &world, &[]);
            if !landed.is_empty() {
                break;
            }
        }
        assert_eq!(landed[0].kind, Kind::ShulkerBullet);
        assert_eq!(store.vel(bullet).unwrap().x, 0.0);
    }

    #[test]
    fn a_wither_skull_flies_straight_and_lands_on_a_block() {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        let skull = store.insert(new_thrown(
            Kind::WitherSkull,
            Vec3::new(0.5, 70.0, 0.5),
            Vec3::new(0.0, -2.0, 0.0),
            None,
        ));
        assert_eq!(
            Kind::thrown_from_name("wither_skull"),
            Some(Kind::WitherSkull)
        );
        assert_eq!(kind_of(store.data(skull).unwrap()), Some(Kind::WitherSkull));
        let mut landed = Vec::new();
        for _ in 0..10 {
            landed = tick_thrown(&mut store, &world, &[]);
            if !landed.is_empty() {
                break;
            }
        }
        assert_eq!(landed.len(), 1);
        assert_eq!(landed[0].kind, Kind::WitherSkull);
    }

    #[test]
    fn a_breeze_wind_charge_flies_level_bursts_and_is_recognised() {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        let charge = store.insert(new_thrown(
            Kind::BreezeWindCharge,
            Vec3::new(0.5, 70.0, 0.5),
            Vec3::new(0.0, 0.0, 1.0),
            None,
        ));
        assert_eq!(
            Kind::thrown_from_name("minecraft:breeze_wind_charge"),
            Some(Kind::BreezeWindCharge)
        );
        assert_eq!(
            kind_of(store.data(charge).unwrap()),
            Some(Kind::BreezeWindCharge)
        );
        tick_thrown(&mut store, &world, &[]);
        assert_eq!(store.vel(charge).unwrap().y, 0.0, "no gravity");
        store.data_mut(charge).unwrap().arrow.as_mut().unwrap().age = WIND_CHARGE_LIFETIME;
        tick_thrown(&mut store, &world, &[]);
        assert!(store.flags(charge).unwrap().has(Flags::REMOVED));
    }

    #[test]
    fn a_wind_charge_burst_pushes_and_hurts_a_cow() {
        let mut store = EntityStore::default();
        let cow = store.insert(new_mob(
            MobKind::Cow,
            Vec3::new(2.0, 64.0, 0.0),
            &mut Rng::new(2),
        ));
        wind_burst(&mut store, Vec3::new(0.0, 64.0, 0.0));
        assert!(
            store.vel(cow).unwrap().x > 0.1,
            "pushed away from the burst"
        );
        assert_eq!(
            mob::state(&store, cow).unwrap().health,
            MobKind::Cow.max_health() - WIND_CHARGE_DAMAGE
        );
    }

    #[test]
    fn a_wind_charge_entity_type_is_mapped_from_its_item() {
        assert_eq!(
            Kind::thrown_from_name("minecraft:wind_charge"),
            Some(Kind::WindCharge)
        );
        assert_eq!(
            Kind::thrown_from_name("experience_bottle"),
            Some(Kind::ExperienceBottle)
        );
        assert_eq!(Kind::WindCharge.entity_name(), "wind_charge");
    }

    #[test]
    fn a_pearl_lands_where_it_hits_the_floor_and_a_snowball_shoves_a_cow() {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        let owner = Uuid::from_u128(5);
        let pearl = store.insert(new_thrown(
            Kind::EnderPearl,
            Vec3::new(0.5, 64.4, 0.5),
            Vec3::new(0.0, -1.0, 0.0),
            Some(owner),
        ));
        let landings = tick_thrown(&mut store, &world, &[]);
        assert_eq!(landings.len(), 1);
        assert_eq!(landings[0].kind, Kind::EnderPearl);
        assert_eq!(landings[0].owner, Some(owner));
        assert!(store.flags(pearl).unwrap().has(Flags::REMOVED));

        let cow = store.insert(new_mob(
            MobKind::Cow,
            Vec3::new(0.5, 64.0, 5.0),
            &mut Rng::new(2),
        ));
        store.insert(new_thrown(
            Kind::Snowball,
            Vec3::new(0.5, 64.9, 0.5),
            Vec3::new(0.0, 0.0, 1.5),
            None,
        ));
        let mut landed = Vec::new();
        for _ in 0..20 {
            landed = tick_thrown(&mut store, &world, &[]);
            if !landed.is_empty() {
                break;
            }
        }
        assert_eq!(landed[0].kind, Kind::Snowball);
        assert!(store.vel(cow).unwrap().z > 0.1, "the cow was shoved");
        assert_eq!(
            mob::state(&store, cow).unwrap().health,
            MobKind::Cow.max_health(),
            "snowballs do no damage"
        );
    }

    #[test]
    fn snowball_hurts_blaze_for_three_damage_and_ignores_owner_during_grace() {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        let mut rng = Rng::new(77);
        let golem = store.insert(mob::new_mob(
            MobKind::SnowGolem,
            Vec3::new(0.5, 64.0, 0.5),
            &mut rng,
        ));
        let golem_uuid = store.data(golem).unwrap().uuid;
        let blaze = store.insert(mob::new_mob(
            MobKind::Blaze,
            Vec3::new(2.0, 64.5, 0.5),
            &mut rng,
        ));
        let blaze_hp = mob::state(&store, blaze).unwrap().health;
        // Spawn inside the golem's bbox with owner = golem_uuid: must not immediately hit golem.
        store.insert(new_thrown(
            Kind::Snowball,
            Vec3::new(0.5, 65.0, 0.5),
            Vec3::new(0.8, 0.0, 0.0),
            Some(golem_uuid),
        ));
        let mut landed = false;
        for _ in 0..10 {
            if !tick_thrown(&mut store, &world, &[]).is_empty() {
                landed = true;
                break;
            }
        }
        assert!(
            landed,
            "snowball should travel past owner and hit the blaze"
        );
        assert_eq!(
            mob::state(&store, blaze).unwrap().health,
            blaze_hp - 3.0,
            "snowball must deal 3 damage to a blaze"
        );
    }

    #[test]
    fn a_small_fireball_flies_level_like_a_fireball() {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        let owner = Uuid::from_u128(0x51);
        let ball = store.insert(new_thrown(
            Kind::SmallFireball,
            Vec3::new(0.5, 70.0, 0.5),
            Vec3::new(0.0, 0.0, 1.0),
            Some(owner),
        ));
        tick_thrown(&mut store, &world, &[]);
        assert_eq!(store.vel(ball).unwrap().y, 0.0, "no gravity");
        assert_eq!(
            kind_of(store.data(ball).unwrap()),
            Some(Kind::SmallFireball)
        );
        store.set_vel(ball, Vec3::new(0.0, -8.0, 0.0));
        let landed = tick_thrown(&mut store, &world, &[]);
        assert_eq!(landed[0].kind, Kind::SmallFireball);
        assert_eq!(landed[0].owner, Some(owner));
    }

    #[test]
    fn a_small_fireball_ignores_its_owner_and_stops_on_another_player() {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        let owner = Uuid::from_u128(0x51);
        let target = Uuid::from_u128(0x52);
        let ball = store.insert(new_thrown(
            Kind::SmallFireball,
            Vec3::new(0.5, 70.0, 0.5),
            Vec3::new(0.0, 0.0, 2.0),
            Some(owner),
        ));
        let box_ = AABB::new(0.2, 69.0, 0.2, 0.8, 71.0, 40.0);
        let landed = tick_thrown(&mut store, &world, &[(owner, box_), (target, box_)]);
        assert_eq!(landed.len(), 1);
        assert_eq!(landed[0].kind, Kind::SmallFireball);
        assert_eq!(landed[0].owner, Some(owner));
        assert!(store.flags(ball).unwrap().has(Flags::REMOVED));
    }

    #[test]
    fn a_fireball_flies_level_and_lands_on_a_wall() {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        let fireball = store.insert(new_thrown(
            Kind::Fireball,
            Vec3::new(0.5, 70.0, 0.5),
            Vec3::new(0.0, 0.0, 1.0),
            None,
        ));
        tick_thrown(&mut store, &world, &[]);
        assert_eq!(store.vel(fireball).unwrap().y, 0.0, "no gravity");
        assert_eq!(kind_of(store.data(fireball).unwrap()), Some(Kind::Fireball));
        store.set_vel(fireball, Vec3::new(0.0, -8.0, 0.0));
        let landed = tick_thrown(&mut store, &world, &[]);
        assert_eq!(landed[0].kind, Kind::Fireball);
    }

    /// The path of `/summon arrow ~ ~1.5 ~ {Motion:[1.5,0.3,0.0]}` on a vanilla 26.3 server.
    #[test]
    fn an_arrow_flies_the_vanilla_path() {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        let key = spawn_arrow(
            &mut store,
            Vec3::new(0.5, 101.5, 4.5),
            Vec3::new(1.5, 0.3, 0.0),
        );
        for (x, y) in [(2.0, 1.8), (3.485, 2.047), (4.955, 2.242), (6.411, 2.384)] {
            tick_arrows(&mut store, &world, &[]);
            let pos = store.pos(key).unwrap();
            assert!(
                (pos.x - x).abs() < 1.0e-3 && (pos.y - 100.0 - y).abs() < 1.0e-3,
                "{pos:?} instead of {x}, {y}"
            );
        }
    }

    #[test]
    fn arrows_fall_with_gravity_and_stick_in_blocks() {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        // One step above the floor, falling: the next tick sticks in it.
        let key = spawn_arrow(
            &mut store,
            Vec3::new(0.5, 64.6, 0.5),
            Vec3::new(0.0, -1.0, 0.0),
        );
        tick_arrows(&mut store, &world, &[]);
        assert!(
            store.data(key).unwrap().arrow.unwrap().stuck,
            "an arrow flying into a floor sticks"
        );
        assert!(store.data(key).unwrap().arrow.unwrap().stuck);
        assert!(!store.flags(key).unwrap().has(Flags::REMOVED));
    }

    #[test]
    fn arrows_hit_dragon_parts_and_scale_non_head_damage() {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        let dragon = store.insert(new_mob(
            MobKind::EnderDragon,
            Vec3::new(0.0, 64.0, 0.0),
            &mut Rng::new(2),
        ));
        store.data_mut(dragon).unwrap().yaw = 0.0;
        let parts = crate::dragon::part_boxes(Vec3::new(0.0, 64.0, 0.0), 0.0).to_vec();
        let head = parts
            .iter()
            .find(|(part, _)| *part == crate::dragon::DragonPart::Head)
            .unwrap()
            .1
            .center();
        spawn_arrow(&mut store, head, Vec3::ZERO);
        tick_arrows_with_parts(&mut store, &world, &[], &[(dragon, parts.clone())]);
        assert_eq!(mob::state(&store, dragon).unwrap().health, 196.0);

        let body = parts
            .iter()
            .find(|(part, _)| *part == crate::dragon::DragonPart::Body)
            .unwrap()
            .1
            .center();
        mob::state_mut(&mut store, dragon).unwrap().hurt_time = 0;
        spawn_arrow(&mut store, body, Vec3::ZERO);
        tick_arrows_with_parts(&mut store, &world, &[], &[(dragon, parts)]);
        assert_eq!(mob::state(&store, dragon).unwrap().health, 194.0);
    }

    #[test]
    fn a_players_arrow_that_kills_a_mob_is_credited_to_the_shooter() {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        let cow = store.insert(new_mob(
            MobKind::Cow,
            Vec3::new(0.5, 64.0, 6.0),
            &mut Rng::new(2),
        ));
        let shooter = Uuid::from_u128(0xa11ce);
        store.insert(new_arrow(
            Vec3::new(0.5, 64.9, 0.5),
            Vec3::new(0.0, 0.0, 2.0),
            100.0,
            Some(shooter),
            &mut Rng::new(1),
        ));
        for _ in 0..40 {
            tick_arrows(&mut store, &world, &[]);
        }
        assert!(mob::state(&store, cow).is_some_and(|mob| mob.is_dead()));
        let kills = take_kills();
        assert!(kills.contains(&(shooter, "minecraft:cow")));
    }

    #[test]
    fn a_projectile_that_hurts_a_mob_is_reported_for_the_advancement_trigger() {
        let world = TestWorld::flat(64);
        let archer = Uuid::from_u128(0xa7c4e5);
        let thrower = Uuid::from_u128(0x7a1de7);
        // One cow per projectile: a second hit inside the hurt cooldown would not count.
        for (shooter, name) in [(archer, "arrow"), (thrower, "trident")] {
            let mut store = EntityStore::default();
            store.insert(new_mob(
                MobKind::Cow,
                Vec3::new(0.5, 64.0, 6.0),
                &mut Rng::new(2),
            ));
            let from = Vec3::new(0.5, 64.9, 0.5);
            let vel = Vec3::new(0.0, 0.0, 2.0);
            if name == "arrow" {
                store.insert(new_arrow(from, vel, 2.0, Some(shooter), &mut Rng::new(1)));
            } else {
                store.insert(new_trident(from, vel, Some(shooter)));
            }
            for _ in 0..60 {
                tick_arrows(&mut store, &world, &[]);
            }
            assert!(take_hurt().contains(&(shooter, name)), "{name}");
        }
    }

    #[test]
    fn universal_anger_lets_an_arrow_hit_retarget_to_a_nearer_player() {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        let wolf = store.insert(new_mob(
            MobKind::Wolf,
            Vec3::new(0.5, 64.0, 6.0),
            &mut Rng::new(2),
        ));
        let shooter = Uuid::from_u128(0xa11ce);
        let bystander = Uuid::from_u128(0xb175);
        let player = |x: f64, z: f64| AABB::new(x - 0.3, 64.0, z - 0.3, x + 0.3, 65.8, z + 0.3);
        let players = [(shooter, player(0.5, 0.5)), (bystander, player(4.5, 3.5))];
        spawn_arrow_from(
            &mut store,
            Vec3::new(0.5, 64.6, 0.5),
            Vec3::new(0.0, 0.0, 2.0),
            shooter,
        );
        for _ in 0..40 {
            tick_arrows_with_parts_blocks_and_anger(&mut store, &world, &players, &[], true);
        }
        let mob = mob::state(&store, wolf).unwrap();
        assert_eq!(mob.target, Some(bystander));
        assert!(mob.anger > 0);
    }

    #[test]
    fn a_trident_hurts_a_mob_like_an_arrow_for_eight() {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        let cow = store.insert(new_mob(
            MobKind::Cow,
            Vec3::new(0.5, 64.0, 6.0),
            &mut Rng::new(2),
        ));
        let trident = store.insert(new_trident(
            Vec3::new(0.5, 64.9, 0.5),
            Vec3::new(0.0, 0.0, 2.0),
            None,
        ));
        assert_eq!(kind_of(store.data(trident).unwrap()), Some(Kind::Trident));
        for _ in 0..40 {
            tick_arrows(&mut store, &world, &[]);
        }
        let health = mob::state(&store, cow).map_or(0.0, |m| m.health);
        assert_eq!(health, MobKind::Cow.max_health() - TRIDENT_DAMAGE);
        // It bounced off and lies on the ground in front of the cow.
        assert!(!store.flags(trident).unwrap().has(Flags::REMOVED));
        let state = store.data(trident).unwrap().arrow.unwrap();
        assert!(state.stuck && state.trident.dealt_damage);
        assert!(store.pos(trident).unwrap().z < 6.0);
    }

    #[test]
    fn impaling_hurts_only_what_lives_in_water() {
        for (kind, bonus) in [(MobKind::Guardian, 2.5), (MobKind::Cow, 0.0)] {
            let world = TestWorld::flat(64);
            let mut store = EntityStore::default();
            let target = store.insert(new_mob(kind, Vec3::new(0.5, 64.0, 3.0), &mut Rng::new(2)));
            let mut trident =
                new_trident(Vec3::new(0.5, 64.3, 0.5), Vec3::new(0.0, 0.0, 2.0), None);
            trident.data.arrow.as_mut().unwrap().trident.impaling = 1;
            store.insert(trident);
            for _ in 0..10 {
                tick_arrows(&mut store, &world, &[]);
            }
            let health = mob::state(&store, target).map_or(0.0, |m| m.health);
            assert_eq!(
                health,
                kind.max_health() - TRIDENT_DAMAGE - bonus,
                "{kind:?}"
            );
        }
    }

    #[test]
    fn a_channeling_trident_reports_where_it_hit_a_mob() {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        store.insert(new_mob(
            MobKind::Cow,
            Vec3::new(0.5, 64.0, 6.0),
            &mut Rng::new(2),
        ));
        let trident = store.insert(new_trident(
            Vec3::new(0.5, 64.9, 0.5),
            Vec3::new(0.0, 0.0, 2.0),
            None,
        ));
        store
            .data_mut(trident)
            .unwrap()
            .arrow
            .as_mut()
            .unwrap()
            .channeling = true;
        CHANNELED.lock().unwrap().clear();
        for _ in 0..40 {
            tick_arrows(&mut store, &world, &[]);
        }
        let hits = CHANNELED.lock().unwrap().clone();
        assert_eq!(hits.len(), 1);
        assert!((hits[0].0.z - 6.0).abs() < 1.0);
    }

    #[test]
    fn an_arrow_hurts_a_mob_it_passes_through() {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        let cow = store.insert(new_mob(
            MobKind::Cow,
            Vec3::new(0.5, 64.0, 6.0),
            &mut Rng::new(2),
        ));
        spawn_arrow(
            &mut store,
            Vec3::new(0.5, 64.9, 0.5),
            Vec3::new(0.0, 0.0, 2.0),
        );
        for _ in 0..40 {
            tick_arrows(&mut store, &world, &[]);
            if mob::state(&store, cow).is_none_or(|mob| mob.health < MobKind::Cow.max_health()) {
                break;
            }
        }
        assert!(
            mob::state(&store, cow).unwrap().health < MobKind::Cow.max_health(),
            "arrow hit the cow"
        );
    }

    #[test]
    fn arrows_hit_a_player_who_is_not_the_shooter_at_once() {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        let shooter = Uuid::from_u128(1);
        let target = Uuid::from_u128(2);
        let key = spawn_arrow_from(
            &mut store,
            Vec3::new(0.5, 68.0, 0.5),
            Vec3::new(0.0, 0.0, 2.0),
            shooter,
        );
        // The box starts behind the arrow and covers its first step, so the grace must not
        // apply to a player who is not the shooter.
        let box_ = AABB::new(0.2, 66.0, 1.0, 0.8, 70.0, 40.0);
        let hits = tick_arrows(&mut store, &world, &[(target, box_)]);
        assert_eq!(
            hits,
            [PlayerHit {
                kind: Kind::Arrow,
                uuid: target,
                damage: 4.0,
                effects: Vec::new(),
                flame: false,
                punch: 0,
                owner: Some(shooter),
                push: hits[0].push,
                entity: hits[0].entity
            }]
        );
        assert!(store.flags(key).unwrap().has(Flags::REMOVED));
    }

    #[test]
    fn arrows_ignore_their_shooter_for_the_grace() {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        let shooter = Uuid::from_u128(7);
        // The box spans the arrow's whole flight, so the owner grace is what delays the hit.
        let box_ = AABB::new(0.2, 64.0, 0.2, 0.8, 70.0, 40.0);
        let key = spawn_arrow_from(
            &mut store,
            Vec3::new(0.5, 68.0, 0.5),
            Vec3::new(0.0, 0.0, 0.2),
            shooter,
        );
        for _ in 0..OWNER_GRACE {
            assert!(tick_arrows(&mut store, &world, &[(shooter, box_)]).is_empty());
            assert!(!store.flags(key).unwrap().has(Flags::REMOVED));
        }
        let hits = tick_arrows(&mut store, &world, &[(shooter, box_)]);
        assert_eq!(
            hits,
            [PlayerHit {
                kind: Kind::Arrow,
                uuid: shooter,
                damage: 4.0,
                effects: Vec::new(),
                flame: false,
                punch: 0,
                owner: Some(shooter),
                push: hits[0].push,
                entity: hits[0].entity
            }]
        );
    }

    #[test]
    fn stray_and_bogged_arrow_effects_apply_to_mobs_and_players() {
        use crate::effect::{Effect, MobEffectInstance};

        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        let cow = store.insert(new_mob(
            MobKind::Cow,
            Vec3::new(0.5, 64.0, 4.0),
            &mut Rng::new(2),
        ));
        let slowness = MobEffectInstance::new(Effect::Slowness.id(), STRAY_SLOWNESS_TICKS, 0);
        let stray_arrow = with_effect(
            new_arrow(
                Vec3::new(0.5, 64.9, 0.5),
                Vec3::new(0.0, 0.0, 2.0),
                2.0,
                None,
                &mut Rng::new(1),
            ),
            slowness,
        );
        store.insert(stray_arrow);
        for _ in 0..10 {
            tick_arrows(&mut store, &world, &[]);
        }
        assert_eq!(
            store.data(cow).unwrap().effects.get(Effect::Slowness),
            Some(&slowness),
            "stray arrow applies 600 ticks of Slowness to struck mobs"
        );

        let player = Uuid::from_u128(0xB066);
        let poison = MobEffectInstance::new(Effect::Poison.id(), BOGGED_POISON_TICKS, 0);
        let bogged_arrow = with_effect(
            new_arrow(
                Vec3::new(0.5, 65.5, 0.5),
                Vec3::new(0.0, 0.0, 2.0),
                2.0,
                None,
                &mut Rng::new(1),
            ),
            poison,
        );
        store.insert(bogged_arrow);
        let box_ = AABB::new(0.2, 64.0, 2.0, 0.8, 66.0, 3.0);
        let hits = tick_arrows(&mut store, &world, &[(player, box_)]);
        assert_eq!(
            hits,
            [PlayerHit {
                kind: Kind::Arrow,
                uuid: player,
                damage: 2.0,
                effects: vec![poison],
                flame: false,
                punch: 0,
                owner: None,
                push: hits[0].push,
                entity: hits[0].entity,
            }]
        );
    }

    #[test]
    fn flame_and_punch_arrows_ignite_and_knock_back_mobs() {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        let cow = store.insert(new_mob(
            MobKind::Cow,
            Vec3::new(0.5, 64.0, 3.0),
            &mut Rng::new(4),
        ));
        let mut arrow = new_arrow(
            Vec3::new(0.5, 64.9, 0.5),
            Vec3::new(0.0, 0.0, 2.5),
            4.0,
            None,
            &mut Rng::new(1),
        );
        arrow.data.arrow.as_mut().unwrap().flame = true;
        arrow.data.arrow.as_mut().unwrap().punch = 2;
        store.insert(arrow);
        for _ in 0..5 {
            tick_arrows(&mut store, &world, &[]);
        }
        assert_eq!(mob::state(&store, cow).unwrap().fire, 100);
        assert!(store.vel(cow).unwrap().z > 1.0, "punch 2 pushes along +z");
    }

    #[test]
    fn piercing_arrow_passes_through_first_mob_and_hits_second() {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        let cow1 = store.insert(new_mob(
            MobKind::Cow,
            Vec3::new(0.5, 64.0, 2.5),
            &mut Rng::new(4),
        ));
        let cow2 = store.insert(new_mob(
            MobKind::Cow,
            Vec3::new(0.5, 64.0, 5.5),
            &mut Rng::new(5),
        ));
        let mut arrow = new_arrow(
            Vec3::new(0.5, 64.9, 0.5),
            Vec3::new(0.0, 0.0, 1.5),
            4.0,
            None,
            &mut Rng::new(1),
        );
        arrow.data.arrow.as_mut().unwrap().pierce_level = 1;
        store.insert(arrow);
        for _ in 0..8 {
            tick_arrows(&mut store, &world, &[]);
        }
        assert!(mob::state(&store, cow1).unwrap().health < MobKind::Cow.max_health());
        assert!(mob::state(&store, cow2).unwrap().health < MobKind::Cow.max_health());
    }

    #[test]
    fn small_fireball_accelerates_without_gravity_and_ignores_shooter_grace() {
        struct WallWorld;
        impl BlockGetter for WallWorld {
            fn block_state(&self, x: i32, y: i32, z: i32) -> Option<u16> {
                if y < 64 || (z == 3 && (-2..=2).contains(&x) && (64..=70).contains(&y)) {
                    ferrite_data::blocks::default_state("stone")
                } else {
                    ferrite_data::blocks::default_state("air")
                }
            }
        }
        let mut store = EntityStore::default();
        let blaze = store.insert(new_mob(
            MobKind::Blaze,
            Vec3::new(0.5, 64.0, 0.5),
            &mut Rng::new(3),
        ));
        let blaze_uuid = store.data(blaze).unwrap().uuid;
        let ball = store.insert(new_thrown(
            Kind::SmallFireball,
            Vec3::new(0.5, 65.4, 0.5),
            Vec3::new(0.0, 0.0, SMALL_FIREBALL_ACCELERATION),
            Some(blaze_uuid),
        ));
        let landed = tick_thrown(&mut store, &WallWorld, &[]);
        assert!(
            landed.is_empty(),
            "owner grace protects firing blaze on tick 1"
        );
        let vel = store.vel(ball).unwrap();
        assert_eq!(vel.y, 0.0, "small fireballs ignore gravity");
        assert!(
            vel.z > SMALL_FIREBALL_ACCELERATION,
            "small fireballs accelerate along their heading: {vel:?}"
        );

        let mut hit = Vec::new();
        for _ in 0..20 {
            hit = tick_thrown(&mut store, &WallWorld, &[]);
            if !hit.is_empty() {
                break;
            }
        }
        assert_eq!(hit.len(), 1);
        assert_eq!(hit[0].owner, Some(blaze_uuid));
        assert!(
            matches!(hit[0].hit, HitTarget::Block { adjacent } if adjacent[2] == 2),
            "block impact reports adjacent air cell before wall: {:?}",
            hit[0]
        );
    }

    #[test]
    fn fireball_applies_inertia_and_shulker_bullet_homes_toward_player() {
        let mut store = EntityStore::default();
        let world = TestWorld::flat(64);
        let fireball = store.insert(new_thrown(
            Kind::Fireball,
            Vec3::new(0.5, 68.0, 0.5),
            Vec3::new(0.0, 0.0, SMALL_FIREBALL_ACCELERATION),
            None,
        ));
        let bullet = store.insert(new_thrown(
            Kind::ShulkerBullet,
            Vec3::new(0.5, 68.0, 0.5),
            Vec3::ZERO,
            None,
        ));
        let target_player = (
            Uuid::from_u128(0x55),
            AABB::new(8.0, 67.0, 0.0, 8.6, 68.8, 0.6),
        );
        let landed = tick_thrown(&mut store, &world, &[target_player]);
        assert!(landed.is_empty());
        let f_vel = store.vel(fireball).unwrap();
        assert_eq!(f_vel.y, 0.0);
        assert!(f_vel.z > SMALL_FIREBALL_ACCELERATION);

        let b_vel = store.vel(bullet).unwrap();
        assert!(
            b_vel.x > 0.02 && b_vel.z.abs() < 1.0e-9,
            "shulker bullet must steer along dominant +X axis toward player: {b_vel:?}"
        );
    }

    #[test]
    fn water_drags_arrows_extinguishes_flame_and_spares_trident_inertia() {
        let mut world = TestWorld::flat(64);
        let water = ferrite_data::blocks::default_state("minecraft:water").unwrap();
        for x in 0..=4 {
            world.blocks.insert((x, 65, 0), water);
        }
        let mut store = EntityStore::default();
        let mut arrow_rec = new_arrow(
            Vec3::new(0.5, 65.5, 0.5),
            Vec3::new(1.0, 0.0, 0.0),
            2.0,
            None,
            &mut Rng::new(1),
        );
        arrow_rec.data.arrow.as_mut().unwrap().flame = true;
        let arrow = store.insert(arrow_rec);

        let mut trident_rec = new_arrow(
            Vec3::new(0.5, 65.5, 0.5),
            Vec3::new(1.0, 0.0, 0.0),
            8.0,
            None,
            &mut Rng::new(2),
        );
        trident_rec.data.kind = ferrite_data::entity_props::by_name("minecraft:trident")
            .unwrap()
            .id;
        let trident = store.insert(trident_rec);

        tick_arrows(&mut store, &world, &[]);
        assert!(
            !store.data(arrow).unwrap().arrow.unwrap().flame,
            "water extinguishes flame arrows"
        );
        assert!(
            (store.vel(arrow).unwrap().x - 0.6).abs() < 1e-6,
            "water applies 0.6x drag to arrows: {:?}",
            store.vel(arrow)
        );
        assert!(
            (store.vel(trident).unwrap().x - DRAG).abs() < 1e-6,
            "tridents keep 0.99x inertia underwater: {:?}",
            store.vel(trident)
        );
    }
}
