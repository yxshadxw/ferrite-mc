//! Times the per-tick entity passes on a flat stone floor: resting items, item pickup scans and
//! wandering sheep. Prints microseconds per tick and a checksum of the final state, so two
//! builds can be compared for speed and for identical results.
//!
//! `cargo run --release -p ferrite-entity --example entity_tick -- [ticks]`

use ferrite_entity::{EntityStore, Rng, ai, item, mob, physics::BlockGetter};
use ferrite_math::Vec3;
use ferrite_protocol::packets::play::ItemStack;
use std::hash::{Hash, Hasher};
use std::time::Instant;

struct Flat(u16);

impl BlockGetter for Flat {
    fn block_state(&self, _x: i32, y: i32, _z: i32) -> Option<u16> {
        Some(if y < 65 { self.0 } else { 0 })
    }
}

fn checksum(store: &EntityStore) -> u64 {
    #[allow(deprecated)]
    let mut hash = std::hash::SipHasher::new();
    for (i, data) in store.data_slice().iter().enumerate() {
        let (pos, vel) = (store.positions()[i], store.velocities()[i]);
        for v in [pos.x, pos.y, pos.z, vel.x, vel.y, vel.z] {
            v.to_bits().hash(&mut hash);
        }
        store.all_flags()[i].hash(&mut hash);
        data.tick_count.hash(&mut hash);
        if let Some(item) = &data.item {
            (item.age, item.pickup_delay).hash(&mut hash);
        }
        if let Some(mob) = &data.mob {
            (
                mob.health.to_bits(),
                mob.wander_timer,
                mob.path_len,
                &data.path[..usize::from(mob.path_len)],
            )
                .hash(&mut hash);
            (mob.wander_yaw.to_bits(), mob.moving, mob.no_action_time).hash(&mut hash);
        }
    }
    hash.finish()
}

fn time(name: &str, ticks: u32, store: &mut EntityStore, mut tick: impl FnMut(&mut EntityStore)) {
    let warm = ticks / 4;
    for _ in 0..warm {
        tick(store);
    }
    let start = Instant::now();
    for _ in 0..ticks {
        tick(store);
    }
    let micros = start.elapsed().as_secs_f64() * 1e6 / f64::from(ticks);
    println!("{name},{micros:.1},{:016x}", checksum(store));
}

fn main() {
    let ticks = std::env::args().nth(1).map_or(400, |n| n.parse().unwrap());
    let stone = ferrite_data::blocks::default_state("minecraft:stone").expect("stone");
    let world = Flat(stone);

    let mut rng = Rng::new(7);
    let mut items = EntityStore::default();
    let stack = ItemStack {
        count: 1,
        item_id: i32::from(ferrite_item::item_id("minecraft:stone").expect("stone")),
    };
    for x in 0..64 {
        for z in 0..64 {
            let at = Vec3::new(f64::from(x) + 0.5, 66.0, f64::from(z) + 0.5);
            let mut record = item::new_item(at, Vec3::ZERO, stack, &mut rng);
            record.data.item.as_mut().unwrap().pickup_delay = 32767;
            items.insert(record);
        }
    }
    time("items", ticks, &mut items, |store| {
        item::tick_items(store, &world, &mut rng);
    });

    let mut rng = Rng::new(9);
    let mut sheep = EntityStore::default();
    for x in 0..46 {
        for z in 0..46 {
            let at = Vec3::new(f64::from(x) * 2.0 + 0.5, 65.0, f64::from(z) * 2.0 + 0.5);
            sheep.insert(mob::new_mob(mob::MobKind::Sheep, at, &mut rng));
        }
    }
    let viewer = [Vec3::new(20.0, 65.0, 20.0)];
    time("sheep", ticks, &mut sheep, |store| {
        ai::tick(store, &world, &viewer, &mut rng);
    });
}
