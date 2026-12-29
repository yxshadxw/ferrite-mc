//! Firework rockets (vanilla `FireworkRocketEntity`): a rocket climbs with a little horizontal
//! drift for `10 * (1 + flight) + rand(6) + rand(7)` ticks, then bursts. A rocket used while
//! gliding is attached to that player, whose client pushes them along their look direction.

use crate::game_event::{self, Event, Source};
use crate::physics::{self, BlockGetter};
use crate::store::{EntityData, EntityRecord, EntityStore, Flags};
use crate::{EntityKey, Rng, allocate_id, random_uuid};
use ferrite_math::{AABB, Vec3};
use std::sync::OnceLock;
use uuid::Uuid;

/// Vanilla `FireworkRocketEntity` dimensions.
pub const SIZE: f64 = 0.25;

/// What a rocket remembers (vanilla `life`, `lifetime`, the `Fireworks` component and `attachedToTarget`).
#[derive(Debug, Clone, PartialEq)]
pub struct FireworkState {
    pub life: i32,
    pub life_time: i32,
    /// `Fireworks.flightDuration`.
    pub flight: u8,
    /// How many explosion stars the item carries; each adds damage when the rocket bursts.
    pub explosions: u8,
    /// The gliding player the rocket pushes, if any.
    pub attached: Option<Uuid>,
    /// `Projectile.leftOwner`: until it has, a rocket does not hit who launched it.
    pub left_owner: bool,
}

/// Entity type id of `minecraft:firework_rocket`.
pub fn firework_type() -> u16 {
    static KIND: OnceLock<u16> = OnceLock::new();
    *KIND.get_or_init(|| {
        ferrite_data::entity_props::by_name("firework_rocket")
            .expect("vanilla has a firework_rocket entity type")
            .id
    })
}

/// A rocket at `pos`; `attached` is the gliding player it boosts. Vanilla launches a free rocket
/// straight up (`deltaMovement` of `(gauss * 0.001, 0.05, gauss * 0.001)`).
pub fn new_firework(
    pos: Vec3,
    flight: u8,
    explosions: u8,
    attached: Option<Uuid>,
    rng: &mut Rng,
) -> EntityRecord {
    use ferrite_protocol::packets::play::{ItemStack, MetaValue};
    let mut data = EntityData::new(allocate_id(), random_uuid(), firework_type(), SIZE, SIZE);
    let firework_item = ferrite_item::item_id("minecraft:firework_rocket")
        .map(|id| ItemStack {
            count: 1,
            item_id: i32::from(id),
        })
        .unwrap_or_default();
    data.metadata.define(
        crate::metadata::firework::ITEM,
        MetaValue::ItemStack(firework_item),
    );
    data.metadata.define(
        crate::metadata::firework::ATTACHED_TO_TARGET,
        MetaValue::OptionalUnsignedInt(None),
    );
    data.metadata.define(
        crate::metadata::firework::SHOT_AT_ANGLE,
        MetaValue::Boolean(false),
    );
    data.firework = Some(FireworkState {
        life: 0,
        life_time: 10 * (1 + i32::from(flight)) + rng.next_int(6) + rng.next_int(7),
        flight,
        explosions,
        attached,
        left_owner: false,
    });
    data.origin_owner = attached;
    let drift = |rng: &mut Rng| rng.triangle(0.0, 0.002297);
    let vel = Vec3::new(drift(rng), 0.05, drift(rng));
    EntityRecord {
        pos,
        vel,
        flags: Flags::default(),
        data,
    }
}

/// Gives a rocket the stack it was launched from, which clients read the stars from.
pub fn carry(data: &mut EntityData, stack: &ferrite_item::ItemStack) {
    use ferrite_protocol::packets::play::MetaValue;
    data.metadata.set(
        crate::metadata::firework::ITEM,
        MetaValue::ItemStack(crate::item::plain_stack(stack)),
    );
    data.thrown_potion = Some(stack.clone());
}

/// A rocket that burst this tick.
#[derive(Debug, Clone, PartialEq)]
pub struct Burst {
    pub key: EntityKey,
    pub pos: Vec3,
    pub explosions: u8,
    pub attached: Option<Uuid>,
    pub owner: Option<Uuid>,
}

/// What one tick of every rocket asks of the region.
#[derive(Debug, Default, PartialEq)]
pub struct Tick {
    /// Rockets that burst (already marked removed); the region sends the burst event and damages.
    pub bursts: Vec<Burst>,
    /// Where rockets were in their first tick, which is when they are heard.
    pub launched: Vec<Vec3>,
}

pub fn shot_at_angle(data: &EntityData) -> bool {
    use ferrite_protocol::packets::play::MetaValue;
    matches!(
        data.metadata.get(crate::metadata::firework::SHOT_AT_ANGLE),
        Some(MetaValue::Boolean(true))
    )
}

/// `ProjectileUtil.getHitResultOnMoveVector`: whether something stops the rocket between `from`
/// and `from + vel`. The block it met, or none when it was an entity.
fn hit_ahead(
    store: &EntityStore,
    key: EntityKey,
    blocks: &impl BlockGetter,
    players: &[(Uuid, AABB)],
    from: Vec3,
    vel: Vec3,
) -> Option<Option<[i32; 3]>> {
    let data = store.data(key)?;
    let to = from + vel;
    let wall = crate::arrow::block_on_path(blocks, from, to);
    let end = wall.as_ref().map_or(to, |wall| wall.at);
    let margin = ((f64::from(data.tick_count) - 2.0) / 20.0).clamp(0.0, 0.3);
    let struck = |target: AABB| {
        let target = target.inflate(margin, margin, margin);
        target.contains(from) || target.clip(from, end).is_some()
    };
    let spared = data.origin_owner.filter(|_| {
        data.firework
            .as_ref()
            .is_some_and(|state| !state.left_owner)
    });
    let area = AABB::new(from.x, from.y, from.z, from.x, from.y, from.z)
        .union(AABB::new(end.x, end.y, end.z, end.x, end.y, end.z))
        .inflate(1.0, 1.0, 1.0);
    let entity = players
        .iter()
        .any(|(uuid, area)| spared != Some(*uuid) && struck(*area))
        || store.query_vec(area).into_iter().any(|other| {
            other != key
                && (crate::mob::is_mob(store, other)
                    || crate::arrow::stops_projectiles(store, other))
                && store
                    .data(other)
                    .is_some_and(|data| spared != Some(data.uuid))
                && store.bbox(other).is_some_and(struck)
        });
    if entity {
        Some(None)
    } else {
        wall.map(|wall| Some(wall.block))
    }
}

/// Ticks every rocket (`FireworkRocketEntity.tick`). Free ones fly and climb, attached ones stay
/// with their player; one with stars bursts on the block it meets, and any bursts on an entity.
/// `players` are the hitboxes of the players it can meet.
pub fn tick_fireworks(
    store: &mut EntityStore,
    blocks: &impl BlockGetter,
    players: &[(Uuid, AABB)],
) -> Tick {
    if !store.has_fireworks() {
        return Tick::default();
    }
    let kind = firework_type();
    let mut tick = Tick::default();
    for key in store.keys().to_vec() {
        let Some(data) = store.data_mut(key) else {
            continue;
        };
        if data.kind != kind || data.firework.is_none() {
            continue;
        }
        data.tick_count += 1;
        let angled = shot_at_angle(data);
        let owner = data.origin_owner;
        let state = data.firework.clone().unwrap();
        let flags = store.flags(key).unwrap_or_default();
        if flags.has(Flags::REMOVED) {
            continue;
        }
        let from = store.pos(key).unwrap_or_default();
        let mut vel = store.vel(key).unwrap_or_default();
        if !state.left_owner {
            // `Projectile.checkLeftOwner`
            let near = store.bbox(key).is_some_and(|area| {
                let area = area.expand_towards(vel).inflate(1.0, 1.0, 1.0);
                players
                    .iter()
                    .any(|(uuid, player)| owner == Some(*uuid) && player.intersects(area))
            });
            if !near && let Some(state) = store.data_mut(key).unwrap().firework.as_mut() {
                state.left_owner = true;
            }
        }
        let hit = if let Some(player) = state.attached {
            match players.iter().find(|(uuid, _)| *uuid == player) {
                Some((_, area)) => {
                    let at = Vec3::new(
                        (area.min.x + area.max.x) / 2.0,
                        area.min.y,
                        (area.min.z + area.max.z) / 2.0,
                    );
                    // The first tick has no last place to tell the player's speed from.
                    vel = if state.life > 0 {
                        at - from
                    } else {
                        Vec3::ZERO
                    };
                    store.set_pos(key, at);
                    store.set_vel(key, vel);
                    hit_ahead(store, key, blocks, players, at, vel)
                }
                None => {
                    store.flags_mut(key).unwrap().set(Flags::REMOVED, true);
                    continue;
                }
            }
        } else {
            if !angled {
                let speed_up = if flags.has(Flags::HORIZONTAL_COLLISION) {
                    1.0
                } else {
                    1.15
                };
                vel = Vec3::new(vel.x * speed_up, vel.y + 0.04, vel.z * speed_up);
            }
            let hit = hit_ahead(store, key, blocks, players, from, vel);
            physics::move_entity(store, key, vel, blocks);
            store.set_vel(key, vel);
            hit
        };
        let pos = store.pos(key).unwrap_or_default();
        if let Some(block) = hit {
            let source = store.data(key).map(Source::of);
            match block {
                Some(block) => game_event::post_block(
                    Event::ProjectileLand,
                    block,
                    source,
                    blocks.block_state(block[0], block[1], block[2]),
                ),
                None => game_event::post(Event::ProjectileLand, pos, source, None),
            }
        }
        if state.life == 0 {
            tick.launched.push(pos);
        }
        let state = store.data_mut(key).unwrap().firework.as_mut().unwrap();
        // Saturate so an externally clamped or pre-set age near `i32::MAX` cannot overflow.
        state.life = state.life.saturating_add(1);
        let blocked = hit.is_some_and(|block| block.is_none() || state.explosions > 0);
        if blocked || state.life > state.life_time {
            let (explosions, attached) = (state.explosions, state.attached);
            let by = owner.map(Source::new);
            game_event::post(Event::Explode, pos, by, None);
            store.flags_mut(key).unwrap().set(Flags::REMOVED, true);
            tick.bursts.push(Burst {
                key,
                pos,
                explosions,
                attached,
                owner,
            });
        }
    }
    tick
}

/// Whether nothing solid is between two points (`Level.clip` misses).
pub fn clear_path(blocks: &impl BlockGetter, from: Vec3, to: Vec3) -> bool {
    crate::arrow::block_on_path(blocks, from, to).is_none()
}

/// The damage a burst does to a living entity within five blocks: `5 + explosions * 2`, or none
/// for a rocket with no stars (vanilla `FireworkRocketEntity.dealExplosionDamage`).
pub fn burst_damage(explosions: u8) -> Option<f32> {
    (explosions > 0).then(|| 5.0 + f32::from(explosions) * 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Open;
    impl BlockGetter for Open {
        fn block_state(&self, _x: i32, y: i32, _z: i32) -> Option<u16> {
            ferrite_data::blocks::default_state(if y > 200 { "stone" } else { "air" })
        }
    }

    #[test]
    fn a_free_rocket_climbs_then_bursts_when_its_life_ends() {
        let mut store = EntityStore::default();
        let mut rng = Rng::new(7);
        let key = store.insert(new_firework(
            Vec3::new(0.5, 70.0, 0.5),
            1,
            2,
            None,
            &mut rng,
        ));
        let life_time = store
            .data(key)
            .unwrap()
            .firework
            .as_ref()
            .unwrap()
            .life_time;
        assert!((20..=31).contains(&life_time), "{life_time}");
        let mut burst = None;
        let mut last_y = 70.0;
        for tick in 1..=life_time + 1 {
            let result = tick_fireworks(&mut store, &Open, &[]);
            if let Some(found) = result.bursts.first() {
                burst = Some((tick, found.clone()));
                break;
            }
            let y = store.pos(key).unwrap().y;
            assert!(y > last_y, "it climbs every tick");
            last_y = y;
        }
        let (tick, found) = burst.expect("it bursts");
        assert_eq!(tick, life_time + 1);
        assert_eq!(found.explosions, 2);
        assert!(store.flags(key).unwrap().has(Flags::REMOVED));
        assert_eq!(burst_damage(2), Some(9.0));
        assert_eq!(burst_damage(0), None);
    }

    #[test]
    fn a_rocket_bursts_where_it_hits_a_block() {
        let mut store = EntityStore::default();
        let mut rng = Rng::new(1);
        let key = store.insert(new_firework(
            Vec3::new(0.5, 198.0, 0.5),
            3,
            1,
            None,
            &mut rng,
        ));
        let mut bursts = 0;
        for _ in 0..20 {
            bursts += tick_fireworks(&mut store, &Open, &[]).bursts.len();
            if bursts > 0 {
                break;
            }
        }
        assert_eq!(
            bursts, 1,
            "it hits the stone ceiling long before its life ends"
        );
        assert!(store.pos(key).unwrap().y < 201.0);
    }

    #[test]
    fn a_rocket_with_no_stars_presses_on_against_a_ceiling() {
        let mut store = EntityStore::default();
        let mut rng = Rng::new(1);
        let at = Vec3::new(0.5, 198.0, 0.5);
        let key = store.insert(new_firework(at, 1, 0, None, &mut rng));
        for _ in 0..20 {
            assert!(tick_fireworks(&mut store, &Open, &[]).bursts.is_empty());
        }
        assert!(store.pos(key).unwrap().y < 201.0);
    }

    #[test]
    fn a_rocket_bursts_on_the_mob_above_it() {
        let mut store = EntityStore::default();
        let mut rng = Rng::new(1);
        let pig = crate::mob::new_mob(
            crate::mob::MobKind::Pig,
            Vec3::new(0.5, 75.0, 0.5),
            &mut rng,
        );
        store.insert(pig);
        let at = Vec3::new(0.5, 70.0, 0.5);
        store.insert(new_firework(at, 3, 1, None, &mut rng));
        let burst = (0..20).find_map(|_| tick_fireworks(&mut store, &Open, &[]).bursts.pop());
        let burst = burst.expect("the pig is in its way");
        assert!((73.0..76.0).contains(&burst.pos.y), "{burst:?}");
    }

    #[test]
    fn an_attached_rocket_follows_its_player_and_bursts_on_schedule() {
        let player = Uuid::from_u128(5);
        let mut store = EntityStore::default();
        let mut rng = Rng::new(3);
        let at = Vec3::new(0.0, 70.0, 0.0);
        let key = store.insert(new_firework(at, 1, 0, Some(player), &mut rng));
        let life_time = store
            .data(key)
            .unwrap()
            .firework
            .as_ref()
            .unwrap()
            .life_time;
        let mut burst = None;
        for step in 1..=life_time + 1 {
            let x = f64::from(step);
            let body = [(player, AABB::new(x - 0.3, 70.0, -0.3, x + 0.3, 71.8, 0.3))];
            let tick = tick_fireworks(&mut store, &Open, &body);
            assert_eq!(tick.launched.len(), usize::from(step == 1));
            assert!((store.pos(key).unwrap().x - x).abs() < 1e-9);
            burst = tick.bursts.into_iter().next().map(|burst| (step, burst));
        }
        let (step, burst) = burst.expect("it bursts");
        assert_eq!((step, burst.attached), (life_time + 1, Some(player)));
    }
}
