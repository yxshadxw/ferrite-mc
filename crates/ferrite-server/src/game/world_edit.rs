//! Block writes a command waits for: the region that owns the blocks applies them while the
//! command runs, so their real result reaches `execute store` and the next line of a function
//! sees the changed blocks.

use super::commands::Feedback;
use super::commands_data::{self, BlockData};
use super::commands_world::{self, Change, Origin, Outcome, WorldBlocks, WorldCommand};
use super::region::{self, Region, Tracking};
use super::{Dimension, DimensionRegistry, GlobalRegion, Signal, WorldId, anvil::AnvilChunkSource};
use ferrite_entity::EntityRecord;
use ferrite_region::{ChunkPos, Handle};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use uuid::Uuid;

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

    /// Runs a `/clone` from one dimension into another; its feedback line and result.
    fn clone_between(
        &self,
        from: Dimension,
        to: Dimension,
        command: &WorldCommand,
    ) -> Result<(String, i32), String>;

    /// Kills entities in the chunks they stand in: those that were there, and what they dropped.
    /// The others are left to their region.
    fn kill(
        &self,
        victims: HashMap<(Dimension, ChunkPos), Vec<Uuid>>,
    ) -> (Vec<Uuid>, Vec<(Dimension, EntityRecord)>) {
        let _ = victims;
        Default::default()
    }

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

    /// Runs `work` on the region that owns `chunk` and waits for its result.
    fn on_region<T: Send + 'static>(
        &self,
        world: WorldId,
        chunk: ChunkPos,
        work: impl FnOnce(&mut Region) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let (reply, answer) = mpsc::channel();
        let queued = self.regions.get(&world).is_some_and(|handle| {
            handle.run_soon(chunk, move |region| {
                let _ = reply.send(work(region));
            })
        });
        if !queued {
            return Err("That position is not loaded".to_owned());
        }
        answer
            .recv_timeout(REGION_WAIT)
            .map_err(|_| "The region of that position did not answer".to_owned())?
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

    fn kill(
        &self,
        victims: HashMap<(Dimension, ChunkPos), Vec<Uuid>>,
    ) -> (Vec<Uuid>, Vec<(Dimension, EntityRecord)>) {
        let mut answers = Vec::new();
        for ((dimension, chunk), uuids) in victims {
            let (reply, answer) = mpsc::channel();
            let world = self.world(dimension).0;
            if (self.regions.get(&world)).is_some_and(|handle| {
                handle.run_soon(chunk, move |region| {
                    let _ = reply.send(region.kill_now(&uuids));
                })
            }) {
                answers.push((dimension, answer));
            }
        }
        let deadline = Instant::now() + REGION_WAIT;
        let (mut killed, mut dropped) = (Vec::new(), Vec::new());
        for (dimension, answer) in answers {
            let left = deadline.saturating_duration_since(Instant::now());
            if let Ok((uuids, records)) = answer.recv_timeout(left) {
                killed.extend(uuids);
                dropped.extend(records.into_iter().map(|record| (dimension, record)));
            }
        }
        (killed, dropped)
    }

    fn clone_between(
        &self,
        from: Dimension,
        to: Dimension,
        command: &WorldCommand,
    ) -> Result<(String, i32), String> {
        let areas = CloneAreas::of(command)?;
        let (from_world, source) = self.world(from);
        let (to_world, target) = self.world(to);
        self.load_forced(from, chunk_of(areas.begin), &source);
        self.load_forced(to, chunk_of(areas.destination), &target);
        let read = areas.read(&source)?;
        if areas.moves() {
            let (read, tracking) = (read.clone(), Arc::clone(&self.tracking));
            let signals = self.signals.clone();
            self.on_region(from_world, chunk_of(areas.begin), move |region| {
                let changes = commands_world::apply_clone_clear(&read, &*source, &tracking)?;
                wake(region, from, &signals, &changes);
                Ok(())
            })?;
        }
        let (destination, tracking) = (areas.destination, Arc::clone(&self.tracking));
        let (signals, strict) = (self.signals.clone(), command.is_strict());
        self.on_region(to_world, chunk_of(destination), move |region| {
            let outcome =
                commands_world::apply_clone_write(&read, destination, &*target, &tracking)?;
            if !strict {
                wake(region, to, &signals, &outcome.changes);
            }
            Ok((outcome.message, outcome.count))
        })
    }

    fn data(&self, dimension: Dimension, command: &BlockData) -> Result<(Feedback, i32), String> {
        let (_, source) = self.world(dimension);
        run_data(&source, &self.tracking, dimension, command)
    }
}

/// What a clone between dimensions copies, and where to.
struct CloneAreas<'a> {
    begin: [i32; 3],
    end: [i32; 3],
    destination: [i32; 3],
    mode: commands_world::CloneMode,
    options: &'a commands_world::CloneOptions,
}

impl<'a> CloneAreas<'a> {
    /// The positions are absolute by now.
    fn of(command: &'a WorldCommand) -> Result<Self, String> {
        let WorldCommand::Clone {
            begin,
            end,
            destination,
            mode,
            options,
        } = command
        else {
            return Err("Only clones reach another dimension".to_owned());
        };
        let at = |coords| commands_world::resolve(coords, &Origin::default());
        Ok(Self {
            begin: at(begin),
            end: at(end),
            destination: at(destination),
            mode: *mode,
            options,
        })
    }

    fn read(&self, world: &AnvilChunkSource) -> Result<commands_world::CloneRead, String> {
        let limit = ferrite_command::limits::max_block_modifications() as u128;
        commands_world::clone_read_with_limit(
            self.begin,
            self.end,
            self.mode,
            self.options,
            world,
            limit,
        )
    }

    fn moves(&self) -> bool {
        self.options.mover == commands_world::CloneMove::Move
    }
}

fn chunk_of(pos: [i32; 3]) -> ChunkPos {
    ChunkPos(pos[0] >> 4, pos[2] >> 4)
}

/// Wakes redstone and fluids around changed blocks.
fn wake(
    region: &mut Region,
    dimension: Dimension,
    signals: &tokio::sync::mpsc::UnboundedSender<Signal>,
    changes: &[Change],
) {
    for change in changes {
        let at = ferrite_protocol::types::BlockPos::unpack(change.location);
        let _ = signals.send(Signal::FluidChange {
            dimension,
            x: at.x,
            y: at.y,
            z: at.z,
        });
    }
    region.queue_command_updates(changes);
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

    fn clone_between(
        &self,
        from: Dimension,
        to: Dimension,
        command: &WorldCommand,
    ) -> Result<(String, i32), String> {
        let areas = CloneAreas::of(command)?;
        let (Some(source), Some(target)) = (self.world(from), self.world(to)) else {
            return Err("That position is not loaded".to_owned());
        };
        let read = areas.read(&source)?;
        if areas.moves() {
            commands_world::apply_clone_clear(&read, &*source, &self.tracking)?;
        }
        let outcome =
            commands_world::apply_clone_write(&read, areas.destination, &*target, &self.tracking)?;
        Ok((outcome.message, outcome.count))
    }

    fn data(&self, dimension: Dimension, command: &BlockData) -> Result<(Feedback, i32), String> {
        let source = self
            .world(dimension)
            .ok_or_else(|| "That position is not loaded".to_owned())?;
        run_data(&source, &self.tracking, dimension, command)
    }
}
