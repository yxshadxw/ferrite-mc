//! The threads that generate, load and encode chunks. Work a player or the world is waiting for
//! with everything it needs already there (encoding a finished chunk, relighting) overtakes the
//! chunks around a joining player, and those overtake the rest of the view: a join storm queues
//! hundreds of chunks, and in one line a finished chunk waited for all of them.
//!
//! On Windows the server runs above normal priority (see `main`) and these threads at normal: with
//! every core generating, the ticks, the network and the logins still get one at once, and other
//! programs and the generation share the cores evenly. Below normal priority they got next to no
//! time while other programs used every core, and players waited seconds for chunks.
//!
//! Elsewhere they keep the priority of the server. On Linux ticks were no shorter with the threads
//! at nice 5, but next to other busy programs a joining player waited more than twice as long for
//! chunks, and a process without privileges cannot undo a nice value once it starves.

use std::sync::OnceLock;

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

/// Runs `job` on the chunk threads.
pub(super) fn spawn(urgency: Urgency, job: impl FnOnce() + Send + 'static) {
    static QUEUES: OnceLock<Queues> = OnceLock::new();
    static STARTED: OnceLock<()> = OnceLock::new();
    let queues = QUEUES.get_or_init(Queues::new);
    STARTED.get_or_init(|| {
        let workers = std::thread::available_parallelism()
            .map_or(2, |n| n.get())
            .clamp(2, 16);
        for i in 0..workers {
            let _ = std::thread::Builder::new()
                .name(format!("ferrite-chunk-gen-{i}"))
                .spawn(move || {
                    #[cfg(windows)]
                    priority::share_with_other_programs();
                    loop {
                        if let Some(job) = queues.pop() {
                            job();
                        }
                    }
                });
        }
    });
    queues.push(urgency, Box::new(job));
}

#[cfg(windows)]
mod priority {
    use std::ffi::c_void;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn GetPriorityClass(process: *mut c_void) -> u32;
        fn GetCurrentThread() -> *mut c_void;
        fn SetThreadPriority(thread: *mut c_void, priority: i32) -> i32;
    }
    const ABOVE_NORMAL_CLASS: u32 = 0x8000;

    /// The thread priority that, in a process of `class`, ranks with the normal threads of a normal
    /// process. A class somebody chose for the server is left alone.
    pub(super) fn normal_in(class: u32) -> i32 {
        // The class starts at 10, and normal programs run at 8.
        if class == ABOVE_NORMAL_CLASS { -2 } else { 0 }
    }

    /// Takes the calling thread out of the raised priority of the server.
    pub(super) fn share_with_other_programs() {
        // SAFETY: the pseudo handles of the calling process and thread are always valid.
        unsafe {
            let priority = normal_in(GetPriorityClass(GetCurrentProcess()));
            SetThreadPriority(GetCurrentThread(), priority);
        }
    }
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

    /// Threads below the other programs got no time next to busy ones, and chunks stopped for
    /// seconds.
    #[cfg(windows)]
    #[test]
    fn chunk_threads_never_rank_below_other_programs() {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentThread() -> *mut std::ffi::c_void;
            fn GetThreadPriority(thread: *mut std::ffi::c_void) -> i32;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        spawn(Urgency::Ready, move || {
            // SAFETY: the pseudo handle of the calling thread is always valid.
            tx.send(unsafe { GetThreadPriority(GetCurrentThread()) })
                .unwrap();
        });
        // Tests run in a process of the normal class (0x20), the server in the one above.
        assert_eq!(rx.recv().unwrap(), 0);
        assert_eq!(priority::normal_in(0x20), 0);
        assert_eq!(10 + priority::normal_in(0x8000), 8);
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
