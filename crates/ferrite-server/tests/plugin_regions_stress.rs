//! Regions merge and split while plugins, players and chunk loads keep all of them busy.
//!
//! A deadlock shows as a command without an answer or as a task that stands still. The order of
//! what happens comes from a seed, which every failure names:
//!
//! ```sh
//! FERRITE_STRESS_SEED=7 FERRITE_STRESS_SECONDS=1800 \
//!     cargo test -p ferrite-server --test plugin_regions_stress -- --nocapture
//! ```

mod common;

use std::time::{Duration, Instant};

use common::{Bot, Console};
use ferrite_protocol::packets::play::PlayerLoaded;

/// The chunk of the second region, see `RegionChecks`.
const FAR: i32 = 128;

fn setting(name: &str, otherwise: u64) -> u64 {
    std::env::var(name).map_or(otherwise, |value| {
        value.parse().unwrap_or_else(|_| panic!("{name}={value}"))
    })
}

struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        // SplitMix64
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (mixed ^ (mixed >> 31)) % sides
    }
}

/// Names the seed when the test fails, also when a helper panics.
struct Seed(u64);

impl Drop for Seed {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("run again with FERRITE_STRESS_SEED={}", self.0);
        }
    }
}

struct Stress {
    console: Console,
    bot: Bot,
}

impl Stress {
    async fn says(&mut self, command: &str, answer: &str) -> String {
        let said = Box::pin(self.console.run(command, answer));
        self.bot.during(said).await
    }

    async fn rests(&mut self, time: Duration) {
        self.bot.during(tokio::time::sleep(time)).await;
    }

    /// How often the regions of the two places became one or two so far.
    async fn turns(&mut self) -> u64 {
        let from = self.console.mark();
        let said = self
            .says("check regions_turns", "check regions_turns: ")
            .await;
        assert!(said.ends_with(": ok"), "{said}");
        let logs = self.console.logs.lock().unwrap();
        logs[from..]
            .iter()
            .find_map(|line| {
                line.split("regions changed ")
                    .nth(1)?
                    .split(' ')
                    .next()?
                    .parse()
                    .ok()
            })
            .expect("the number of changes")
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_waits_forever_while_regions_merge_and_split() {
    let seed = Seed(setting("FERRITE_STRESS_SEED", 1));
    let time = Duration::from_secs(setting("FERRITE_STRESS_SECONDS", 25));
    let mut dice = Dice(seed.0);
    let dir = tempfile::tempdir().unwrap();
    let mut console = Console::start(dir.path(), "world-plugin").await;
    console.run("forceload add 0 0", "force").await;
    console
        .run(&format!("forceload add {} 0", FAR * 16), "force")
        .await;
    for chunk in [0, FAR] {
        let corner = chunk * 16;
        let platform = format!("fill {corner} 100 0 {} 100 15 minecraft:stone", corner + 15);
        while !console.run(&platform, "").await.contains("filled") {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
    let mut bot = Bot::join(console.addr, "Bot").await;
    bot.until_spawned(1).await;
    bot.send(&PlayerLoaded).await;
    let mut stress = Stress { console, bot };
    stress.says("gamerule spawn_mobs false", "spawn_mobs").await;
    stress.says("tp Bot 8.5 101 8.5", "Teleported").await;
    stress
        .says("check regions_busy", "check regions_busy: ok")
        .await;

    let started = Instant::now();
    let (mut steps, mut changed) = (0u32, 0);
    while started.elapsed() < time || changed < 4 {
        // Whatever else happens, the two places meet and part in each round.
        for joined in [true, false] {
            for _ in 0..dice.roll(4) {
                step(&mut stress, &mut dice).await;
                steps += 1;
            }
            // Every other section between them is enough to make them neighbors.
            let verb = if joined { "add" } else { "remove" };
            for chunk in (32..FAR).step_by(32) {
                stress
                    .says(&format!("forceload {verb} {} 0", chunk * 16), "force")
                    .await;
            }
        }
        changed = stress.turns().await;
        assert!(
            started.elapsed() < time * 4 + Duration::from_secs(120),
            "only {changed} changes"
        );
    }
    eprintln!(
        "seed {}: {steps} steps, the regions changed {changed} times",
        seed.0
    );
    assert!(
        !stress.console.log().contains("timed out"),
        "{}",
        stress.console.log()
    );

    // The server stops in the middle of all that.
    let stopped = stress.console.mark();
    drop(stress.bot);
    stress.console.run("stop", "goodbye").await;
    stress.console.ended().await;
    let logs = stress.console.logs.lock().unwrap();
    let last = logs[stopped..].join("\n");
    assert!(!last.contains("panicked"), "{last}");
}

async fn step(stress: &mut Stress, dice: &mut Dice) {
    match dice.roll(5) {
        // The player goes from one region to the other and has its chunks loaded there.
        0 => {
            let x = if dice.roll(2) == 0 { 8 } else { FAR * 16 + 8 };
            stress
                .says(&format!("tp Bot {x}.5 101 8.5"), "Teleported")
                .await;
        }
        // To chunks that nobody made yet, which are a region of their own for a while.
        1 => {
            let (x, z) = (
                dice.roll(400) as i32 * 16 - 3200,
                dice.roll(400) as i32 * 16 + 1600,
            );
            stress
                .says(&format!("tp Bot {x} 150 {z}"), "Teleported")
                .await;
            let wait = Duration::from_millis(dice.roll(400));
            stress.rests(wait).await;
            stress.says("tp Bot 8.5 101 8.5", "Teleported").await;
        }
        2 => {
            let (x, z) = (
                dice.roll(200) as i32 * 16,
                -1600 - dice.roll(200) as i32 * 16,
            );
            stress
                .says(&format!("forceload add {x} {z}"), "force")
                .await;
            stress
                .says(&format!("forceload remove {x} {z}"), "force")
                .await;
        }
        3 => {
            let dimension = ["the_nether", "the_end"][dice.roll(2) as usize];
            let there = format!("execute in minecraft:{dimension} run tp Bot 8.5 101 8.5");
            stress.says(&there, "Teleported").await;
            let home = "execute in minecraft:overworld run tp Bot 8.5 101 8.5";
            stress.says(home, "Teleported").await;
        }
        _ => {
            let wait = Duration::from_millis(dice.roll(500));
            stress.rests(wait).await;
        }
    }
}
