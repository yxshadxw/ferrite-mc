//! Differences to vanilla found by running both servers side by side.
use super::sculk_tests::{quiet_place, state_of};
use super::tests::{loaded_source, test_player};
use super::{DamageKind, Region, RocketLaunch, mob};
use ferrite_entity::{EntityKey, mob::MobKind};
use ferrite_item::ItemStack;
use ferrite_math::Vec3;
use uuid::Uuid;

const WHO: Uuid = Uuid::from_u128(0x5A1E);

fn stack(name: &str) -> ItemStack {
    ItemStack::from_name(name).unwrap()
}

/// The shield's cooldown used to run below zero, after which it never blocked again; and it
/// blocked the moment it was raised.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shield_blocks_five_ticks_after_it_was_raised() {
    let source = loaded_source().await;
    let (mut region, ctx) = quiet_place(&source, &[]);
    let mut player = test_player(WHO, 900, [8.5, 64.0, 8.5], 0, &ctx);
    player.look.loading = 0;
    player.yaw = 0.0;
    player.pitch = 0.0;
    player
        .inventory
        .set(ferrite_inventory::OFFHAND, stack("minecraft:shield"));
    region.players.insert(WHO, player);
    for _ in 0..5 {
        region.tick(&ctx);
    }
    let front = [8.5, 64.0, 12.5];
    let guards = |region: &mut Region, from: [f64; 3]| {
        let player = region.players.get_mut(&WHO).unwrap();
        player.guard(from, DamageKind::Mob, None, 4.0)
    };
    region.players.get_mut(&WHO).unwrap().blocking = true;
    region.tick(&ctx);
    assert!(!guards(&mut region, front), "it is still going up");
    for _ in 0..6 {
        region.tick(&ctx);
    }
    assert!(guards(&mut region, front));
    assert!(!guards(&mut region, [8.5, 64.0, 4.5]), "from behind");
    let player = &region.players[&WHO];
    assert_eq!(player.shield_disabled, 0);
    // `BlocksAttacks.hurtBlockingItem`: 1 + the damage, from 3 on.
    let shield = player.inventory.get(ferrite_inventory::OFFHAND);
    assert_eq!(shield.damage(), 5);
    region.players.get_mut(&WHO).unwrap().lose_shield();
    region.players.get_mut(&WHO).unwrap().blocking = true;
    region.tick(&ctx);
    assert!(!guards(&mut region, front), "an axe disabled it");
}

/// `Player.hurtServer`: what a mob does to a player depends on the difficulty.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mobs_hurt_by_difficulty() {
    let source = loaded_source().await;
    let (mut region, ctx) = quiet_place(&source, &[]);
    let at = Vec3::new(9.5, 64.0, 8.5);
    let zombie = mob::new_mob(MobKind::Zombie, at, &mut region.rng);
    let zombie = region.entities.insert(zombie);
    for (difficulty, damage) in [(0, 0.0), (1, 3.0), (2, 4.0), (3, 6.0)] {
        let mut player = test_player(WHO, 900, [8.5, 64.0, 8.5], 0, &ctx);
        player.look.loading = 0;
        player.look.difficulty = Some(difficulty);
        region.players.insert(WHO, player);
        region.damage_player(WHO, 4.0, DamageKind::Mob, at, Some(zombie));
        let health = region.players[&WHO].survival.health;
        assert_eq!(20.0 - health, damage, "difficulty {difficulty}");
    }
}

fn rockets(region: &Region) -> Vec<EntityKey> {
    let keys = region.entities.keys().iter().copied();
    keys.filter(|&key| (region.entities.data(key)).is_some_and(|data| data.firework.is_some()))
        .collect()
}

/// Launches used to wait for another rocket to be there already.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_launched_rocket_flies_with_its_stars() {
    let source = loaded_source().await;
    let (mut region, ctx) = quiet_place(&source, &[]);
    let mut player = test_player(WHO, 900, [8.5, 64.0, 8.5], 0, &ctx);
    let rocket = stack("minecraft:firework_rocket");
    let at = Some([4.5, 64.15, 4.5]);
    player.firework_launches.push(RocketLaunch::of(&rocket, at));
    region.players.insert(WHO, player);
    region.tick(&ctx);
    let keys = rockets(&region);
    assert_eq!(keys.len(), 1);
    let data = region.entities.data(keys[0]).unwrap();
    assert_eq!(data.origin_owner, Some(WHO));
    assert_eq!(data.thrown_potion.as_ref(), Some(&rocket));
    let state = data.firework.clone().unwrap();
    assert!((20..=31).contains(&state.life_time), "{state:?}");
    let before = region.entities.pos(keys[0]).unwrap().y;
    region.tick(&ctx);
    assert!(region.entities.pos(keys[0]).unwrap().y > before);
}

/// A sign or skull that is gone takes its stored data along, however it went.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn block_data_goes_with_its_block() {
    let source = loaded_source().await;
    let at = [5, 64, 5];
    let (mut region, ctx) = quiet_place(&source, &[(at, state_of("oak_sign", &[]))]);
    let sign = ferrite_world::BlockEntity {
        type_id: ferrite_data::registries::id("minecraft:block_entity_type", "minecraft:sign")
            .unwrap() as u32,
        data: Default::default(),
    };
    let _ = source.update_block_entity(at[0], at[1], at[2], |slot| {
        *slot = Some(sign.clone());
        (true, ())
    });
    let there = || source.block_entity(at[0], at[1], at[2]).is_some();
    let put = |name: &str| {
        let state = u32::from(state_of(name, &[]));
        source.set_block(at[0], at[1], at[2], state).unwrap();
    };
    // Another sign keeps what is written on it.
    put("birch_sign");
    for _ in 0..4 {
        region.tick(&ctx);
    }
    assert!(there());
    put("stone");
    for _ in 0..4 {
        region.tick(&ctx);
    }
    assert!(!there());
}

/// `LightningRodBlock`: a bolt powers the rod for 8 ticks, and hurts the player beside it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bolt_powers_the_rod_and_hurts_players() {
    let source = loaded_source().await;
    let rod = [5, 64, 5];
    let (mut region, ctx) = quiet_place(&source, &[(rod, state_of("lightning_rod", &[]))]);
    let mut player = test_player(WHO, 900, [6.5, 64.0, 6.5], 0, &ctx);
    player.look.loading = 0;
    region.players.insert(WHO, player);
    let up = Vec3::new(5.5, 65.0, 5.5);
    (region.entities).insert(ferrite_entity::lightning::new_lightning(up));
    let mut lowest = 20.0_f32;
    let powered: Vec<bool> = (0..16)
        .map(|_| {
            region.tick(&ctx);
            lowest = lowest.min(region.players[&WHO].survival.health);
            let state = source.block(rod[0], rod[1], rod[2]).unwrap() as u16;
            crate::game::blocks::property(state, "powered") == Some("true")
        })
        .collect();
    assert!(powered[..3].contains(&true), "{powered:?}");
    assert!(!powered[15], "{powered:?}");
    // A bolt that flashes for long hits twice.
    assert!((4.0..=15.0).contains(&lowest), "{lowest}");
}

/// `SkeletonTrapGoal`: a player who comes close meets four skeletons on horses.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_skeleton_horse_trap_springs_near_a_player() {
    let source = loaded_source().await;
    let (mut region, ctx) = quiet_place(&source, &[]);
    let mut horse = mob::new_mob(
        MobKind::SkeletonHorse,
        Vec3::new(8.5, 64.0, 8.5),
        &mut region.rng,
    );
    horse.data.mob.as_mut().unwrap().lifetime = 1;
    let horse = region.entities.insert(horse);
    let count = |region: &Region, kind: MobKind| {
        let keys = region.entities.keys().iter();
        keys.filter(|&&key| mob::state(&region.entities, key).is_some_and(|m| m.kind == kind))
            .count()
    };
    region.tick(&ctx);
    assert_eq!(count(&region, MobKind::Skeleton), 0, "nobody is near");
    let player = test_player(WHO, 900, [8.5, 64.0, 14.5], 1, &ctx);
    region.players.insert(WHO, player);
    region.tick(&ctx);
    assert_eq!(count(&region, MobKind::Skeleton), 4);
    assert_eq!(count(&region, MobKind::SkeletonHorse), 4);
    let state = mob::state(&region.entities, horse).unwrap();
    assert!(state.lifetime == 0 && state.owner.is_some());
    // The bolt that comes with it is only for show.
    assert!(state.last_damage.is_none());
    let riders = (region.entities.keys().iter())
        .filter_map(|&key| {
            let data = region.entities.data(key)?;
            let skeleton = data.mob.as_ref()?.kind == MobKind::Skeleton;
            let helmet = data.equipment.get(ferrite_entity::EquipmentSlot::Head)?;
            assert_eq!(helmet.name(), Some("minecraft:iron_helmet"));
            crate::game::ride::vehicle_of(data.uuid).filter(|_| skeleton)
        })
        .count();
    assert_eq!(riders, 4);
}
