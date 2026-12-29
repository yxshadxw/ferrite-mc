//! Real `minecraft:lightning_bolt` entity lifecycle and vanilla entity conversions
//! (`Creeper` -> charged, `Mooshroom` color toggle, `Pig` -> `ZombifiedPiglin`, `Villager` -> `Witch`).

use crate::game_event::{self, Event};
use crate::mob::{self, MobKind};
use crate::rng::Rng;
use crate::store::{EntityData, EntityRecord, EntityStore, Flags};
use crate::{EntityKey, allocate_id, random_uuid};
use ferrite_math::{AABB, Vec3};
use std::sync::OnceLock;
use uuid::Uuid;

/// `LightningBolt.START_LIFE`
const START_LIFE: i32 = 2;
/// How far around itself a bolt strikes; above it, 6 blocks more.
pub const STRIKE_RADIUS: f64 = 3.0;
/// Vanilla lightning bolt direct damage (`5.0`).
pub const STRIKE_DAMAGE: f32 = 5.0;

/// Entity type id of `minecraft:lightning_bolt`.
pub fn lightning_type() -> u16 {
    static KIND: OnceLock<u16> = OnceLock::new();
    *KIND.get_or_init(|| {
        ferrite_data::entity_props::by_name("lightning_bolt")
            .expect("vanilla has a lightning_bolt entity type")
            .id
    })
}

/// What a bolt remembers (`LightningBolt.life`, `flashes` and `cause`).
#[derive(Debug, Clone, PartialEq)]
pub struct Bolt {
    pub life: i32,
    pub flashes: i32,
    /// Who channeled it.
    pub cause: Option<Uuid>,
    pub blocks_set_on_fire: i32,
    /// It only looks and sounds like one (`LightningBolt.visualOnly`).
    pub visual_only: bool,
}

/// Constructs a new `minecraft:lightning_bolt` entity at `pos`.
pub fn new_lightning(pos: Vec3) -> EntityRecord {
    let id = random_uuid();
    let mut data = EntityData::new(allocate_id(), id, lightning_type(), 0.0, 0.0);
    data.bolt = Some(Bolt {
        life: START_LIFE,
        flashes: 1 + (id.as_u128() % 3) as i32,
        cause: None,
        blocks_set_on_fire: 0,
        visual_only: false,
    });
    EntityRecord {
        pos,
        vel: Vec3::ZERO,
        flags: Flags::default(),
        data,
    }
}

/// `LightningBolt.thunderHit`: 5 `lightning_bolt` damage, recorded so loot tables can see the
/// source (the turtle's bowl needs `#minecraft:is_lightning`).
fn strike_hurt(store: &mut EntityStore, key: EntityKey, damage: f32) {
    store.blame(crate::guard::Blame::of("LIGHTNING"));
    if mob::hurt(store, key, damage, None).is_some() {
        mob::record_damage(
            store,
            key,
            mob::LastDamage {
                damage_type: "minecraft:lightning_bolt",
                attacker: None,
                direct: Some("lightning_bolt"),
            },
        );
    }
}

/// The box a bolt at `pos` strikes in.
pub fn reach(pos: Vec3) -> AABB {
    AABB::new(pos.x, pos.y, pos.z, pos.x, pos.y + 6.0, pos.z).inflate(
        STRIKE_RADIUS,
        STRIKE_RADIUS,
        STRIKE_RADIUS,
    )
}

/// `Entity.thunderHit` for everything a bolt at `pos` reaches but players and vehicles: 5 damage
/// and fire, or what the mob turns into. `first` is the first time this bolt strikes. Returns the
/// names of the struck mob types.
pub fn shock(
    store: &mut EntityStore,
    pos: Vec3,
    first: bool,
    peaceful: bool,
    rng: &mut Rng,
) -> Vec<&'static str> {
    let near = store.query_vec(reach(pos));
    let mut victims = Vec::new();
    let mut replacements: Vec<(MobKind, EntityKey)> = Vec::new();
    for key in near {
        if store
            .flags(key)
            .is_none_or(|flags| flags.has(Flags::REMOVED))
        {
            continue;
        }
        if !mob::is_mob(store, key) {
            // Items and orbs have 5 health.
            let fragile = store.data(key).is_some_and(|data| {
                data.item.is_some() || data.kind == crate::experience::orb_type()
            });
            if fragile {
                game_event::post_from(Event::EntityDamage, store, key, None);
                if let Some(flags) = store.flags_mut(key) {
                    flags.set(Flags::REMOVED, true);
                }
            }
            continue;
        }
        let Some(state) = mob::state(store, key) else {
            continue;
        };
        if state.is_dead() {
            continue;
        }
        let kind = state.kind;
        victims.push(kind.name());
        match kind {
            MobKind::Mooshroom => {
                if first {
                    if let Some(state) = mob::state_mut(store, key) {
                        state.variant = Some(1 - state.variant.unwrap_or(0));
                    }
                    if let Some(data) = store.data_mut(key) {
                        mob::sync_state_metadata(data);
                    }
                }
            }
            MobKind::Turtle => strike_hurt(store, key, f32::MAX),
            MobKind::Pig if !peaceful => replacements.push((MobKind::ZombifiedPiglin, key)),
            MobKind::Villager if !peaceful => replacements.push((MobKind::Witch, key)),
            _ => {
                if !kind.is_fire_immune() {
                    mob::ignite(store, key, 160);
                }
                strike_hurt(store, key, STRIKE_DAMAGE);
                if kind == MobKind::Creeper {
                    crate::creeper::thunder_hit(store, key);
                }
            }
        }
    }
    for (new_kind, key) in replacements {
        let (Some(at), Some(old)) = (store.pos(key), store.data(key)) else {
            continue;
        };
        let mut record = mob::new_mob(new_kind, at, rng);
        record.data.yaw = old.yaw;
        record.data.pitch = old.pitch;
        record.data.head_yaw = old.head_yaw;
        record.data.custom_name.clone_from(&old.custom_name);
        let baby = old.mob.as_ref().is_some_and(|mob| mob.age < 0);
        if let Some(mob) = record.data.mob.as_mut() {
            mob.persistent = true;
            if new_kind == MobKind::ZombifiedPiglin {
                mob.age = if baby { mob::PIGLIN_BABY_AGE } else { 0 };
            }
        }
        mob::sync_state_metadata(&mut record.data);
        if let Some(flags) = store.flags_mut(key) {
            flags.set(Flags::REMOVED, true);
        }
        store.insert(record);
    }
    victims
}

/// What a bolt does this tick, besides glowing.
#[derive(Debug, Clone, PartialEq)]
pub struct Flash {
    pub key: EntityKey,
    pub pos: Vec3,
    pub cause: Option<Uuid>,
    /// The tick it comes down: it sets fires around, powers a rod and cleans copper.
    pub lands: bool,
    /// It flashes once more, which may light the block it stands in.
    pub relights: bool,
    /// It strikes what is near.
    pub strikes: bool,
    /// It sets nothing on fire.
    pub visual_only: bool,
    /// It is gone, having set this many blocks on fire.
    pub gone: Option<i32>,
}

/// `LightningBolt.tick` for every bolt.
pub fn tick_lightning(store: &mut EntityStore, rng: &mut Rng) -> Vec<Flash> {
    let mut flashes = Vec::new();
    if !store.has_lightning() {
        return flashes;
    }
    for key in store.keys().to_vec() {
        let pos = store.pos(key).unwrap_or_default();
        if store
            .flags(key)
            .is_none_or(|flags| flags.has(Flags::REMOVED))
        {
            continue;
        }
        let Some(data) = store.data_mut(key) else {
            continue;
        };
        let Some(bolt) = &mut data.bolt else {
            continue;
        };
        let mut flash = Flash {
            key,
            pos,
            cause: bolt.cause,
            lands: bolt.life == START_LIFE,
            relights: false,
            strikes: false,
            visual_only: false,
            gone: None,
        };
        bolt.life -= 1;
        if bolt.life < 0 {
            if bolt.flashes == 0 {
                flash.gone = Some(bolt.blocks_set_on_fire);
            } else if bolt.life < -rng.next_int(10) {
                bolt.flashes -= 1;
                bolt.life = 1;
                flash.relights = !bolt.visual_only;
            }
        }
        flash.strikes = bolt.life >= 0 && !bolt.visual_only;
        flash.visual_only = bolt.visual_only;
        data.tick_count = data.tick_count.saturating_add(1);
        if flash.lands {
            game_event::post_from(Event::LightningStrike, store, key, None);
        }
        if flash.gone.is_some()
            && let Some(flags) = store.flags_mut(key)
        {
            flags.set(Flags::REMOVED, true);
        }
        flashes.push(flash);
    }
    flashes
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Vanilla `LightningBolt.thunderHit` hurts with the `lightning_bolt` damage type, which
    /// `entities/turtle` needs (`#minecraft:is_lightning`) for its bowl.
    #[test]
    fn a_struck_mob_records_lightning_as_its_damage_source() {
        let mut store = EntityStore::default();
        let mut rng = Rng::new(3);
        let at = Vec3::new(0.5, 64.0, 0.5);
        let turtle = store.insert(mob::new_mob(MobKind::Turtle, at, &mut rng));
        shock(&mut store, at, true, false, &mut rng);
        let damage = mob::state(&store, turtle).unwrap().last_damage.unwrap();
        assert_eq!(damage.damage_type, "minecraft:lightning_bolt");
        assert_eq!(damage.attacker, None);
    }

    #[test]
    fn lightning_bolt_converts_pig_villager_creeper_and_expires() {
        let mut store = EntityStore::default();
        let mut rng = Rng::new(7);
        let at = Vec3::new(0.5, 64.0, 0.5);
        let pig = store.insert(mob::new_mob(MobKind::Pig, at, &mut rng));
        let villager = store.insert(mob::new_mob(
            MobKind::Villager,
            Vec3::new(1.5, 64.0, 0.5),
            &mut rng,
        ));
        let creeper = store.insert(mob::new_mob(
            MobKind::Creeper,
            Vec3::new(-1.0, 64.0, 0.5),
            &mut rng,
        ));

        let bolt = store.insert(new_lightning(at));
        let victims = shock(&mut store, at, true, false, &mut rng);
        assert_eq!(victims.len(), 3);
        assert!(store.flags(pig).unwrap().has(Flags::REMOVED));
        assert!(store.flags(villager).unwrap().has(Flags::REMOVED));
        assert!(mob::state(&store, creeper).unwrap().powered);

        let has_zpig = store
            .keys()
            .iter()
            .any(|&k| mob::state(&store, k).is_some_and(|s| s.kind == MobKind::ZombifiedPiglin));
        let has_witch = store
            .keys()
            .iter()
            .any(|&k| mob::state(&store, k).is_some_and(|s| s.kind == MobKind::Witch));
        assert!(has_zpig, "struck pig becomes zombified piglin");
        assert!(has_witch, "struck villager becomes witch");

        let mut landed = 0;
        for _ in 0..60 {
            let flashes = tick_lightning(&mut store, &mut rng);
            landed += flashes.iter().filter(|flash| flash.lands).count();
        }
        assert_eq!(landed, 1);
        assert!(store.flags(bolt).unwrap().has(Flags::REMOVED));
    }

    /// Items have 5 health, so the first flash takes them; mooshrooms only change their color.
    #[test]
    fn lightning_burns_items_and_spares_mooshrooms() {
        let mut store = EntityStore::default();
        let mut rng = Rng::new(7);
        let at = Vec3::new(0.5, 64.0, 0.5);
        let above = Vec3::new(0.5, 72.0, 0.5);
        let stack = ferrite_item::ItemStack::from_name("minecraft:stone").unwrap();
        let stack = crate::item::plain_stack(&stack);
        let item = store.insert(crate::item::new_item(above, Vec3::ZERO, stack, &mut rng));
        let cow = store.insert(mob::new_mob(MobKind::Mooshroom, at, &mut rng));
        let health = mob::state(&store, cow).unwrap().health;
        shock(&mut store, at, true, false, &mut rng);
        shock(&mut store, at, false, false, &mut rng);
        assert!(store.flags(item).unwrap().has(Flags::REMOVED));
        let cow = mob::state(&store, cow).unwrap();
        assert_eq!((cow.health, cow.variant), (health, Some(1)));
    }

    #[test]
    fn a_pig_stays_a_pig_on_peaceful() {
        let mut store = EntityStore::default();
        let mut rng = Rng::new(7);
        let at = Vec3::new(0.5, 64.0, 0.5);
        let pig = store.insert(mob::new_mob(MobKind::Pig, at, &mut rng));
        shock(&mut store, at, true, true, &mut rng);
        assert!(!store.flags(pig).unwrap().has(Flags::REMOVED));
        assert!(mob::state(&store, pig).unwrap().last_damage.is_some());
    }
}
