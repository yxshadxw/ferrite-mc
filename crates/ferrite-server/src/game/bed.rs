//! Sleeping: the checks before a player may lie down (vanilla `ServerPlayer.startSleepInBed`),
//! where it stands up (`AbstractBedBlock.findStandUpPosition`), and how a world skips the night
//! (`SleepStatus`).

use std::collections::HashMap;

use ferrite_entity::physics::{self, BlockGetter};
use ferrite_math::AABB;
use ferrite_net::game::packet;
use ferrite_protocol::packets::play::SystemChat;
use uuid::Uuid;

use super::anvil::AnvilChunkSource;

/// A chunk source as the physics code reads it.
pub(super) struct Blocks<'a>(pub &'a AnvilChunkSource);

impl BlockGetter for Blocks<'_> {
    fn block_state(&self, x: i32, y: i32, z: i32) -> Option<u16> {
        self.0.block(x, y, z).and_then(|s| u16::try_from(s).ok())
    }
}

/// An overlay (action bar) message.
pub(super) fn overlay(key: &str, args: &[String]) -> ferrite_net::game::Outbound {
    let english = super::commands::translate_key(key, args).unwrap_or_else(|| key.to_owned());
    packet(&SystemChat {
        content: super::localize::component(key, args, &english),
        overlay: true,
    })
}

fn step(facing: &str) -> [i32; 2] {
    match facing {
        "north" => [0, -1],
        "south" => [0, 1],
        "west" => [-1, 0],
        _ => [1, 0],
    }
}

/// The top of a block's collision box, and the hazards `DismountHelper` avoids.
fn floor(blocks: &Blocks<'_>, at: [i32; 3]) -> Option<f64> {
    let top = |y: i32| {
        blocks
            .block_state(at[0], y, at[2])
            .map(|state| physics::shape_top(Some(state)))
    };
    let height = match top(at[1])? {
        Some(height) => height,
        None => top(at[1] - 1)?.filter(|h| *h >= 1.0)? - 1.0,
    };
    (height < 1.0).then_some(height)
}

fn dangerous(blocks: &Blocks<'_>, at: [i32; 3]) -> bool {
    blocks
        .block_state(at[0], at[1], at[2])
        .and_then(ferrite_data::blocks::state)
        .is_some_and(|(name, props)| {
            matches!(
                name,
                "minecraft:fire"
                    | "minecraft:soul_fire"
                    | "minecraft:lava"
                    | "minecraft:magma_block"
                    | "minecraft:cactus"
                    | "minecraft:sweet_berry_bush"
                    | "minecraft:wither_rose"
                    | "minecraft:powder_snow"
            ) || (name.ends_with("campfire") && props.contains(&("lit", "true")))
        })
}

/// `AbstractBedBlock.findStandUpPosition` for a player lying with the head at `head`.
pub(super) fn stand_up(
    source: &AnvilChunkSource,
    head: [i32; 3],
    facing: &str,
    yaw: f32,
) -> Option<[f64; 3]> {
    let blocks = Blocks(source);
    let [fx, fz] = step(facing);
    // `Direction.getClockWise`, turned around when the player looks that way.
    let [mut sx, mut sz] = [-fz, fx];
    // `Mth.sin` reads a table: an exact sine of 180 degrees is slightly negative and would
    // pick the other side.
    let angle = f64::from(yaw * (std::f32::consts::PI / 180.0));
    let (sin, cos) = (
        super::rust_gen::sin_table(angle),
        super::rust_gen::cos_table(angle),
    );
    if sx as f32 * -sin + sz as f32 * cos > 0.0 {
        [sx, sz] = [-sx, -sz];
    }
    let around = [
        [sx, sz],
        [sx - fx, sz - fz],
        [sx - fx * 2, sz - fz * 2],
        [-fx * 2, -fz * 2],
        [-sx - fx * 2, -sz - fz * 2],
        [-sx - fx, -sz - fz],
        [-sx, -sz],
        [-sx + fx, -sz + fz],
        [fx, fz],
        [sx + fx, sz + fz],
    ];
    let above = [[0, 0], [-fx, -fz]];
    let below = [head[0], head[1] - 1, head[2]];
    let bunk = blocks
        .block_state(below[0], below[1], below[2])
        .is_some_and(super::blocks::is_bed);
    let try_all = |from: [i32; 3], offsets: &[[i32; 2]], careful: bool| {
        offsets.iter().find_map(|[dx, dz]| {
            let at = [from[0] + dx, from[1], from[2] + dz];
            if careful && dangerous(&blocks, at) {
                return None;
            }
            let height = floor(&blocks, at)?;
            if careful && height <= 0.0 && dangerous(&blocks, [at[0], at[1] - 1, at[2]]) {
                return None;
            }
            let pos = [
                f64::from(at[0]) + 0.5,
                f64::from(at[1]) + height,
                f64::from(at[2]) + 0.5,
            ];
            let body = AABB::new(
                pos[0] - 0.3,
                pos[1],
                pos[2] - 0.3,
                pos[0] + 0.3,
                pos[1] + 1.8,
                pos[2] + 0.3,
            );
            physics::no_collision(&blocks, body).then_some(pos)
        })
    };
    [true, false].into_iter().find_map(|careful| {
        if bunk {
            try_all(head, &around, careful)
                .or_else(|| try_all(below, &around, careful))
                .or_else(|| try_all(head, &above, careful))
        } else {
            try_all(head, &around, careful).or_else(|| try_all(head, &above, careful))
        }
    })
}

/// `ServerPlayer.bedInRange`: three blocks around either half, two up and down.
pub(super) fn in_range(pos: [f64; 3], halves: [[i32; 3]; 2]) -> bool {
    halves.iter().any(|at| {
        (pos[0] - f64::from(at[0]) - 0.5).abs() <= 3.0
            && (pos[1] - f64::from(at[1])).abs() <= 2.0
            && (pos[2] - f64::from(at[2]) - 0.5).abs() <= 3.0
    })
}

#[derive(Debug, Clone, Copy)]
struct Sleeper {
    asleep: bool,
    /// Asleep for 100 ticks (`Player.isSleepingLongEnough`).
    deep: bool,
    seen: i64,
}

/// Who sleeps in one world (vanilla `SleepStatus`), gathered from all its regions.
#[derive(Debug, Clone, Default)]
pub struct SleepStatus {
    players: HashMap<Uuid, Sleeper>,
    /// Active and sleeping players at the last announcement.
    counted: (usize, usize),
    /// Goes up with every skipped night, so that each region wakes its own players.
    pub nights: u64,
}

/// A player no region reported for this long has left the world.
const STALE_TICKS: i64 = 40;

/// How often an awake player is reported while nothing about it changes.
pub const REPORT_TICKS: i64 = 10;

impl SleepStatus {
    /// Takes in one player; `asleep` is how long it has slept, `None` when it is awake.
    pub fn report(&mut self, player: Uuid, spectator: bool, asleep: Option<u16>, now: i64) {
        if spectator {
            self.players.remove(&player);
            return;
        }
        self.players.insert(
            player,
            Sleeper {
                asleep: asleep.is_some(),
                deep: asleep.is_some_and(|ticks| ticks >= 100),
                seen: now,
            },
        );
    }

    /// `SleepStatus.update`: `(sleeping, needed)` when there is something new to tell.
    pub fn update(&mut self, percentage: i32, now: i64) -> Option<(usize, usize)> {
        self.players
            .retain(|_, p| (now - p.seen).abs() <= STALE_TICKS);
        let active = self.players.len();
        let asleep = self.players.values().filter(|p| p.asleep).count();
        let before = std::mem::replace(&mut self.counted, (active, asleep));
        ((before.1 > 0 || asleep > 0) && before != self.counted && percentage <= 100)
            .then(|| (asleep, needed(active, percentage)))
    }

    /// Whether enough players have slept long enough to skip the night.
    pub fn deep_enough(&self, percentage: i32) -> bool {
        let deep = self.players.values().filter(|p| p.deep).count();
        deep >= needed(self.players.len(), percentage)
    }

    /// `ServerLevel.wakeUpAllPlayers`.
    pub fn skip_night(&mut self) {
        self.nights += 1;
        for player in self.players.values_mut() {
            player.asleep = false;
            player.deep = false;
        }
        self.counted.1 = 0;
    }
}

/// `SleepStatus.sleepersNeeded`.
fn needed(active: usize, percentage: i32) -> usize {
    (active * percentage.max(0) as usize).div_ceil(100).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_night_is_skipped_once_enough_players_slept_long_enough() {
        let mut status = SleepStatus::default();
        let ids: Vec<_> = (1..=4).map(Uuid::from_u128).collect();
        for &id in &ids[..3] {
            status.report(id, false, None, 0);
        }
        status.report(ids[3], true, None, 0);
        assert_eq!(status.update(50, 0), None, "nobody sleeps");
        status.report(ids[0], false, Some(1), 1);
        assert_eq!(status.update(50, 1), Some((1, 2)));
        assert_eq!(status.update(50, 1), None, "told once");
        status.report(ids[0], false, Some(100), 2);
        assert!(!status.deep_enough(50));
        status.report(ids[1], false, Some(100), 2);
        assert_eq!(status.update(50, 2), Some((2, 2)));
        assert!(status.deep_enough(50) && !status.deep_enough(101));
        status.skip_night();
        assert_eq!(status.update(50, 2), None, "waking is not announced");
        // Players that left no longer count.
        status.report(ids[0], false, Some(1), 100);
        assert_eq!(status.update(100, 100), Some((1, 1)));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn sleepers_stand_up_beside_the_bed_away_from_walls() {
        let source = AnvilChunkSource::new_memory();
        while source.get(0, 0, 0).is_none() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let stone = u32::from(ferrite_data::blocks::default_state("stone").unwrap());
        for x in 0..16 {
            for z in 0..16 {
                source.set_block(x, 63, z, stone).unwrap();
                for y in 64..67 {
                    source.set_block(x, y, z, 0).unwrap();
                }
            }
        }
        // The head points north; the clockwise side is east.
        assert_eq!(
            stand_up(&source, [8, 64, 8], "north", 180.0),
            Some([9.5, 64.0, 8.5])
        );
        for z in 0..16 {
            source.set_block(9, 65, z, stone).unwrap();
        }
        assert_eq!(
            stand_up(&source, [8, 64, 8], "north", 180.0),
            Some([8.5, 64.0, 10.5])
        );
        assert!(in_range([8.5, 64.0, 12.4], [[8, 64, 8], [8, 64, 9]]));
        assert!(!in_range([8.5, 66.1, 8.5], [[8, 64, 8], [8, 64, 9]]));
    }
}
