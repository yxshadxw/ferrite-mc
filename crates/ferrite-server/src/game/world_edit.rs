//! Block writes a command waits for: the region that owns the blocks applies them while the
//! command runs, so their real result reaches `execute store` and the next line of a function
//! sees the changed blocks.

use super::commands::Feedback;
use super::commands_data::{self, BlockData};
use super::commands_world::{self, Change, Origin, Outcome, WorldBlocks, WorldCommand};
use super::region::{self, Region, Tracking};
use super::{Dimension, DimensionRegistry, GlobalRegion, Signal, WorldId, anvil::AnvilChunkSource};
use ferrite_region::{ChunkPos, Handle};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

/// How long a command waits for the region that owns its blocks.
const REGION_WAIT: Duration = Duration::from_secs(10);

/// Writes blocks for a running command.
pub trait WorldEditor: Send + Sync {
    /// Runs a block command; its feedback line and result.
    fn blocks(
        &self,
        dimension: Dimension,
        origin: Origin,
        command: WorldCommand,
    ) -> Result<(String, i32), String>;

    /// Runs a `/data ... block` operation; its feedback and result.
    fn data(&self, dimension: Dimension, command: &BlockData) -> Result<(Feedback, i32), String>;
}

/// The editor of commands the world loop runs.
pub(super) struct RegionEditor {
    pub regions: HashMap<WorldId, Handle<Region, GlobalRegion>>,
    pub dimensions: Arc<DimensionRegistry>,
    /// The world the command's own dimension stands for (a runtime world, when run in one).
    pub home: (Dimension, WorldId, Arc<AnvilChunkSource>),
    pub tracking: Tracking,
    pub signals: tokio::sync::mpsc::UnboundedSender<Signal>,
    pub state: Arc<Mutex<super::commands::GameState>>,
}

impl RegionEditor {
    fn world(&self, dimension: Dimension) -> (WorldId, Arc<AnvilChunkSource>) {
        let (home, world, source) = &self.home;
        if dimension == *home {
            return (*world, Arc::clone(source));
        }
        (
            WorldId::Vanilla(dimension),
            Arc::clone(self.dimensions.source(dimension)),
        )
    }

    /// A chunk that was only just force-loaded counts as loaded, as in vanilla where the ticket
    /// loads it at once.
    fn load_forced(&self, dimension: Dimension, chunk: ChunkPos, source: &Arc<AnvilChunkSource>) {
        let forced = self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .more
            .forced
            .contains(&(dimension.key().to_owned(), chunk.0, chunk.1));
        if forced && source.with_loaded_chunk(chunk.0, chunk.1, |_| ()).is_none() {
            source.ensure_chunk_loaded(chunk.0, chunk.1, Duration::from_secs(5));
        }
    }
}

impl WorldEditor for RegionEditor {
    fn blocks(
        &self,
        dimension: Dimension,
        origin: Origin,
        command: WorldCommand,
    ) -> Result<(String, i32), String> {
        let (world, source) = self.world(dimension);
        let chunk = commands_world::command_chunk(&command, &origin);
        self.load_forced(dimension, chunk, &source);
        let (reply, answer) = mpsc::channel();
        let spawns = commands_world::template_spawns(&command, &origin);
        let command = Arc::new(command);
        let handle = self.regions.get(&world);
        let queued = handle.is_some_and(|handle| {
            let (source, tracking) = (Arc::clone(&source), Arc::clone(&self.tracking));
            let (signals, command) = (self.signals.clone(), Arc::clone(&command));
            handle.run_soon(chunk, move |region| {
                let outcome =
                    commands_world::apply_world_result(&command, &origin, &*source, &tracking);
                let answer = outcome.map(|outcome| {
                    settle(region, dimension, &signals, &command, &outcome);
                    if let Some(pos) = command.tagged_block(&origin) {
                        region::broadcast_block_entity(&source, &tracking, dimension, pos);
                    }
                    (outcome.message, outcome.count)
                });
                let _ = reply.send(answer);
            })
        });
        let answer = if queued {
            answer
                .recv_timeout(REGION_WAIT)
                .map_err(|_| "The region of that position did not answer".to_owned())?
        } else {
            // No region ticks there: nobody can be writing those blocks.
            commands_world::apply_world_result(&command, &origin, &*source, &self.tracking)
                .map(|outcome| (outcome.message, outcome.count))
        };
        if let (Ok(_), Some(handle)) = (&answer, handle) {
            for (at, record) in spawns {
                let at = ChunkPos((at[0].floor() as i32) >> 4, (at[2].floor() as i32) >> 4);
                handle.run_soon(at, move |region| {
                    region.add_entities(vec![record]);
                });
            }
        }
        answer
    }

    fn data(&self, dimension: Dimension, command: &BlockData) -> Result<(Feedback, i32), String> {
        let (_, source) = self.world(dimension);
        run_data(&source, &self.tracking, dimension, command)
    }
}

/// Wakes redstone and fluids around the changed blocks and drops what a `destroy` mode broke.
fn settle(
    region: &mut Region,
    dimension: Dimension,
    signals: &tokio::sync::mpsc::UnboundedSender<Signal>,
    command: &WorldCommand,
    outcome: &Outcome,
) {
    for change in &outcome.changes {
        let at = ferrite_protocol::types::BlockPos::unpack(change.location);
        let _ = signals.send(Signal::FluidChange {
            dimension,
            x: at.x,
            y: at.y,
            z: at.z,
        });
    }
    if !command.is_strict() {
        region.queue_command_updates(&outcome.changes);
    }
    region
        .command_destroyed
        .extend(outcome.destroyed.iter().copied());
}

fn run_data(
    source: &Arc<AnvilChunkSource>,
    tracking: &Tracking,
    dimension: Dimension,
    command: &BlockData,
) -> Result<(Feedback, i32), String> {
    let answer = commands_data::apply_block(Some(source), command)?;
    if let Some(pos) = command.changed_pos() {
        region::broadcast_block_entity(source, tracking, dimension, pos);
    }
    Ok(answer)
}

/// What a command block's command changed, for its region to act on afterwards.
#[derive(Default)]
pub(super) struct Edited {
    /// Strict edits are left out: nothing around them is told.
    pub changes: Vec<Change>,
    pub destroyed: Vec<([i32; 3], u16)>,
}

/// The editor of a command block, which already runs on the region that owns it.
pub(super) struct BlockEditor {
    pub source: Arc<AnvilChunkSource>,
    pub dimensions: Option<Arc<DimensionRegistry>>,
    pub tracking: Tracking,
    pub edited: Arc<Mutex<Edited>>,
}

impl BlockEditor {
    fn world(&self, dimension: Dimension) -> Option<Arc<AnvilChunkSource>> {
        if self.source.dimension() == dimension {
            return Some(Arc::clone(&self.source));
        }
        let dimensions = self.dimensions.as_ref()?;
        Some(Arc::clone(dimensions.source(dimension)))
    }
}

impl WorldEditor for BlockEditor {
    fn blocks(
        &self,
        dimension: Dimension,
        origin: Origin,
        command: WorldCommand,
    ) -> Result<(String, i32), String> {
        let source = self
            .world(dimension)
            .ok_or_else(|| "That position is not loaded".to_owned())?;
        let outcome =
            commands_world::apply_world_result(&command, &origin, &*source, &self.tracking)?;
        if let Some(pos) = command.tagged_block(&origin) {
            region::broadcast_block_entity(&source, &self.tracking, dimension, pos);
        }
        // Another dimension's blocks belong to another region, which this one cannot wake.
        if WorldBlocks::dimension(&*self.source) == dimension {
            let mut edited = self.edited.lock().unwrap_or_else(|e| e.into_inner());
            if !command.is_strict() {
                edited.changes.extend(outcome.changes);
            }
            edited.destroyed.extend(outcome.destroyed);
        }
        Ok((outcome.message, outcome.count))
    }

    fn data(&self, dimension: Dimension, command: &BlockData) -> Result<(Feedback, i32), String> {
        let source = self
            .world(dimension)
            .ok_or_else(|| "That position is not loaded".to_owned())?;
        run_data(&source, &self.tracking, dimension, command)
    }
}
