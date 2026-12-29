//! Runs what plugins schedule at a chunk on the region that owns the chunk.

use std::cell::RefCell;
use std::sync::Arc;

use ferrite_region::{ChunkPos, Handle, RegionId};
use uuid::Uuid;

use super::plugin_types::{RegionTask, ServerHooks, default_world_id};
use super::region::{GlobalRegion, Region};
use super::{Dimension, WorldId, Worlds};

/// The region whose thread runs a task of a plugin.
struct Here {
    world: WorldId,
    region: RegionId,
    handle: Handle<Region, GlobalRegion>,
}

thread_local! {
    static HERE: RefCell<Option<Here>> = const { RefCell::new(None) };
}

/// Forgets the region again, also when the task fails.
struct Stay;

impl Drop for Stay {
    fn drop(&mut self) {
        HERE.set(None);
    }
}

fn world_of(name: &str) -> Option<WorldId> {
    if name == default_world_id().to_string() {
        return Some(WorldId::Vanilla(Dimension::Overworld));
    }
    if let Some(dimension) = Dimension::from_key(name) {
        return Some(WorldId::Vanilla(dimension));
    }
    Uuid::parse_str(name).ok().map(WorldId::Runtime)
}

/// Hands the tasks that are due to the regions; where no chunk is loaded there is none, and the
/// plugins run the task themselves.
pub(super) fn run_due(worlds: &Worlds, plugins: &Arc<dyn ServerHooks>) {
    for task in plugins.take_region_tasks() {
        let chunk = ChunkPos(task.chunk_x, task.chunk_z);
        let world = world_of(&task.world);
        let Some(world) = world.filter(|world| worlds.owner_world(*world, chunk).is_some()) else {
            plugins.region_task_without_region(task);
            continue;
        };
        let handle = worlds.schedulers[&world].handle();
        let plugins = Arc::clone(plugins);
        worlds.schedule_at_world_chunk(world, chunk, move |_| {
            run(world, chunk, handle, &plugins, task);
        });
    }
}

fn run(
    world: WorldId,
    chunk: ChunkPos,
    handle: Handle<Region, GlobalRegion>,
    plugins: &Arc<dyn ServerHooks>,
    task: RegionTask,
) {
    if let Some(region) = handle.owner(chunk) {
        HERE.set(Some(Here {
            world,
            region,
            handle,
        }));
    }
    let _stay = Stay;
    if let Err(error) = plugins.run_region_task(task) {
        tracing::warn!(%error, "plugin region task failed");
    }
}

/// Whether the region that runs on this thread owns all chunks of a rectangle. A thread that runs
/// no task of a region owns nothing.
pub(crate) fn owns(world: &str, from: [i32; 2], to: [i32; 2]) -> bool {
    HERE.with_borrow(|here| {
        here.as_ref().is_some_and(|here| {
            world_of(world) == Some(here.world)
                && here.handle.owns(
                    here.region,
                    ChunkPos(from[0], from[1]),
                    ChunkPos(to[0], to[1]),
                )
        })
    })
}
