//! What happens when the tick of a region panics. Its players, entities and blocks may be half
//! changed, so nothing of it is saved: its chunks, entities and players keep their last save, all
//! from before the panic. The other regions are saved as on any stop, and the server stops with a
//! report of the cause, as the official server does after an exception in a tick.

use std::cell::RefCell;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Once};

use ferrite_region::Lost;

use super::region::TickContext;

thread_local! {
    /// Where the last panic of this thread came from.
    static CAUSE: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Notes place and call stack of a panic on a region thread, for the report. The panic is still
/// printed as before.
pub fn record_causes() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let region_thread = std::thread::current()
                .name()
                .is_some_and(|name| name.starts_with("ferrite-region-"));
            if region_thread {
                let mut cause = String::new();
                if let Some(at) = info.location() {
                    let _ = writeln!(cause, "At: {at}");
                }
                let stack = std::backtrace::Backtrace::force_capture();
                let _ = write!(cause, "{stack}");
                CAUSE.with(|cell| {
                    if let Ok(mut cell) = cell.try_borrow_mut() {
                        *cell = Some(cause);
                    }
                });
            }
            before(info);
        }));
    });
}

/// The panics of a running server.
pub(super) struct Losses {
    /// Asks the server to stop, like `/stop`.
    stop: tokio::sync::watch::Sender<bool>,
    /// Where reports go; `None` writes none.
    reports: Option<PathBuf>,
    summaries: Mutex<Vec<String>>,
}

impl Losses {
    pub(super) fn new(stop: tokio::sync::watch::Sender<bool>, reports: Option<PathBuf>) -> Self {
        Self {
            stop,
            reports,
            summaries: Mutex::default(),
        }
    }

    /// What the scheduler of the world of `ctx` calls after a panic.
    pub(super) fn watcher(
        self: &Arc<Self>,
        ctx: &TickContext,
    ) -> impl Fn(&Lost) + Send + Sync + 'static {
        let losses = Arc::clone(self);
        let ctx = ctx.clone();
        move |lost| {
            // First of all: the next autosave must not write these chunks.
            if let Some(source) = &ctx.source {
                source.leave_unsaved(lost.clone());
            }
            // The panic may have happened under one of the locks all regions share. The others
            // have to live until they are saved.
            ctx.tracking.clear_poison();
            ctx.positions.clear_poison();
            ctx.rules.clear_poison();
            ctx.state.clear_poison();
            ctx.command_entities.clear_poison();
            ctx.trader_spawner.clear_poison();
            ctx.patrol_spawner.clear_poison();
            losses.report(&super::region::plugin_world_name(ctx.world_id), lost);
        }
    }

    fn report(&self, world: &str, lost: &Lost) {
        let place = match (lost.region, lost.bounds()) {
            (None, _) => "chat and player list".to_owned(),
            (Some(_), None) => format!("a region of {world}"),
            (Some(_), Some((from, to))) => format!(
                "the region of {world} from chunk {}, {} to {}, {}",
                from.0, from.1, to.0, to.1
            ),
        };
        let summary = format!("{place} panicked: {}", lost.message);
        let cause = CAUSE.with(RefCell::take).unwrap_or_default();
        let written = (self.reports.as_deref()).map(|dir| write_report(dir, &summary, &cause));
        match written {
            Some(Ok(path)) => tracing::error!(report = %path.display(), "{summary}"),
            Some(Err(error)) => tracing::error!(%error, "{summary}; no report written\n{cause}"),
            None => tracing::error!("{summary}\n{cause}"),
        }
        tracing::error!(
            "stopping the server; that region keeps its last save, everything else is saved now"
        );
        let mut summaries = self.summaries.lock().unwrap_or_else(|e| e.into_inner());
        summaries.push(summary);
        drop(summaries);
        let _ = self.stop.send(true);
    }

    /// Turns the result of the final save into an error when something had panicked, so that the
    /// process ends with one and a service manager starts it again.
    pub(super) fn result(&self, saved: Result<(), String>) -> Result<(), String> {
        let summaries = self.summaries.lock().unwrap_or_else(|e| e.into_inner());
        let mut problems = summaries.clone();
        problems.extend(saved.err());
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems.join("; "))
        }
    }
}

fn write_report(dir: &Path, summary: &str, cause: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let now = chrono::Local::now();
    let text = format!(
        "---- Ferrite Crash Report ----\nTime: {}\nVersion: {}\nDescription: {summary}\n\n{cause}\n",
        now.format("%Y-%m-%d %H:%M:%S"),
        env!("CARGO_PKG_VERSION"),
    );
    // Two regions can panic within a second.
    for n in 0.. {
        let mut name = format!("crash-{}-server", now.format("%Y-%m-%d_%H.%M.%S"));
        if n > 0 {
            let _ = write!(name, "-{n}");
        }
        let path = dir.join(name + ".txt");
        let file = std::fs::File::options()
            .write(true)
            .create_new(true)
            .open(&path);
        match file {
            Ok(mut file) => {
                std::io::Write::write_all(&mut file, text.as_bytes())?;
                return Ok(path);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists && n < 1000 => {}
            Err(error) => return Err(error),
        }
    }
    unreachable!("the loop ends by returning")
}

#[cfg(test)]
mod tests {
    use super::super::anvil::AnvilChunkSource;
    use super::super::global::GlobalRegion;
    use super::super::region::Region;
    use super::super::{Dimension, DimensionRegistry, RuntimeWorldCatalog, WorldId};
    use super::super::{entity_save, runtime_persist};
    use super::*;
    use ferrite_entity::{
        Rng,
        mob::{self, MobKind},
    };
    use ferrite_math::Vec3;
    use ferrite_region::{ChunkPos, Regionizer, Scheduler};

    /// Far enough apart for two regions.
    const BAD: ChunkPos = ChunkPos(0, 0);
    const GOOD: ChunkPos = ChunkPos(500, 0);

    async fn await_chunk(source: &Arc<AnvilChunkSource>, chunk: ChunkPos) {
        while source.get(chunk.0, chunk.1, 0).is_none() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }

    fn open(dir: &Path, fworld: bool) -> Option<Arc<AnvilChunkSource>> {
        let vanilla = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vanilla/26.3/generated");
        if !vanilla.join("reports/blocks.json").exists() {
            return None;
        }
        let registry = ferrite_world::RuntimeRegistry::load(vanilla).unwrap();
        Some(if fworld {
            AnvilChunkSource::with_fworld(
                dir.join("world.fworld"),
                Arc::new(registry),
                None,
                Dimension::Overworld,
                ferrite_world::BlobCompression::Lz4,
                [0, 65, 0],
            )
            .unwrap()
        } else {
            AnvilChunkSource::new(dir.to_path_buf(), registry)
        })
    }

    fn context(source: &Arc<AnvilChunkSource>) -> TickContext {
        let (signals, _) = tokio::sync::mpsc::unbounded_channel();
        TickContext {
            signals,
            tracking: Default::default(),
            positions: Default::default(),
            source: Some(Arc::clone(source)),
            dimension: Dimension::Overworld,
            dimensions: None,
            world_id: WorldId::Vanilla(Dimension::Overworld),
            raining: false,
            rules: Default::default(),
            spawn: [0.0, 65.0, 0.0],
            command_entities: Default::default(),
            state: Default::default(),
            trader_spawner: Default::default(),
            patrol_spawner: Default::default(),
            profiler: None,
            tree: None,
            hooks: None,
        }
    }

    async fn only_the_sound_region_is_saved(fworld: bool) {
        let dir = tempfile::tempdir().unwrap();
        let Some(source) = open(dir.path(), fworld) else {
            return;
        };
        let state = |name| u32::from(ferrite_data::blocks::default_state(name).unwrap());
        let (saved, unsaved) = (state("gold_block"), state("diamond_block"));
        for chunk in [BAD, GOOD] {
            await_chunk(&source, chunk).await;
            source.set_block(chunk.0 * 16, 70, 0, saved).unwrap();
        }
        source.flush_all().await.unwrap();

        let ctx = context(&source);
        let (stop, mut stopped) = tokio::sync::watch::channel(false);
        let reports = dir.path().join("crash-reports");
        let losses = Arc::new(Losses::new(stop, Some(reports.clone())));
        let scheduler = Scheduler::new(
            Regionizer::<Region>::default(),
            GlobalRegion::default(),
            1,
            |_| {},
            |_| {},
        );
        scheduler.on_panic(losses.watcher(&ctx));
        scheduler.add_chunks([BAD, GOOD]);
        for chunk in [GOOD, BAD] {
            let (source, tracking) = (Arc::clone(&source), Arc::clone(&ctx.tracking));
            let (done, ran) = tokio::sync::oneshot::channel();
            scheduler.schedule_at_chunk(chunk, move |region| {
                region.hold_chunk(chunk);
                let x = chunk.0 * 16;
                source.set_block(x, 70, 0, unsaved).unwrap();
                let at = Vec3::new(f64::from(x) + 8.5, 71.0, 8.5);
                let cow = mob::new_mob(MobKind::Cow, at, &mut Rng::default());
                region.entities.insert(cow);
                let _shared = tracking.lock().unwrap();
                assert!(chunk == GOOD, "half a change");
                let _ = done.send(());
            });
            // The sound region is through with its change; the other never says so.
            assert_eq!(ran.await.is_ok(), chunk == GOOD);
        }
        while !*stopped.borrow_and_update() {
            stopped.changed().await.unwrap();
        }
        assert!(ctx.tracking.lock().is_ok(), "other regions can go on");
        // An autosave before the server is down must not write it either.
        source.flush_all().await.unwrap();
        source.flush_chunk(BAD.0, BAD.1).await.unwrap();

        let world = WorldId::Vanilla(Dimension::Overworld);
        let dimensions =
            DimensionRegistry::with_source(Dimension::Overworld, Arc::clone(&source), [0, 65, 0]);
        let result = runtime_persist::persist_shutdown(
            [(world, scheduler.shutdown())].into_iter().collect(),
            Some(dir.path()),
            &dimensions,
            &RuntimeWorldCatalog::default(),
        )
        .await;
        result.clone().unwrap();
        let error = losses.result(result).unwrap_err();
        assert!(error.contains("half a change"), "{error}");
        drop((source, dimensions, ctx));

        let source = open(dir.path(), fworld).unwrap();
        for (chunk, block, cows) in [(BAD, saved, 0), (GOOD, unsaved, 1)] {
            await_chunk(&source, chunk).await;
            assert_eq!(source.block(chunk.0 * 16, 70, 0), Some(block), "{chunk:?}");
            let root = Dimension::Overworld.storage_root(dir.path());
            let entities = entity_save::load(&root, (chunk.0, chunk.1));
            assert_eq!(entities.len(), cows, "{chunk:?}");
        }
        let report = std::fs::read_dir(&reports).unwrap().next().unwrap();
        let report = std::fs::read_to_string(report.unwrap().path()).unwrap();
        assert!(report.contains("half a change"), "{report}");
    }

    #[tokio::test]
    async fn a_region_that_panicked_keeps_its_last_save_in_a_blob() {
        only_the_sound_region_is_saved(true).await;
    }

    #[tokio::test]
    async fn a_region_that_panicked_keeps_its_last_save_in_a_folder() {
        only_the_sound_region_is_saved(false).await;
    }

    #[test]
    fn a_stop_without_a_panic_reports_the_save() {
        let losses = Losses::new(tokio::sync::watch::channel(false).0, None);
        assert_eq!(losses.result(Ok(())), Ok(()));
        assert_eq!(losses.result(Err("full".into())), Err("full".into()));
    }
}
