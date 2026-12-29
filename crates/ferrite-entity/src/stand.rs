//! Living things without a will of their own, armor stands and mannequins: they fall, drift and
//! slide, and carts push them (`LivingEntity.aiStep` and `ArmorStand`).

use ferrite_math::Vec3;
use uuid::Uuid;

use crate::EntityKey;
use crate::physics::{self, BlockGetter};
use crate::store::{EntityStore, Flags};

/// `Attributes.GRAVITY`.
const GRAVITY: f64 = 0.08;

pub fn is_stand(kind: u16) -> bool {
    matches!(
        ferrite_data::entity_props::get(kind).key,
        "minecraft:armor_stand" | "minecraft:mannequin"
    )
}

/// Moves every stand by a tick, apart from those `rides` says sit on something.
pub fn tick_stands(
    store: &mut EntityStore,
    blocks: &impl BlockGetter,
    rides: &impl Fn(Uuid) -> bool,
) {
    let mut dense = 0;
    while dense < store.len() {
        let key = store.keys()[dense];
        dense += 1;
        let data = store.data(key).unwrap();
        // One without a size is a marker (`ArmorStand.hasPhysics`).
        if data.mob.is_some() || !is_stand(data.kind) || data.width == 0.0 || rides(data.uuid) {
            continue;
        }
        let flags = store.flags(key).unwrap();
        if flags.has(Flags::REMOVED) || flags.has(Flags::NO_GRAVITY) {
            continue;
        }
        tick_stand(store, key, blocks);
    }
}

fn tick_stand(store: &mut EntityStore, key: EntityKey, blocks: &impl BlockGetter) {
    let mannequin = store.data(key).unwrap().height > 1.976;
    let step = if mannequin { 0.6 } else { 0.0 };
    let start = store.pos(key).unwrap();
    let bounds = store.bbox(key).unwrap();
    let (water, lava) = physics::fluid_heights(blocks, bounds);
    let vel = store.vel(key).unwrap();
    let vel = physics::drift_at(blocks, bounds, vel, water, lava);
    // `LivingEntity.aiStep`: the slowest crawl is none.
    let crawl = |speed: f64| if speed.abs() < 0.003 { 0.0 } else { speed };
    let vel = Vec3::new(crawl(vel.x), crawl(vel.y), crawl(vel.z));
    let falling = vel.y <= 0.0;
    let on_ground = store.flags(key).unwrap().has(Flags::ON_GROUND);
    let below = physics::carrying_pos(blocks, bounds, start, Vec3::ZERO, physics::BELOW);
    store.set_vel(key, vel);
    physics::move_entity_with_step(store, key, vel, blocks, step);
    let mut vel = store.vel(key).unwrap();
    if water > 0.0 || lava > 0.0 {
        let shallow = water <= 0.0 && lava <= 0.4;
        if water > 0.0 {
            let drag = f64::from(0.8_f32);
            vel = Vec3::new(vel.x * drag, sink(vel.y * drag, falling), vel.z * drag);
        } else if shallow {
            let y = sink(vel.y * f64::from(0.8_f32), falling);
            vel = Vec3::new(vel.x * 0.5, y, vel.z * 0.5);
        } else {
            vel = vel * 0.5;
        }
        if water <= 0.0 {
            vel.y -= GRAVITY / 4.0;
        }
        // `LivingEntity.jumpOutOfFluid`.
        if store.flags(key).unwrap().has(Flags::HORIZONTAL_COLLISION) {
            let end = store.pos(key).unwrap();
            let up = Vec3::new(vel.x, vel.y + f64::from(0.6_f32) - end.y + start.y, vel.z);
            let ahead = store.bbox(key).unwrap().move_by(up);
            if physics::no_collision(blocks, ahead)
                && physics::fluid_heights(blocks, ahead) == (0.0, 0.0)
            {
                vel.y = f64::from(0.3_f32);
            }
        }
    } else {
        let friction = if on_ground {
            physics::friction(blocks, below) as f32
        } else {
            1.0
        };
        let slide = f64::from(friction * 0.91_f32);
        vel = Vec3::new(
            vel.x * slide,
            (vel.y - GRAVITY) * f64::from(0.98_f32),
            vel.z * slide,
        );
    }
    store.set_vel(key, vel);
    physics::touch_blocks(store, key, start, blocks);
}

/// `LivingEntity.getFluidFallingAdjustedMovement`.
fn sink(speed: f64, falling: bool) -> f64 {
    let slower = speed - GRAVITY / 16.0;
    if falling && (speed - 0.005).abs() >= 0.003 && slower.abs() < 0.003 {
        -0.003
    } else {
        slower
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::tests::TestWorld;

    fn stand(at: Vec3) -> (EntityStore, EntityKey) {
        let mut store = EntityStore::default();
        let record = crate::non_mob::new_non_mob("minecraft:armor_stand", at, 0.0).unwrap();
        let key = store.insert(record);
        (store, key)
    }

    #[test]
    fn a_stand_falls_and_rests() {
        let world = TestWorld::flat(64);
        let (mut store, key) = stand(Vec3::new(0.5, 66.0, 0.5));
        tick_stands(&mut store, &world, &|_| false);
        let pull = -GRAVITY * f64::from(0.98_f32);
        assert_eq!(store.pos(key).unwrap().y, 66.0);
        assert_eq!(store.vel(key).unwrap().y, pull);
        for _ in 0..20 {
            tick_stands(&mut store, &world, &|_| false);
        }
        assert_eq!(store.pos(key).unwrap().y, 64.0);
        assert_eq!(store.vel(key).unwrap().y, pull);
    }

    #[test]
    fn one_that_rides_or_floats_stays() {
        let world = TestWorld::flat(64);
        let (mut store, key) = stand(Vec3::new(0.5, 66.0, 0.5));
        tick_stands(&mut store, &world, &|_| true);
        assert_eq!(store.vel(key).unwrap(), Vec3::ZERO);
        store.flags_mut(key).unwrap().set(Flags::NO_GRAVITY, true);
        tick_stands(&mut store, &world, &|_| false);
        assert_eq!(store.vel(key).unwrap(), Vec3::ZERO);
    }
}
