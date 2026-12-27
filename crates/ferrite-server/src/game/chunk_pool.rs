//! The threads that generate, load and encode chunks. Work a player or the world is waiting for
//! with everything it needs already there (encoding a finished chunk, relighting) overtakes the
//! chunks around a joining player, and those overtake the rest of the view: a join storm queues
//! hundreds of chunks, and in one line a finished chunk waited for all of them.
//!
//! On Windows the threads run below normal priority, so with every core generating the ticks, the
//! network and the logins still get one at once. On an otherwise idle machine that costs nothing.
//! When other programs use every core, Windows gives such threads next to no time, so a watchdog
//! raises them to normal priority as soon as a job takes suspiciously long.
//!
//! Elsewhere they keep the normal priority. On Linux ticks were no shorter with the threads at
//! nice 5, but next to other busy programs a joining player waited more than twice as long for
//! chunks, and a process without privileges cannot undo a nice value once it starves.

#[cfg(any(windows, test))]
use std::time::Duration;
use std::{
    sync::{
        OnceLock,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    time::Instant,
};

use crossbeam::channel::{Receiver, Sender, unbounded};

type Job = Box<dyn FnOnce() + Send>;

/// Which jobs go first; the order of the variants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Urgency {
    /// Short work on chunks that exist.
    Ready,
    /// The chunks a player stands in and next to.
    Near,
    Far,
}

const LEVELS: usize = 3;

/// One queue per [`Urgency`], and a token for every queued job to wait for.
struct Queues {
    jobs: [(Sender<Job>, Receiver<Job>); LEVELS],
    tokens: (Sender<()>, Receiver<()>),
}

impl Queues {
    fn new() -> Self {
        Self {
            jobs: std::array::from_fn(|_| unbounded()),
            tokens: unbounded(),
        }
    }

    fn push(&self, urgency: Urgency, job: Job) {
        // Neither fails: `self` holds the receivers.
        let _ = self.jobs[urgency as usize].0.send(job);
        let _ = self.tokens.0.send(());
    }

    /// The most urgent job, waiting for one if there is none.
    fn pop(&self) -> Option<Job> {
        self.tokens.1.recv().ok()?;
        // A token is sent after its job, and whoever takes a token takes one job, so there is one
        // for this thread. Looking again finds it when others took and added jobs meanwhile.
        loop {
            let job = self.jobs.iter().find_map(|(_, jobs)| jobs.try_recv().ok());
            if job.is_some() {
                return job;
            }
            std::hint::spin_loop();
        }
    }
}

/// What the watchdog looks at. Times are milliseconds since `epoch` and never 0.
struct Watch {
    epoch: Instant,
    /// Jobs queued or running. A thread can starve before it even takes one.
    open: AtomicUsize,
    /// When a job last finished, or was queued with no other open.
    progress: AtomicU64,
    /// When each worker started its job; 0 without one.
    started: Box<[AtomicU64]>,
}

/// How long a job may take before its thread counts as starved. Even the first chunks of an area,
/// which build the terrain around them, take a fraction of this.
// Only the Windows watchdog asks; elsewhere the threads are not lowered.
#[cfg(any(windows, test))]
const STARVED_AFTER: Duration = Duration::from_secs(1);

impl Watch {
    fn new(workers: usize) -> Self {
        Self {
            epoch: Instant::now(),
            open: AtomicUsize::new(0),
            progress: AtomicU64::new(1),
            started: (0..workers).map(|_| AtomicU64::new(0)).collect(),
        }
    }

    fn millis(&self, now: Instant) -> u64 {
        now.duration_since(self.epoch).as_millis() as u64 + 1
    }

    fn queue(&self) {
        if self.open.fetch_add(1, Ordering::Relaxed) == 0 {
            let now = self.millis(Instant::now());
            self.progress.store(now, Ordering::Relaxed);
        }
    }

    fn start(&self, worker: usize) {
        self.started[worker].store(self.millis(Instant::now()), Ordering::Relaxed);
    }

    fn finish(&self, worker: usize) {
        self.started[worker].store(0, Ordering::Relaxed);
        let now = self.millis(Instant::now());
        self.progress.store(now, Ordering::Relaxed);
        self.open.fetch_sub(1, Ordering::Relaxed);
    }

    #[cfg(any(windows, test))]
    fn idle(&self) -> bool {
        self.open.load(Ordering::Relaxed) == 0
    }

    /// Whether at `now` some job has been running for [`STARVED_AFTER`], or there are jobs and
    /// none finished for as long.
    #[cfg(any(windows, test))]
    fn starved(&self, now: Instant) -> bool {
        let now = self.millis(now);
        let long_ago = |at: &AtomicU64| {
            let at = at.load(Ordering::Relaxed);
            at != 0 && now.saturating_sub(at) >= STARVED_AFTER.as_millis() as u64
        };
        !self.idle() && (long_ago(&self.progress) || self.started.iter().any(long_ago))
    }
}

/// Runs `job` on the chunk threads.
pub(super) fn spawn(urgency: Urgency, job: impl FnOnce() + Send + 'static) {
    static QUEUES: OnceLock<Queues> = OnceLock::new();
    static WATCH: OnceLock<Watch> = OnceLock::new();
    static STARTED: OnceLock<()> = OnceLock::new();
    let workers = || {
        std::thread::available_parallelism()
            .map_or(2, |n| n.get())
            .clamp(2, 16)
    };
    let queues = QUEUES.get_or_init(Queues::new);
    let watch = WATCH.get_or_init(|| Watch::new(workers()));
    STARTED.get_or_init(|| {
        let threads: Vec<_> = (0..watch.started.len())
            .filter_map(|i| {
                std::thread::Builder::new()
                    .name(format!("ferrite-chunk-gen-{i}"))
                    .spawn(move || {
                        priority::lower_own();
                        loop {
                            if let Some(job) = queues.pop() {
                                watch.start(i);
                                job();
                                watch.finish(i);
                            }
                        }
                    })
                    .ok()
            })
            .collect();
        priority::watch(watch, threads);
    });
    watch.queue();
    queues.push(urgency, Box::new(job));
}

#[cfg(windows)]
mod priority {
    use super::Watch;
    use std::{
        ffi::c_void,
        os::windows::io::AsRawHandle as _,
        thread::JoinHandle,
        time::{Duration, Instant},
    };

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThread() -> *mut c_void;
        fn SetThreadPriority(thread: *mut c_void, priority: i32) -> i32;
    }
    const BELOW_NORMAL: i32 = -1;
    const NORMAL: i32 = 0;

    /// Whatever kept the cores busy is likely still there when the next job comes.
    const RAISED_FOR: Duration = Duration::from_secs(30);

    /// Puts the calling thread behind the threads of normal priority.
    pub(super) fn lower_own() {
        // SAFETY: the pseudo handle of the calling thread is always valid.
        unsafe { SetThreadPriority(GetCurrentThread(), BELOW_NORMAL) };
    }

    /// Raises all the threads when one starves, since the others may wait for what it holds, and
    /// lowers them again when that is a while ago and there are no jobs.
    pub(super) fn watch(watch: &'static Watch, threads: Vec<JoinHandle<()>>) {
        let set = move |priority| {
            for thread in &threads {
                // SAFETY: the join handle keeps the thread's handle open.
                unsafe { SetThreadPriority(thread.as_raw_handle().cast(), priority) };
            }
        };
        let _ = std::thread::Builder::new()
            .name("ferrite-chunk-watch".into())
            .spawn(move || {
                let mut raised: Option<Instant> = None;
                loop {
                    std::thread::sleep(Duration::from_millis(250));
                    let now = Instant::now();
                    if watch.starved(now) {
                        if raised.replace(now).is_none() {
                            set(NORMAL);
                        }
                    } else if raised.is_some_and(|at| now - at >= RAISED_FOR) && watch.idle() {
                        set(BELOW_NORMAL);
                        raised = None;
                    }
                }
            });
    }
}

#[cfg(not(windows))]
mod priority {
    pub(super) fn lower_own() {}

    pub(super) fn watch(_: &'static super::Watch, _: Vec<std::thread::JoinHandle<()>>) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn urgent_jobs_overtake_queued_ones_and_the_rest_keep_their_order() {
        let queues = Queues::new();
        let ran = Arc::new(Mutex::new(Vec::new()));
        for (name, urgency) in [
            ("far 1", Urgency::Far),
            ("near 1", Urgency::Near),
            ("far 2", Urgency::Far),
            ("ready", Urgency::Ready),
            ("near 2", Urgency::Near),
        ] {
            let ran = Arc::clone(&ran);
            queues.push(urgency, Box::new(move || ran.lock().unwrap().push(name)));
        }
        for _ in 0..5 {
            queues.pop().unwrap()();
        }
        assert_eq!(
            *ran.lock().unwrap(),
            ["ready", "near 1", "near 2", "far 1", "far 2"]
        );
    }

    #[test]
    fn jobs_that_get_nowhere_count_as_starved() {
        let watch = Watch::new(2);
        let later = |ms| Instant::now() + Duration::from_millis(ms);
        assert!(!watch.starved(later(5_000)), "no job, nobody starves");
        watch.queue();
        assert!(!watch.starved(later(100)));
        assert!(watch.starved(later(1_500)), "nobody takes the job");
        watch.start(1);
        assert!(watch.starved(later(1_500)), "it does not finish");
        watch.finish(1);
        assert!(!watch.starved(later(5_000)));
    }

    /// Lowered threads made joins next to other busy programs more than twice as slow.
    #[cfg(target_os = "linux")]
    #[test]
    fn chunk_threads_keep_the_priority_of_the_server() {
        // Field 19 of the thread's stat, counted from the end of the name in parentheses.
        fn nice() -> i32 {
            let stat = std::fs::read_to_string("/proc/thread-self/stat").unwrap();
            let fields = stat.rsplit_once(')').unwrap().1;
            fields.split_whitespace().nth(16).unwrap().parse().unwrap()
        }
        let (tx, rx) = std::sync::mpsc::channel();
        spawn(Urgency::Ready, move || tx.send(nice()).unwrap());
        assert_eq!(rx.recv().unwrap(), nice());
    }

    #[test]
    fn every_job_runs_once_on_the_pool() {
        let (tx, rx) = std::sync::mpsc::channel();
        for i in 0..300 {
            let tx = tx.clone();
            let urgency = [Urgency::Ready, Urgency::Near, Urgency::Far][i % 3];
            spawn(urgency, move || tx.send(i).unwrap());
        }
        drop(tx);
        let mut seen: Vec<usize> = rx.iter().collect();
        seen.sort_unstable();
        assert!(seen.into_iter().eq(0..300));
    }
}
