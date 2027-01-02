//! The vanilla layout of a saved entity.
//!
//! `entity_save` builds an entity's own field list, which also holds state vanilla never saves
//! (goal timers, tick counts). This module gives those fields their vanilla names and types, adds
//! the fields vanilla always writes, and puts what vanilla does not know into one compound named
//! [`OWN`]. `/data` and the `nbt=` selector hide that compound.
//!
//! Reading does the opposite, and also accepts the flat field list of older saves. A field that
//! vanilla knows but nothing here simulates stays with the entity in `EntityData::extra`.

use super::entity_save::{boolean, double, float, int, uuid_field};
use super::nbt_path::elements;
use ferrite_entity::EntityData;
use ferrite_entity::dragon::DragonPhase;
use ferrite_entity::effect::{Effect, MobEffectInstance};
use ferrite_entity::metadata::{self, base};
use ferrite_entity::mob::MobKind;
use ferrite_entity::non_mob::{self, display};
use ferrite_nbt::{Compound, List, Tag, snbt};
use ferrite_protocol::packets::play::{ItemStack as WireItem, MetaValue};
use ferrite_protocol::types::NetworkText;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

/// The compound that holds the state vanilla does not save.
pub(super) const OWN: &str = "ferrite";

const ENTITY: &str = "fall_distance:0.0d,Fire:0s,Air:300s,PortalCooldown:0,";
const LIVING: &str = "Health:20.0f,HurtTime:0s,DeathTime:0s,AbsorptionAmount:0.0f,\
    current_impulse_context_reset_grace_time:0,FallFlying:0b,Brain:{memories:{}},";
const MOB: &str = "CanPickUpLoot:0b,PersistenceRequired:0b,LeftHanded:0b,";
const AGEABLE: &str = "Age:0,ForcedAge:0,AgeLocked:0b,";
const HORSE: &str = "EatingHaystack:0b,Bred:0b,Temper:0,Tame:0b,";
const CHESTED: &str = "ChestedHorse:0b,";
const RAIDER: &str = "PatrolLeader:0b,Patrolling:0b,Wave:0,CanJoinRaid:0b,";
const PROJECTILE: &str = "HasBeenShot:1b,LeftOwner:1b,";
const ARROW: &str = "life:0s,shake:0b,inGround:0b,pickup:0b,damage:2.0d,crit:0b,PierceLevel:0b,";
const DISPLAY: &str = "transformation:{left_rotation:[0f,0f,0f,1f],translation:[0f,0f,0f],\
    scale:[1f,1f,1f],right_rotation:[0f,0f,0f,1f]},billboard:\"fixed\",interpolation_duration:0,\
    teleport_duration:0,view_range:1.0f,shadow_radius:0.0f,shadow_strength:1.0f,width:0.0f,\
    height:0.0f,glow_color_override:-1,";

/// Fields vanilla writes only for some entities or in some states.
const OPTIONAL: &[&str] = &[
    "id",
    "UUID",
    "Pos",
    "Motion",
    "Rotation",
    "OnGround",
    "Invulnerable",
    "invulnerable_time",
    "CustomName",
    "CustomNameVisible",
    "Silent",
    "NoGravity",
    "Glowing",
    "TicksFrozen",
    "HasVisualFire",
    "Tags",
    "data",
    "current_explosion_impact_pos",
    "attributes",
    "active_effects",
    "sleeping_pos",
    "last_hurt_by_player",
    "last_hurt_by_player_memory_time",
    "last_hurt_by_mob",
    "ticks_since_last_hurt_by_mob",
    "equipment",
    "locator_bar_icon",
    "drop_chances",
    "home_radius",
    "home_pos",
    "leash",
    "DeathLootTable",
    "DeathLootTableSeed",
    "NoAI",
    "Owner",
    "owner",
    "LoveCause",
    "hive_pos",
    "flower_pos",
    "stew_effects",
    "Items",
    "carriedBlockState",
    "patrol_target",
    "RaidId",
    "anchor_pos",
    "bound_pos",
    "life_ticks",
    "Johnny",
    "Offers",
    "ConversionPlayer",
    "wander_target",
    "custom_particle",
    "potion_contents",
    "potion_duration_scale",
    "brightness",
    "attack",
    "interaction",
    "item",
    "Item",
    "beam_target",
    "description",
    "hide_description",
    "TileEntityData",
    "Thrower",
    "explosion_power",
    "explosion_speed_factor",
    "weapon",
    "LeftOwner",
    "can_break",
    "Dir",
    "DisplayState",
    "DisplayOffset",
    "LootTable",
    "LootTableSeed",
    "LastOutput",
    "LastExecution",
    "SpawnData",
    "inBlockState",
    "angry_at",
    "variant",
    "sound_variant",
    "Marker",
    "BlockState",
    "block_state",
    "block_pos",
    "VillagerData",
    "PlayerCreated",
    "Invisible",
    "FireworksItem",
    "start_interpolation",
    // What plugins save on an entity, and what Paper does.
    "BukkitValues",
    "Paper",
];

/// What a kind of entity always saves, besides the fields every entity has.
fn own_template(kind: &str) -> &'static str {
    match kind {
        "allay" => {
            "listener:{selector:{tick:-1L},event_delay:0},DuplicationCooldown:0L,Inventory:[]"
        }
        "area_effect_cloud" => {
            "Age:0,Duration:-1,WaitTime:20,ReapplicationDelay:20,DurationOnUse:0,\
             RadiusOnUse:0.0f,RadiusPerTick:0.0f,Radius:3.0f"
        }
        "armadillo" => "state:\"idle\",scute_time:0",
        "armor_stand" => {
            "Health:20.0f,Invisible:0b,Small:0b,ShowArms:0b,DisabledSlots:0,NoBasePlate:0b,Pose:{}"
        }
        "arrow" => {
            "SoundEvent:\"minecraft:entity.arrow.hit\",item:{id:\"minecraft:arrow\",count:1}"
        }
        "axolotl" => "Air:6000s,Variant:0,FromBucket:0b",
        "bat" => "BatFlags:0b",
        "bee" => {
            "HasNectar:0b,HasStung:0b,TicksSincePollination:0,CannotEnterHiveTicks:0,\
             CropsGrownSincePollination:0,anger_end_time:-1L"
        }
        "block_display" => "block_state:\"minecraft:air\"",
        "bogged" => "sheared:0b",
        "camel" | "camel_husk" => "LastPoseTick:0L,Tame:1b",
        "cat" => "CollarColor:14b,variant:\"minecraft:black\",sound_variant:\"minecraft:classic\"",
        "wolf" => {
            "CollarColor:14b,variant:\"minecraft:pale\",sound_variant:\"minecraft:classic\",\
             anger_end_time:-1L"
        }
        "cow" | "pig" => "sound_variant:\"minecraft:classic\"",
        "chicken" => "IsChickenJockey:0b,EggLayTime:0,sound_variant:\"minecraft:classic\"",
        "cod" => "FromBucket:0b",
        "tropical_fish" => "FromBucket:0b,Variant:0",
        "command_block_minecart" => {
            "Command:\"\",SuccessCount:0,TrackOutput:1b,UpdateLastExecution:1b"
        }
        "copper_golem" => "next_weather_age:-1L,weather_state:\"unaffected\"",
        "creeper" => "powered:0b,Fuse:30s,ExplosionRadius:3b,ignited:0b",
        "cushion" => "color:\"white\"",
        "dolphin" => "Air:4800s,GotFish:0b,Moistness:2400",
        "end_crystal" => "ShowBottom:1b",
        "ender_dragon" => "DragonPhase:0,DragonDeathTime:0,sitting_damage_received:0.0f",
        "enderman" | "polar_bear" => "anger_end_time:-1L",
        "eye_of_ender" => "Item:{id:\"minecraft:ender_eye\",count:1}",
        "iron_golem" => "PlayerCreated:0b,anger_end_time:-1L",
        "endermite" => "Lifetime:0",
        "evoker" | "illusioner" => "SpellTicks:0",
        "evoker_fangs" => "Warmup:0",
        "experience_orb" => "Health:5s,Age:0s,Value:0s,Count:1",
        "falling_block" => {
            "Time:0,DropItem:1b,HurtEntities:0b,FallHurtAmount:0.0f,FallHurtMax:40,CancelDrop:0b"
        }
        "fireball" => "ExplosionPower:1b,Item:{id:\"minecraft:fire_charge\",count:1}",
        "small_fireball" => "Item:{id:\"minecraft:fire_charge\",count:1}",
        "furnace_minecart" => "PushX:0.0d,PushZ:0.0d,Fuel:0s",
        "firework_rocket" => "Life:0,LifeTime:0,ShotAtAngle:0b",
        "fox" => "Trusted:[],Sleeping:0b,Type:\"red\",Sitting:0b,Crouching:0b",
        "ghast" => "ExplosionPower:1b",
        "glow_squid" => "DarkTicksRemaining:0",
        "goat" => "IsScreamingGoat:0b,HasLeftHorn:1b,HasRightHorn:1b",
        "happy_ghast" => "still_timeout:0",
        "hoglin" => "IsImmuneToZombification:0b,TimeInOverworld:0,CannotBeHunted:0b",
        "hopper_minecart" => "Enabled:1b",
        "horse" => "Variant:0",
        "interaction" => "width:1.0f,height:1.0f,response:0b",
        "item" => "Health:5s,Age:0s,PickupDelay:0s",
        "item_display" => "item_display:\"none\"",
        "item_frame" | "glow_item_frame" => {
            "ItemRotation:0b,ItemDropChance:1.0f,Facing:3b,Invisible:0b,Fixed:0b"
        }
        "llama" => "Variant:0,Strength:0",
        "magma_cube" | "slime" => "Size:0,wasOnGround:0b",
        "mannequin" => {
            "Health:20.0f,profile:{},hidden_layers:[],main_hand:\"right\",pose:\"standing\",\
             immovable:0b"
        }
        "mooshroom" => "Type:\"red\"",
        "ocelot" => "Trusting:0b",
        "ominous_item_spawner" => "spawn_item_after_ticks:0L",
        "painting" => "facing:0b",
        "panda" => "MainGene:\"normal\",HiddenGene:\"normal\"",
        "parrot" => "Variant:0",
        "phantom" => "size:0",
        "piglin" => {
            "IsImmuneToZombification:0b,TimeInOverworld:0,IsBaby:0b,CannotHunt:0b,Inventory:[],\
             CanPickUpLoot:1b"
        }
        "piglin_brute" => "IsImmuneToZombification:0b,TimeInOverworld:0,CanPickUpLoot:1b",
        "pillager" => "Inventory:[],CanPickUpLoot:1b",
        "pufferfish" => "FromBucket:0b,PuffState:0",
        "rabbit" => "RabbitType:0,MoreCarrotTicks:0",
        "ravager" => "AttackTick:0,StunTick:0,RoarTick:0",
        "salmon" => "FromBucket:0b,type:\"medium\"",
        "sheep" => "Sheared:0b,Color:0b",
        "shulker" => "AttachFace:0b,Peek:0b,Color:16b",
        "shulker_bullet" => "Steps:0,TXD:0.0d,TYD:0.0d,TZD:0.0d",
        "skeleton" => "StrayConversionTime:-1,FreezingTime:-1",
        "skeleton_horse" => "SkeletonTrap:0b,SkeletonTrapTime:0",
        "snow_golem" => "Pumpkin:1b",
        "spawner_minecart" => {
            "Delay:20s,MinSpawnDelay:200s,MaxSpawnDelay:800s,SpawnCount:4s,MaxNearbyEntities:6s,\
             RequiredPlayerRange:16s,SpawnRange:4s,SpawnPotentials:[{data:{entity:{}},weight:1}]"
        }
        "spectral_arrow" => {
            "SoundEvent:\"minecraft:entity.arrow.hit\",Duration:200,\
             item:{id:\"minecraft:spectral_arrow\",count:1}"
        }
        "sulfur_cube" => {
            "Size:0,wasOnGround:0b,pickup_timer:0,from_bucket:0b,fuse:-1,CanPickUpLoot:1b"
        }
        "tadpole" => "FromBucket:0b,Age:0,AgeLocked:0b",
        "text_display" => {
            "text:\"\",line_width:200,background:1073741824,text_opacity:-1b,shadow:0b,\
             see_through:0b,default_background:0b,alignment:\"center\""
        }
        "tnt" => "fuse:80s,block_state:\"minecraft:tnt\"",
        "tnt_minecart" => "fuse:-1",
        "trader_llama" => "Variant:0,Strength:0,DespawnDelay:47999",
        "trident" => {
            "SoundEvent:\"minecraft:entity.arrow.hit\",DealtDamage:0b,\
             item:{id:\"minecraft:trident\",count:1}"
        }
        "turtle" => "has_egg:0b",
        "villager" => {
            "VillagerDataFinalized:0b,FoodLevel:0b,Gossips:[],Xp:0,LastRestock:0L,\
             LastGossipDecay:0L,RestocksToday:0,Inventory:[]"
        }
        "wandering_trader" => "DespawnDelay:0,Inventory:[]",
        "vex" => "NoGravity:1b",
        "warden" => "anger:{},listener:{selector:{tick:-1L},event_delay:0}",
        "wither" => "Invul:0",
        "wither_skull" => "dangerous:0b",
        "zoglin" => "IsBaby:0b",
        "zombified_piglin" => {
            "IsBaby:0b,CanBreakDoors:0b,DrownedConversionTime:-1,InWaterTime:-1,anger_end_time:-1L"
        }
        "zombie" | "husk" | "drowned" => {
            "IsBaby:0b,CanBreakDoors:0b,DrownedConversionTime:-1,InWaterTime:-1"
        }
        "zombie_villager" => {
            "IsBaby:0b,CanBreakDoors:0b,DrownedConversionTime:-1,InWaterTime:-1,\
             VillagerDataFinalized:0b,ConversionTime:-1,Xp:0"
        }
        _ => "",
    }
}

/// Every field vanilla writes for a plain entity of type `key`, with its value.
fn template(key: &'static str) -> Compound {
    static TEMPLATES: LazyLock<Mutex<HashMap<&'static str, Compound>>> =
        LazyLock::new(Mutex::default);
    let mut templates = TEMPLATES.lock().unwrap_or_else(|e| e.into_inner());
    templates
        .entry(key)
        .or_insert_with(|| build_template(key))
        .clone()
}

fn build_template(key: &str) -> Compound {
    let bare = key.strip_prefix("minecraft:").unwrap_or(key);
    let mob = MobKind::from_name(key);
    let mut text = ENTITY.to_owned();
    if mob.is_some() || matches!(bare, "armor_stand" | "mannequin") {
        text += LIVING;
    }
    if let Some(kind) = mob {
        text += MOB;
        if has_age(kind)
            || matches!(
                bare,
                "dolphin"
                    | "glow_squid"
                    | "happy_ghast"
                    | "nautilus"
                    | "polar_bear"
                    | "squid"
                    | "sulfur_cube"
            )
        {
            text += AGEABLE;
        }
        if kind.is_animal()
            || kind.is_equine()
            || matches!(
                bare,
                "camel_husk" | "happy_ghast" | "nautilus" | "polar_bear" | "zombie_nautilus"
            )
        {
            text += "InLove:0,";
        }
        if kind.is_tameable() || matches!(bare, "nautilus" | "zombie_nautilus") {
            text += "Sitting:0b,";
        }
        if kind.is_equine() || matches!(bare, "camel" | "camel_husk") {
            text += HORSE;
        }
        if matches!(bare, "donkey" | "mule" | "llama" | "trader_llama") {
            text += CHESTED;
        }
        if matches!(
            bare,
            "evoker" | "illusioner" | "pillager" | "ravager" | "vindicator" | "witch"
        ) {
            text += RAIDER;
        }
        if matches!(bare, "cow" | "pig" | "chicken" | "frog" | "zombie_nautilus") {
            text += "variant:\"minecraft:temperate\",";
        }
    }
    if ferrite_entity::vehicle::is_minecart_name(key) {
        text += "FlippedRotation:0b,HasTicked:0b,";
    }
    if bare.ends_with("_display") {
        text += DISPLAY;
    }
    if is_projectile(bare) {
        text += PROJECTILE;
        if is_arrow(bare) {
            text += ARROW;
        } else if matches!(
            bare,
            "fireball"
                | "small_fireball"
                | "dragon_fireball"
                | "wither_skull"
                | "wind_charge"
                | "breeze_wind_charge"
        ) {
            text += "acceleration_power:0.1d,";
        }
    }
    text += own_template(bare);
    // The later of two equal fields wins: a type's own value over the shared one.
    match snbt::parse(&format!("{{{text}}}")) {
        Ok(Tag::Compound(fields)) => fields,
        _ => Compound::new(),
    }
}

/// `AgeableMob.canBeABaby`: whether the mob saves its age.
fn has_age(kind: MobKind) -> bool {
    kind.is_ageable()
        && !matches!(
            kind,
            MobKind::Zombie
                | MobKind::Husk
                | MobKind::Drowned
                | MobKind::ZombieVillager
                | MobKind::ZombifiedPiglin
                | MobKind::Piglin
                | MobKind::Zoglin
                | MobKind::Parrot
                | MobKind::Frog
        )
}

fn is_arrow(bare: &str) -> bool {
    matches!(bare, "arrow" | "spectral_arrow" | "trident")
}

fn is_projectile(bare: &str) -> bool {
    is_arrow(bare)
        || matches!(
            bare,
            "fireball"
                | "small_fireball"
                | "dragon_fireball"
                | "wither_skull"
                | "wind_charge"
                | "breeze_wind_charge"
                | "snowball"
                | "egg"
                | "ender_pearl"
                | "experience_bottle"
                | "splash_potion"
                | "lingering_potion"
                | "llama_spit"
                | "shulker_bullet"
                | "firework_rocket"
                | "fishing_bobber"
        )
}

/// Fields of the raw list that are written only when set, as vanilla does.
const WHEN_SET: &[&str] = &[
    "NoGravity",
    "NoAI",
    "Silent",
    "Glowing",
    "CustomNameVisible",
    "Marker",
];

/// Own state that means something when it is zero, so it is never left out.
const KEEP_ZERO: &[&str] = &[
    "Despawns",
    "NoPhysics",
    "CanMobPickup",
    "CanPlayerPickup",
    "WillAge",
];

/// `value` with the numeric type of `like`.
fn coerce(value: &Tag, like: Option<&Tag>) -> Tag {
    let (Some(number), Some(like)) = (number(value), like) else {
        return value.clone();
    };
    match like {
        Tag::Byte(_) => Tag::Byte(number as i64 as i8),
        Tag::Short(_) => {
            Tag::Short((number as i64).clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16)
        }
        Tag::Int(_) => Tag::Int(number as i32),
        Tag::Long(_) => Tag::Long(match value {
            Tag::Long(long) => *long,
            _ => number as i64,
        }),
        Tag::Float(_) => Tag::Float(number as f32),
        Tag::Double(_) => Tag::Double(number),
        _ => value.clone(),
    }
}

/// `NumericTag.doubleValue`.
pub(super) fn number(tag: &Tag) -> Option<f64> {
    Some(match tag {
        Tag::Byte(value) => f64::from(*value),
        Tag::Short(value) => f64::from(*value),
        Tag::Int(value) => f64::from(*value),
        Tag::Long(value) => *value as f64,
        Tag::Float(value) => f64::from(*value),
        Tag::Double(value) => *value,
        _ => return None,
    })
}

/// The numbers of a list or array, whatever their type.
pub(super) fn numbers(tag: &Tag) -> Option<Vec<f64>> {
    Some(match tag {
        Tag::List(List::Byte(v)) => v.iter().map(|&n| f64::from(n)).collect(),
        Tag::List(List::Short(v)) => v.iter().map(|&n| f64::from(n)).collect(),
        Tag::List(List::Int(v)) | Tag::IntArray(v) => v.iter().map(|&n| f64::from(n)).collect(),
        Tag::List(List::Long(v)) => v.iter().map(|&n| n as f64).collect(),
        Tag::List(List::Float(v)) => v.iter().map(|&n| f64::from(n)).collect(),
        Tag::List(List::Double(v)) => v.clone(),
        _ => return None,
    })
}

/// `BlockState.CODEC`: the name of a default state, else the name with its properties.
pub(super) fn block_state_tag(state: u16) -> Tag {
    let Some((name, properties)) = ferrite_data::blocks::state(state) else {
        return Tag::String("minecraft:air".into());
    };
    if ferrite_data::blocks::default_state(name) == Some(state) {
        return Tag::String(name.to_owned());
    }
    let mut values = Compound::new();
    for (key, value) in properties {
        values.insert((*key).into(), Tag::String((*value).to_owned()));
    }
    let mut full = Compound::new();
    full.insert("id".into(), Tag::String(name.to_owned()));
    full.insert("properties".into(), Tag::Compound(values));
    Tag::Compound(full)
}

/// Reads what [`block_state_tag`] writes, and the `Name`/`Properties` form of older saves.
pub(super) fn block_state(tag: &Tag) -> Option<u16> {
    let full = match tag {
        Tag::String(name) => return ferrite_data::blocks::default_state(name),
        Tag::Compound(full) => full,
        _ => return None,
    };
    let Some(Tag::String(name)) = full.get("id").or_else(|| full.get("Name")) else {
        return None;
    };
    let properties: Vec<(&str, &str)> =
        match full.get("properties").or_else(|| full.get("Properties")) {
            Some(Tag::Compound(values)) => values
                .iter()
                .filter_map(|(key, value)| match value {
                    Tag::String(value) => Some((key.as_str(), value.as_str())),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        };
    if properties.is_empty() {
        return ferrite_data::blocks::default_state(name);
    }
    ferrite_data::blocks::state_id(name, &properties)
}

/// The phases a save can hold, by `DragonPhase::protocol_id`.
const DRAGON_PHASES: [DragonPhase; 8] = [
    DragonPhase::Holding,
    DragonPhase::Strafe,
    DragonPhase::LandingApproach,
    DragonPhase::Takeoff,
    DragonPhase::PerchFlaming,
    DragonPhase::Perched,
    DragonPhase::PerchAttacking,
    DragonPhase::ChargePlayer,
];

pub(super) fn effect_tag(effect: &MobEffectInstance) -> Compound {
    let mut c = Compound::new();
    let id = format!("minecraft:{}", Effect::from_id(effect.effect).name());
    c.insert("id".into(), Tag::String(id));
    if effect.amplifier != 0 {
        c.insert("amplifier".into(), Tag::Byte(effect.amplifier as i8));
    }
    if effect.duration != 0 {
        c.insert("duration".into(), Tag::Int(effect.duration));
    }
    if effect.ambient {
        c.insert("ambient".into(), Tag::Byte(1));
    }
    if !effect.visible {
        c.insert("show_particles".into(), Tag::Byte(0));
    }
    c.insert("show_icon".into(), Tag::Byte(i8::from(effect.show_icon)));
    c
}

pub(super) fn effect_of(c: &Compound) -> Option<MobEffectInstance> {
    let Some(Tag::String(name)) = c.get("id") else {
        return None;
    };
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    let id = ferrite_data::registries::id("minecraft:mob_effect", &format!("minecraft:{name}"))?;
    // `ExtraCodecs.UNSIGNED_BYTE`
    let amplifier = int(c, "amplifier").unwrap_or(0) & 0xFF;
    let mut effect = MobEffectInstance::new(id as i32, int(c, "duration").unwrap_or(0), amplifier);
    effect.ambient = boolean(c, "ambient");
    effect.visible = !c.contains_key("show_particles") || boolean(c, "show_particles");
    effect.show_icon = if c.contains_key("show_icon") {
        boolean(c, "show_icon")
    } else {
        effect.visible
    };
    Some(effect)
}

fn text_of(tag: &Tag) -> NetworkText {
    match tag {
        Tag::String(text) => NetworkText::Plain(text.clone()),
        rich => NetworkText::Rich(rich.clone()),
    }
}

/// The plain words of a saved text component.
pub(super) fn plain_text(tag: &Tag) -> Option<String> {
    match tag {
        Tag::String(text) => Some(text.clone()),
        rich => ferrite_text::Component::from_nbt(rich)
            .ok()
            .map(|text| text.to_plain_text()),
    }
}

/// Moves the field `from` to `to`.
fn rename(c: &mut Compound, from: &str, to: &str) {
    if let Some(value) = c.shift_remove(from) {
        c.insert(to.into(), value);
    }
}

/// A saved number that lives only in the synched data: its field and metadata index.
fn synched(bare: &str) -> &'static [(&'static str, u8)] {
    match bare {
        "horse" => &[("Variant", ferrite_entity::horse::VARIANT_INDEX)],
        "llama" | "trader_llama" => &[("Variant", ferrite_entity::horse::LLAMA_VARIANT_INDEX)],
        "parrot" => &[("Variant", ferrite_entity::tame::PARROT_VARIANT_INDEX)],
        "tropical_fish" => &[("Variant", metadata::tropical_fish::TYPE_VARIANT)],
        "pufferfish" => &[("PuffState", metadata::pufferfish::PUFF_STATE)],
        "phantom" => &[("size", metadata::phantom::SIZE)],
        "cat" => &[("CollarColor", ferrite_entity::tame::CAT_COLLAR_COLOR_INDEX)],
        "wolf" => &[("CollarColor", ferrite_entity::tame::WOLF_COLLAR_COLOR_INDEX)],
        "shulker" => &[
            ("Peek", metadata::shulker::PEEK),
            ("Color", metadata::shulker::COLOR),
        ],
        _ => &[],
    }
}

/// The entity's modelled fields under their vanilla names, and the rest.
fn split(key: &'static str, data: &EntityData, mut raw: Compound) -> (Compound, Compound) {
    let bare = key.strip_prefix("minecraft:").unwrap_or(key);
    let template = template(key);
    raw.shift_remove("MobKind");
    if let Some(mob) = &data.mob {
        raw.shift_remove("FallDistance");
        raw.insert(
            "fall_distance".into(),
            Tag::Double(f64::from(mob.fall_distance)),
        );
        raw.insert("Fire".into(), Tag::Int(i32::from(mob.fire)));
        raw.insert("DeathTime".into(), Tag::Int(i32::from(mob.death_time)));
        if mob.ticks_frozen > 0 {
            raw.insert("TicksFrozen".into(), Tag::Int(i32::from(mob.ticks_frozen)));
        }
        if let Some(Tag::IntArray(holder)) = raw.shift_remove("Leash") {
            let mut leash = Compound::new();
            leash.insert("UUID".into(), Tag::IntArray(holder));
            raw.insert("leash".into(), Tag::Compound(leash));
        }
        if mob.kind.is_equine() {
            raw.insert("Tame".into(), Tag::Byte(i8::from(mob.owner.is_some())));
        }
        if template.contains_key("IsBaby") {
            raw.insert("IsBaby".into(), Tag::Byte(i8::from(mob.age < 0)));
        }
        match mob.kind {
            MobKind::Vex => rename(&mut raw, "Owner", "owner"),
            MobKind::EnderDragon => {
                let phase = mob.dragon_phase.protocol_id();
                raw.insert("DragonPhase".into(), Tag::Int(phase));
            }
            MobKind::ZombieVillager if mob.special_timer > 0 => {
                let left = i32::from(mob.special_timer);
                raw.insert("ConversionTime".into(), Tag::Int(left));
            }
            MobKind::SkeletonHorse => {
                let trap = mob.lifetime > 0;
                raw.insert("SkeletonTrap".into(), Tag::Byte(i8::from(trap)));
                let time = mob.lifetime.saturating_sub(1) as i32;
                raw.insert("SkeletonTrapTime".into(), Tag::Int(time));
            }
            MobKind::Axolotl => {
                raw.insert(
                    "Variant".into(),
                    Tag::Int(i32::from(mob.variant.unwrap_or(0))),
                );
            }
            MobKind::WanderingTrader | MobKind::TraderLlama if mob.lifetime > 0 => {
                raw.insert("DespawnDelay".into(), Tag::Int(mob.lifetime as i32));
            }
            _ => {}
        }
        if mob.chest {
            rename(&mut raw, "ChestItems", "Items");
        }
    } else {
        raw.insert("Fire".into(), Tag::Int(data.burning.max(0)));
        if let Some(cart) = &data.minecart {
            raw.insert("fall_distance".into(), Tag::Double(cart.fall_distance));
        }
    }
    if !data.effects.is_empty() {
        let list = data.effects.iter().map(effect_tag).collect();
        raw.insert("active_effects".into(), Tag::List(List::Compound(list)));
    }
    for (field, index) in synched(bare) {
        match data.metadata.get(*index) {
            Some(MetaValue::Int(value)) => {
                raw.insert((*field).into(), Tag::Int(*value));
            }
            Some(MetaValue::Byte(value)) => {
                raw.insert((*field).into(), Tag::Byte(*value));
            }
            _ => {}
        }
    }
    match bare {
        "item" => {
            rename(&mut raw, "ItemHealth", "Health");
            rename(&mut raw, "PickupTarget", "Owner");
        }
        "experience_orb" => {
            rename(&mut raw, "OrbAge", "Age");
            rename(&mut raw, "OrbCount", "Count");
            rename(&mut raw, "OrbHealth", "Health");
            rename(&mut raw, "OrbValue", "Value");
        }
        "firework_rocket" => {
            rename(&mut raw, "owner", "Owner");
            if let Some(rocket) = &data.firework {
                raw.insert("Life".into(), Tag::Int(rocket.life));
                raw.insert("LifeTime".into(), Tag::Int(rocket.life_time));
                let angled = ferrite_entity::firework::shot_at_angle(data);
                raw.insert("ShotAtAngle".into(), Tag::Byte(i8::from(angled)));
                let stack = (data.thrown_potion.clone())
                    .or_else(|| ferrite_item::ItemStack::from_name("minecraft:firework_rocket"));
                if let Some(item) = stack.and_then(|stack| stack.to_nbt().ok()) {
                    raw.insert("FireworksItem".into(), Tag::Compound(item));
                }
            }
        }
        "area_effect_cloud" => {
            rename(&mut raw, "owner", "Owner");
            raw.insert("Age".into(), Tag::Int(data.tick_count as i32));
            if let Some(MetaValue::Float(radius)) =
                data.metadata.get(metadata::area_effect_cloud::RADIUS)
            {
                raw.insert("Radius".into(), Tag::Float(*radius));
            }
        }
        "evoker_fangs" => {
            rename(&mut raw, "owner", "Owner");
            rename(&mut raw, "fuse", "Warmup");
        }
        "armor_stand" => {
            let changed: Vec<_> = (non_mob::ARMOR_STAND_POSE_INDEX..)
                .zip(non_mob::ARMOR_STAND_POSE)
                .filter_map(|(index, (part, default))| match data.metadata.get(index) {
                    Some(MetaValue::Rotations(now)) if *now != default => Some((part, *now)),
                    _ => None,
                })
                .collect();
            let mut pose = Compound::new();
            for (part, degrees) in changed {
                pose.insert(part.into(), Tag::List(List::Float(degrees.to_vec())));
            }
            raw.insert("Pose".into(), Tag::Compound(pose));
        }
        _ if is_projectile(bare) => rename(&mut raw, "owner", "Owner"),
        _ => {}
    }
    if bare == "trident" {
        // What a trident deals is not the damage it saves.
        raw.shift_remove("damage");
    }
    if matches!(bare, "fireball" | "small_fireball") {
        // It sets itself alight again every tick.
        raw.insert("Fire".into(), Tag::Int(20));
    }
    if hanging_frame(bare) || bare == "painting" {
        hang(bare, data, &mut raw);
    }
    if bare == "cushion"
        && let Some(MetaValue::DyeColor(color)) = data.metadata.get(non_mob::CUSHION_COLOR_INDEX)
        && let Some(&dye) = usize::try_from(*color).ok().and_then(|at| DYES.get(at))
    {
        raw.insert("color".into(), Tag::String(dye.into()));
    }
    if bare == "cushion"
        && let Some(cell) = raw.get("Pos").and_then(numbers)
    {
        let cell = cell.iter().map(|axis| axis.floor() as i32).collect();
        raw.insert("block_pos".into(), Tag::IntArray(cell));
    }
    let quiet = matches!(raw.get("Gossips"), Some(Tag::List(list)) if elements(list).is_empty());
    if quiet && !template.contains_key("Gossips") {
        raw.shift_remove("Gossips");
    }
    if let Some(state) = data.block_state
        && raw.shift_remove("BlockState").is_some()
    {
        raw.insert("BlockState".into(), block_state_tag(state));
    }

    let projectile = is_projectile(bare) && !is_arrow(bare);
    let (mut known, mut own) = (Compound::new(), Compound::new());
    for (field, value) in raw {
        let like = template.get(&field);
        let vanilla = like.is_some()
            || (OPTIONAL.contains(&field.as_str())
                && !(projectile && field == "item")
                && !(bare == "wandering_trader" && field == "VillagerData"));
        let zero = number(&value) == Some(0.0);
        if vanilla {
            if !(zero && WHEN_SET.contains(&field.as_str())) {
                known.insert(field, coerce(&value, like));
            }
        } else if !zero || KEEP_ZERO.contains(&field.as_str()) {
            own.insert(field, value);
        }
    }
    (known, own)
}

/// The full save of an entity whose own field list is `raw`.
pub(super) fn to_vanilla(key: &'static str, data: &EntityData, raw: Compound) -> Compound {
    let (known, own) = split(key, data, raw);
    let mut out = Compound::new();
    for (field, value) in &known {
        if matches!(
            field.as_str(),
            "id" | "UUID" | "Pos" | "Motion" | "Rotation"
        ) {
            out.insert(field.clone(), value.clone());
        }
    }
    for (field, value) in template(key) {
        out.insert(field, value);
    }
    if let Some(attributes) = attributes(data) {
        out.insert("attributes".into(), attributes);
    }
    for (field, value) in &data.extra {
        out.insert(field.clone(), value.clone());
    }
    for (field, value) in known {
        out.insert(field, value);
    }
    if !own.is_empty() {
        out.insert(OWN.into(), Tag::Compound(own));
    }
    out
}

/// The attributes vanilla has touched on every mob: its speed, and what a horse was born with.
fn attributes(data: &EntityData) -> Option<Tag> {
    let speed = ferrite_data::entity_props::default_attribute(data.kind, "movement_speed")?;
    // The generated table shortens what is a float in the game.
    let whole = f64::from(speed as f32);
    let speed = if (whole - speed).abs() < 1e-12 {
        whole
    } else {
        speed
    };
    let entry = |id: &str, base: f64| {
        let mut c = Compound::new();
        c.insert("id".into(), Tag::String(format!("minecraft:{id}")));
        c.insert("base".into(), Tag::Double(base));
        c
    };
    let born = data.mob.as_ref().filter(|mob| mob.kind.is_equine());
    let mut list = vec![entry(
        "movement_speed",
        born.filter(|mob| mob.speed > 0.0)
            .map_or(speed, |mob| f64::from(mob.speed)),
    )];
    if let Some(mob) = &data.mob {
        let size = f64::from(mob.cube_size);
        let health = f64::from(mob.max_health());
        match mob.kind {
            MobKind::Slime | MobKind::MagmaCube | MobKind::SulfurCube => {
                let speed = f64::from(0.2 + 0.1 * f32::from(mob.cube_size));
                list = vec![entry("max_health", health), entry("movement_speed", speed)];
                if mob.kind != MobKind::SulfurCube {
                    list.insert(1, entry("attack_damage", size));
                }
                if mob.kind == MobKind::MagmaCube {
                    list.insert(0, entry("armor", size * 3.0));
                }
            }
            MobKind::Wolf => list.insert(0, entry("max_health", health)),
            MobKind::Rabbit => list.push(entry("attack_damage", 3.0)),
            _ => {}
        }
    }
    if let Some(jump) = born.map(|mob| mob.jump).filter(|jump| *jump > 0.0) {
        list.push(entry("jump_strength", f64::from(jump)));
    }
    Some(Tag::List(List::Compound(list)))
}

/// Drops what vanilla does not show: the type and the state only Ferrite has.
pub(super) fn visible(mut full: Compound) -> Compound {
    full.shift_remove("id");
    full.shift_remove(OWN);
    full
}

/// The own field list of a saved entity, whichever layout it was saved in.
pub(super) fn from_vanilla(key: &str, saved: &Compound) -> Compound {
    let bare = key.strip_prefix("minecraft:").unwrap_or(key);
    let mut raw = saved.clone();
    let own = match raw.shift_remove(OWN) {
        Some(Tag::Compound(own)) => own,
        _ => Compound::new(),
    };
    if let Some(baby) = raw.get("IsBaby").map(|_| boolean(&raw, "IsBaby")) {
        let age = int(&own, "Age").or_else(|| int(&raw, "Age")).unwrap_or(0);
        let age = if baby == (age < 0) {
            age
        } else if baby {
            ferrite_entity::mob::PIGLIN_BABY_AGE
        } else {
            0
        };
        raw.insert("Age".into(), Tag::Int(age));
    }
    for (field, value) in own {
        if !raw.contains_key(&field) {
            raw.insert(field, value);
        }
    }
    if let Some(fallen) = double(&raw, "fall_distance") {
        raw.insert("FallDistance".into(), Tag::Float(fallen as f32));
    }
    if let Some(Tag::Compound(leash)) = raw.get("leash")
        && let Some(holder) = leash.get("UUID").cloned()
    {
        raw.insert("Leash".into(), holder);
    }
    if let Some(name) = raw.get("CustomName").and_then(plain_text) {
        raw.insert("CustomName".into(), Tag::String(name));
    }
    match bare {
        "item" => {
            rename(&mut raw, "Health", "ItemHealth");
            rename(&mut raw, "Owner", "PickupTarget");
        }
        "experience_orb" => {
            rename(&mut raw, "Age", "OrbAge");
            rename(&mut raw, "Count", "OrbCount");
            rename(&mut raw, "Health", "OrbHealth");
            rename(&mut raw, "Value", "OrbValue");
        }
        "vex" => {
            rename(&mut raw, "owner", "Owner");
            // Every vex has it; how it flies does not come from the flag.
            raw.shift_remove("NoGravity");
        }
        "trident" => {
            raw.shift_remove("damage");
        }
        "evoker_fangs" => rename(&mut raw, "Warmup", "fuse"),
        "ender_dragon" => {
            if let Some(phase) = raw.get("DragonPhase").and_then(number)
                && let Some(phase) = DRAGON_PHASES
                    .iter()
                    .find(|known| f64::from(known.protocol_id()) == phase)
            {
                raw.insert("DragonPhase".into(), Tag::String(phase.name().into()));
            }
        }
        "donkey" | "mule" | "llama" | "trader_llama" => rename(&mut raw, "Items", "ChestItems"),
        "item_frame" | "glow_item_frame" | "painting" => {
            let block = raw.shift_remove("block_pos").as_ref().and_then(numbers);
            if let Some(&[x, y, z]) = block.as_deref() {
                let pos = vec![x + 0.5, y, z + 0.5];
                raw.insert("Pos".into(), Tag::List(List::Double(pos)));
            }
        }
        _ => {}
    }
    if MobKind::from_name(key).is_some_and(|kind| kind.is_equine())
        && let Some(Tag::List(List::Compound(list))) = raw.get("attributes")
    {
        let base = |name: &str| {
            list.iter()
                .find(|entry| {
                    matches!(entry.get("id"), Some(Tag::String(id))
                        if id.strip_prefix("minecraft:").unwrap_or(id) == name)
                })
                .and_then(|entry| float(entry, "base"))
        };
        let (speed, jump) = (base("movement_speed"), base("jump_strength"));
        if let Some(speed) = speed {
            raw.insert("HorseSpeed".into(), Tag::Float(speed));
        }
        if let Some(jump) = jump {
            raw.insert("HorseJump".into(), Tag::Float(jump));
        }
    }
    raw
}

/// Fills in what the own field list does not cover, once `data` is built from `saved`. `raw` is
/// the field list `data` gives back, so only fields nothing models are kept aside.
pub(super) fn finish(
    key: &'static str,
    data: &mut EntityData,
    saved: &Compound,
    raw_of: impl Fn(&EntityData) -> Option<Compound>,
) {
    let bare = key.strip_prefix("minecraft:").unwrap_or(key);
    let fire = int(saved, "Fire").unwrap_or(0);
    match &mut data.mob {
        Some(mob) => {
            mob.fire = fire.clamp(0, i32::from(u16::MAX)) as u16;
            mob.death_time = int(saved, "DeathTime").unwrap_or(0).clamp(0, 255) as u8;
            mob.ticks_frozen = int(saved, "TicksFrozen").unwrap_or(0).clamp(0, 140) as u16;
            match mob.kind {
                MobKind::ZombieVillager => {
                    let left = int(saved, "ConversionTime").unwrap_or(-1);
                    mob.special_timer = left.clamp(0, i32::from(u16::MAX)) as u16;
                }
                MobKind::SkeletonHorse => {
                    let trap = matches!(saved.get("SkeletonTrap"), Some(Tag::Byte(1)));
                    let time = int(saved, "SkeletonTrapTime").unwrap_or(0).max(0) as u32;
                    mob.lifetime = if trap { time + 1 } else { 0 };
                }
                MobKind::Axolotl => {
                    mob.variant = int(saved, "Variant").and_then(|v| u8::try_from(v).ok());
                }
                MobKind::WanderingTrader | MobKind::TraderLlama => {
                    mob.lifetime = int(saved, "DespawnDelay").unwrap_or(0).max(0) as u32;
                }
                _ => {}
            }
        }
        None => data.burning = fire,
    }
    if let Some(cart) = &mut data.minecart {
        cart.fall_distance = double(saved, "fall_distance").unwrap_or(0.0);
    }
    if let Some(Tag::List(List::Compound(effects))) = saved.get("active_effects") {
        for effect in effects.iter().filter_map(effect_of) {
            data.effects.add(effect);
        }
        if data.mob.is_some() {
            data.effects.show(&mut data.metadata);
        }
    }
    for (field, index) in synched(bare) {
        let Some(value) = int(saved, field) else {
            continue;
        };
        let value = match data.metadata.get(*index) {
            Some(MetaValue::Byte(_)) => MetaValue::Byte(value as i8),
            _ => MetaValue::Int(value),
        };
        data.metadata.set(*index, value);
    }
    if data.mob.is_some() {
        ferrite_entity::mob::sync_state_metadata(data);
    }
    if let Some(rocket) = &mut data.firework {
        rocket.life = int(saved, "Life").unwrap_or(0);
        rocket.life_time = int(saved, "LifeTime").unwrap_or(0);
    }
    if data.origin_owner.is_none() && data.arrow.is_none() && data.mob.is_none() && bare != "item" {
        data.origin_owner = uuid_field(saved, "Owner");
    }
    dress(bare, data, saved);

    let template = template(key);
    let modelled = raw_of(data).map(|raw| split(key, data, raw).0);
    let modelled = modelled.unwrap_or_default();
    data.extra = saved
        .iter()
        .filter(|(field, _)| !modelled.contains_key(field.as_str()))
        .filter_map(|(field, value)| {
            let like = template.get(field.as_str());
            if like.is_none() && !OPTIONAL.contains(&field.as_str()) {
                return None;
            }
            let value = coerce(value, like);
            // A flag vanilla leaves out when it is off, and a value every such entity has.
            let plain =
                like == Some(&value) || (like.is_none() && WHEN_SET.contains(&field.as_str()));
            (!plain).then(|| (field.clone(), value))
        })
        .collect();
}

fn floats<const N: usize>(tag: Option<&Tag>) -> Option<[f32; N]> {
    let values = numbers(tag?)?;
    let values: Vec<f32> = values.into_iter().map(|value| value as f32).collect();
    values.try_into().ok()
}

/// `BlockAttachedEntity.recalculateBoundingBox`: the block a frame or painting is in, its middle
/// on the wall behind that block, and its turn.
fn hang(bare: &str, data: &EntityData, raw: &mut Compound) {
    let Some(&[x, y, z]) = raw.get("Pos").and_then(numbers).as_deref() else {
        return;
    };
    let Some(&facing) = usize::try_from(data.spawn_data)
        .ok()
        .and_then(|index| ferrite_math::Direction::ALL.get(index))
    else {
        return;
    };
    let cell = [x, y, z].map(f64::floor);
    let (dx, dy, dz) = facing.step();
    let (mut side, mut up) = (0.0, 0.0);
    if bare == "painting"
        && let Some(MetaValue::PaintingVariant(id)) =
            data.metadata.get(super::painting::VARIANT_INDEX)
        && let Some(variant) = super::painting::variants().get(*id as usize)
    {
        let middle = |size: i32| if size % 2 == 0 { 0.5 } else { 0.0 };
        (side, up) = (middle(variant.width), middle(variant.height));
    }
    let wall = |cell: f64, step: i32| cell + 0.5 - f64::from(step) * 0.46875;
    let pos = vec![
        wall(cell[0], dx) + f64::from(dz) * side,
        wall(cell[1], dy) + up,
        wall(cell[2], dz) - f64::from(dx) * side,
    ];
    let turn = match data.spawn_data {
        0 => [0.0, 90.0],
        1 => [0.0, -90.0],
        2 => [180.0, 0.0],
        4 => [90.0, 0.0],
        5 => [270.0, 0.0],
        _ => [0.0, 0.0],
    };
    raw.insert("Pos".into(), Tag::List(List::Double(pos)));
    raw.insert("Rotation".into(), Tag::List(List::Float(turn.to_vec())));
    raw.insert(
        "block_pos".into(),
        Tag::IntArray(cell.map(|axis| axis as i32).to_vec()),
    );
}

fn hanging_frame(bare: &str) -> bool {
    matches!(bare, "item_frame" | "glow_item_frame")
}

/// Shows the saved look of a display, armor stand, frame or cushion.
fn dress(bare: &str, data: &mut EntityData, saved: &Compound) {
    let meta = &mut data.metadata;
    if (bare == "armor_stand" || hanging_frame(bare)) && boolean(saved, "Invisible") {
        meta.set_shared_flag(base::FLAG_INVISIBLE, true);
    }
    if boolean(saved, "HasVisualFire") {
        meta.set_shared_flag(base::FLAG_ON_FIRE, true);
    }
    match bare {
        "armor_stand" => {
            if let Some(Tag::Compound(pose)) = saved.get("Pose") {
                for (index, (part, default)) in
                    (non_mob::ARMOR_STAND_POSE_INDEX..).zip(non_mob::ARMOR_STAND_POSE)
                {
                    let degrees = floats(pose.get(part)).unwrap_or(default);
                    meta.set(index, MetaValue::Rotations(degrees));
                }
            }
        }
        "cushion" => {
            if let Some(Tag::String(color)) = saved.get("color") {
                let color = DYES.iter().position(|dye| dye == color).unwrap_or(0);
                meta.set(
                    non_mob::CUSHION_COLOR_INDEX,
                    MetaValue::DyeColor(color as i32),
                );
            }
        }
        "block_display" | "item_display" | "text_display" => dress_display(bare, data, saved),
        _ => {}
    }
}

pub(super) const DYES: [&str; 16] = [
    "white",
    "orange",
    "magenta",
    "light_blue",
    "yellow",
    "lime",
    "pink",
    "gray",
    "light_gray",
    "cyan",
    "purple",
    "blue",
    "brown",
    "green",
    "red",
    "black",
];

fn dress_display(bare: &str, data: &mut EntityData, saved: &Compound) {
    let meta = &mut data.metadata;
    for (field, index) in [
        ("start_interpolation", display::INTERPOLATION_START),
        ("interpolation_duration", display::INTERPOLATION_DURATION),
        ("teleport_duration", display::TELEPORT_DURATION),
        ("glow_color_override", display::GLOW_COLOR),
    ] {
        if let Some(value) = int(saved, field) {
            meta.set(index, MetaValue::Int(value));
        }
    }
    for (field, index) in [
        ("view_range", display::VIEW_RANGE),
        ("shadow_radius", display::SHADOW_RADIUS),
        ("shadow_strength", display::SHADOW_STRENGTH),
        ("width", display::WIDTH),
        ("height", display::HEIGHT),
    ] {
        if let Some(value) = float(saved, field) {
            meta.set(index, MetaValue::Float(value));
        }
    }
    if let Some(Tag::Compound(shape)) = saved.get("transformation") {
        for (field, index) in [
            ("translation", display::TRANSLATION),
            ("scale", display::SCALE),
        ] {
            if let Some(value) = floats(shape.get(field)) {
                meta.set(index, MetaValue::Vector3(value));
            }
        }
        for (field, index) in [
            ("left_rotation", display::LEFT_ROTATION),
            ("right_rotation", display::RIGHT_ROTATION),
        ] {
            if let Some(value) = rotation(shape.get(field)) {
                meta.set(index, MetaValue::Quaternion(value));
            }
        }
    }
    if let Some(Tag::String(name)) = saved.get("billboard") {
        let id = ["fixed", "vertical", "horizontal", "center"]
            .iter()
            .position(|known| known == name)
            .unwrap_or(0);
        meta.set(display::BILLBOARD, MetaValue::Byte(id as i8));
    }
    if let Some(Tag::Compound(light)) = saved.get("brightness")
        && let (Some(block), Some(sky)) = (int(light, "block"), int(light, "sky"))
    {
        // `LightCoordsUtil.pack`
        let packed = (block & 15) << 4 | (sky & 15) << 20;
        meta.set(display::BRIGHTNESS, MetaValue::Int(packed));
    }
    match bare {
        "block_display" => {
            if let Some(state) = saved.get("block_state").and_then(block_state) {
                meta.set(display::CONTENT, MetaValue::BlockState(state));
            }
        }
        "item_display" => {
            if let Some(Tag::Compound(item)) = saved.get("item")
                && let Ok(stack) = ferrite_item::ItemStack::from_nbt(item)
            {
                let shown = WireItem {
                    count: stack.count,
                    item_id: i32::from(stack.item),
                };
                meta.set(display::CONTENT, MetaValue::ItemStack(shown));
            }
            if let Some(Tag::String(context)) = saved.get("item_display") {
                let id = ITEM_CONTEXTS
                    .iter()
                    .position(|known| known == context)
                    .unwrap_or(0);
                meta.set(display::ITEM_CONTEXT, MetaValue::Byte(id as i8));
            }
        }
        _ => {
            if let Some(text) = saved.get("text") {
                meta.set(display::CONTENT, MetaValue::Text(text_of(text)));
            }
            for (field, index) in [
                ("line_width", display::LINE_WIDTH),
                ("background", display::BACKGROUND),
            ] {
                if let Some(value) = int(saved, field) {
                    meta.set(index, MetaValue::Int(value));
                }
            }
            if let Some(opacity) = int(saved, "text_opacity") {
                meta.set(display::TEXT_OPACITY, MetaValue::Byte(opacity as i8));
            }
            let mut flags = 0;
            for (field, bit) in [("shadow", 1), ("see_through", 2), ("default_background", 4)] {
                if boolean(saved, field) {
                    flags |= bit;
                }
            }
            flags |= match saved.get("alignment") {
                Some(Tag::String(side)) if side == "left" => 8,
                Some(Tag::String(side)) if side == "right" => 16,
                _ => 0,
            };
            meta.set(display::TEXT_FLAGS, MetaValue::Byte(flags));
        }
    }
}

const ITEM_CONTEXTS: [&str; 10] = [
    "none",
    "thirdperson_lefthand",
    "thirdperson_righthand",
    "firstperson_lefthand",
    "firstperson_righthand",
    "head",
    "gui",
    "ground",
    "fixed",
    "on_shelf",
];

/// A rotation as a quaternion or as `{axis:[..],angle:..}`.
fn rotation(tag: Option<&Tag>) -> Option<[f32; 4]> {
    if let Some(Tag::Compound(turn)) = tag {
        let axis: [f32; 3] = floats(turn.get("axis"))?;
        let half = float(turn, "angle")? / 2.0;
        let length = axis.iter().map(|part| part * part).sum::<f32>().sqrt();
        if length == 0.0 {
            return None;
        }
        let sin = half.sin() / length;
        return Some([axis[0] * sin, axis[1] * sin, axis[2] * sin, half.cos()]);
    }
    floats(tag)
}

#[cfg(test)]
mod tests {
    use super::super::entity_save::{entity_from_nbt, entity_to_nbt, summoned};
    use super::*;

    fn made(entity: &str, data: &str) -> ferrite_entity::EntityRecord {
        let nbt = match ferrite_nbt::snbt::parse(data) {
            Ok(Tag::Compound(nbt)) => nbt,
            other => panic!("{data}: {other:?}"),
        };
        let uuid = uuid::Uuid::from_u128(77);
        let mut all = summoned(entity, [0.5, 64.0, 0.5], &nbt, uuid, false)
            .unwrap_or_else(|| panic!("{entity} {data}"));
        all.remove(0).1
    }

    #[test]
    fn vanilla_fields_survive_a_save_with_their_types() {
        for (entity, data, fields) in [
            (
                "minecraft:zombie",
                "{Fire:40s,Health:7.0f,active_effects:[{id:\"minecraft:speed\",duration:200,amplifier:1b}]}",
                &["Fire", "Health", "IsBaby", "active_effects", "Brain"][..],
            ),
            (
                "minecraft:item",
                "{Item:{id:\"minecraft:stone\",count:3},Age:5s,PickupDelay:7s}",
                &["Item", "Age", "PickupDelay", "Health"],
            ),
            (
                "minecraft:text_display",
                "{text:\"hi\",line_width:90,background:5}",
                &["text", "line_width", "background"],
            ),
            (
                "minecraft:armor_stand",
                "{Pose:{Head:[10f,20f,30f]},ShowArms:1b}",
                &["Pose", "ShowArms"],
            ),
            (
                "minecraft:block_display",
                "{block_state:{Name:\"minecraft:oak_log\",Properties:{axis:\"x\"}}}",
                &["block_state"],
            ),
            (
                "minecraft:falling_block",
                "{BlockState:{Name:\"minecraft:sand\"},Time:3}",
                &["BlockState", "Time"],
            ),
            ("minecraft:cushion", "{}", &["UUID"]),
            ("minecraft:marker", "{data:{a:1}}", &["data"]),
        ] {
            let first = entity_to_nbt(&made(entity, data)).unwrap();
            for field in fields {
                assert!(
                    first.contains_key(*field),
                    "{entity} lacks {field}: {first:?}"
                );
            }
            let again = entity_to_nbt(&entity_from_nbt(&first).unwrap()).unwrap();
            assert_eq!(first, again, "{entity}");
        }
    }

    #[test]
    fn readers_do_not_see_the_type_or_ferrites_own_state() {
        let full = entity_to_nbt(&made("minecraft:ender_dragon", "{}")).unwrap();
        assert!(full.contains_key("id") && full.contains_key(OWN));
        let shown = visible(full);
        assert!(!shown.contains_key("id") && !shown.contains_key(OWN));
    }

    #[test]
    fn a_flat_save_from_an_older_ferrite_still_loads() {
        let Ok(Tag::Compound(flat)) = ferrite_nbt::snbt::parse(
            "{id:\"minecraft:item\",Pos:[1d,2d,3d],Item:{id:\"minecraft:dirt\",count:2},\
             ItemHealth:3,Age:9}",
        ) else {
            panic!("bad test data")
        };
        let item = entity_from_nbt(&flat).unwrap();
        let saved = entity_to_nbt(&item).unwrap();
        assert_eq!(number(&saved["Health"]), Some(3.0));
        assert_eq!(number(&saved["Age"]), Some(9.0));
    }

    #[test]
    fn an_item_without_an_item_is_no_entity() {
        let uuid = uuid::Uuid::from_u128(1);
        assert!(summoned("minecraft:item", [0.0; 3], &Compound::new(), uuid, false).is_none());
    }

    #[test]
    fn a_frame_from_data_hangs_from_the_ceiling_and_reloads_in_its_block() {
        let first = entity_to_nbt(&made("minecraft:item_frame", "{}")).unwrap();
        assert_eq!(first["Facing"], Tag::Byte(0));
        assert_eq!(first["block_pos"], Tag::IntArray(vec![0, 64, 0]));
        let pos = Tag::List(List::Double(vec![0.5, 64.96875, 0.5]));
        assert_eq!(first["Pos"], pos);
        let again = entity_to_nbt(&entity_from_nbt(&first).unwrap()).unwrap();
        assert_eq!(first, again);
    }

    #[test]
    fn a_zombie_villager_keeps_its_trade_and_cure_and_data_gives_no_weapon() {
        let sick = made(
            "minecraft:zombie_villager",
            "{ConversionTime:90,VillagerData:{type:\"minecraft:snow\",\
             profession:\"minecraft:mason\",level:3}}",
        );
        assert_eq!(sick.data.mob.as_ref().unwrap().special_timer, 90);
        let saved = entity_to_nbt(&sick).unwrap();
        assert_eq!(saved["ConversionTime"], Tag::Int(90));
        let Tag::Compound(trade) = &saved["VillagerData"] else {
            panic!("no VillagerData")
        };
        assert_eq!(trade["profession"], Tag::String("minecraft:mason".into()));

        let bare = entity_to_nbt(&made("minecraft:skeleton", "{NoAI:1b}")).unwrap();
        assert!(!bare.contains_key("equipment"));
    }
}
