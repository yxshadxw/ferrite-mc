//! Workers are only woken for work; nothing may wait for a wake-up that never comes.
use ferrite_region::{ChunkPos, RegionData, Regionizer, Scheduler, SchedulerConfig, SectionPos};
use std::collections::HashSet;
use std::sync::mpsc;
use std::time::{Duration, Instant};

const SOON: Duration = Duration::from_secs(10);

#[derive(Default)]
struct Ticks(usize);
impl RegionData for Ticks {
    fn merge(&mut self, other: Self) {
        self.0 += other.0;
    }
    fn split(&mut self, _: &HashSet<SectionPos>) -> Self {
        Self::default()
    }
}

fn scheduler(threads: usize, period: Duration) -> Scheduler<Ticks, usize> {
    Scheduler::with_config(
        Regionizer::new(0, 1),
        0,
        SchedulerConfig {
            threads,
            period,
            ..SchedulerConfig::default()
        },
        |region: &mut Ticks| region.0 += 1,
        |global| *global += 1,
    )
}

/// The period is so long that a second tick would be too late.
#[test]
fn an_immediate_task_does_not_wait_for_the_next_tick() {
    let scheduler = scheduler(2, Duration::from_secs(3600));
    let (here, next) = (ChunkPos(0, 0), ChunkPos(1, 0));
    let (started, has_started) = mpsc::channel();
    let (go_on, may_go_on) = mpsc::channel::<()>();
    // Runs in the region's first tick.
    scheduler.schedule_at_chunk(here, move |_| {
        started.send(()).unwrap();
        may_go_on.recv().unwrap();
    });
    scheduler.add_chunk(here);
    has_started.recv_timeout(SOON).unwrap();
    let (tx, rx) = mpsc::channel();
    let during = tx.clone();
    scheduler.schedule_immediate_at_chunk(here, move |_| during.send("during").unwrap());
    // A new region beside the busy one merges with it after the tick and brings its task along.
    scheduler.add_chunk(next);
    let merged = tx.clone();
    scheduler.schedule_immediate_at_chunk(next, move |_| merged.send("merged").unwrap());
    assert!(rx.recv_timeout(Duration::from_millis(30)).is_err());
    go_on.send(()).unwrap();
    let mut ran = [
        rx.recv_timeout(SOON).unwrap(),
        rx.recv_timeout(SOON).unwrap(),
    ];
    ran.sort_unstable();
    assert_eq!(ran, ["during", "merged"]);
    // And from a region at rest.
    scheduler.schedule_immediate_at_chunk(here, move |_| tx.send("rest").unwrap());
    assert_eq!(rx.recv_timeout(SOON).unwrap(), "rest");
}

/// Whichever worker waits for the next deadline may be the one that gets a long task.
#[test]
fn other_regions_tick_on_time_while_a_worker_is_busy() {
    let scheduler = scheduler(3, Duration::from_millis(5));
    let far: Vec<_> = (0..4).map(|n| ChunkPos(n * 100, 0)).collect();
    scheduler.add_chunks(far.iter().copied());
    for round in 0..40 {
        let (release, released) = mpsc::channel::<()>();
        let (started, has_started) = mpsc::channel();
        scheduler.schedule_immediate_at_chunk(far[round % 4], move |_| {
            started.send(()).unwrap();
            let _ = released.recv();
        });
        has_started.recv_timeout(SOON).unwrap();
        let (tx, rx) = mpsc::channel();
        let global = tx.clone();
        scheduler.schedule_global(move |_| global.send(()).unwrap());
        for (n, &chunk) in far.iter().enumerate() {
            if n != round % 4 {
                let tx = tx.clone();
                scheduler.schedule_at_chunk(chunk, move |_| tx.send(()).unwrap());
            }
        }
        let asked = Instant::now();
        for _ in 0..4 {
            rx.recv_timeout(SOON).unwrap();
        }
        assert!(asked.elapsed() < SOON / 2);
        drop(release);
    }
}
