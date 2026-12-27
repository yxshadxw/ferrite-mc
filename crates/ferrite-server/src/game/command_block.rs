//! Command blocks (vanilla `CommandBlock` block, `CommandBlockEntity` and `BaseCommandBlock`).
//!
//! The block entity's NBT is authoritative: `/setblock ... {Command:...}`, `/data merge block`
//! and the `SetCommandBlock` packet all write it, chunk save keeps it, and every tick re-reads
//! it. Vanilla keys are used unchanged (`Command`, `auto`, `conditionMet`, `powered`,
//! `TrackOutput`, `LastOutput`, `UpdateLastExecution`, `LastExecution`, `SuccessCount`).
//!
//! Execution mirrors vanilla's three modes:
//! - **impulse** runs once on a rising redstone edge (the `powered` nibble is remembered in the
//!   block entity, because 26.3's block state has no `powered` property);
//! - **repeat** runs every game tick while powered, and `auto` bypasses the redstone input;
//! - **chain** runs when the block it faces into executes, in the same tick.
//!
//! `LastExecution` is the double-execution guard: a block whose `LastExecution` equals the
//! current game time is skipped, and `UpdateLastExecution` decides whether a run writes the new
//! time. It is what stops a chain loop from running a block twice in one tick.

use ferrite_data::blocks;
use ferrite_nbt::{Compound, Tag};
use ferrite_world::BlockEntity;
use std::collections::HashSet;

use super::anvil::AnvilChunkSource;

/// The three command block blocks, in vanilla `CommandBlockEntity.Mode` order.
#[cfg(test)]
pub const BLOCKS: [&str; 3] = [
    "minecraft:command_block",
    "minecraft:chain_command_block",
    "minecraft:repeating_command_block",
];

/// Vanilla `CommandBlockEntity.Mode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mode {
    Impulse,
    Chain,
    Repeat,
}

impl Mode {
    /// The mode a block name stands for, if it is a command block.
    pub fn of_block(block: &str) -> Option<Self> {
        match block {
            "minecraft:command_block" => Some(Self::Impulse),
            "minecraft:chain_command_block" => Some(Self::Chain),
            "minecraft:repeating_command_block" => Some(Self::Repeat),
            _ => None,
        }
    }

    /// The block this mode is stored as.
    pub fn block(self) -> &'static str {
        match self {
            Self::Impulse => "minecraft:command_block",
            Self::Chain => "minecraft:chain_command_block",
            Self::Repeat => "minecraft:repeating_command_block",
        }
    }

    /// The protocol id of `ServerboundSetCommandBlockPacket`: the order of vanilla's
    /// `CommandBlockEntity.Mode` (`SEQUENCE`, `AUTO`, `REDSTONE`).
    #[cfg(test)]
    pub fn id(self) -> i32 {
        match self {
            Self::Chain => 0,
            Self::Repeat => 1,
            Self::Impulse => 2,
        }
    }

    pub fn from_id(id: i32) -> Option<Self> {
        match id {
            0 => Some(Self::Chain),
            1 => Some(Self::Repeat),
            2 => Some(Self::Impulse),
            _ => None,
        }
    }
}

/// One command block's block entity, as the tick loop reads and writes it.
#[derive(Debug, Clone, PartialEq)]
pub struct State {
    pub mode: Mode,
    pub command: String,
    pub auto: bool,
    pub condition_met: bool,
    /// The last redstone input seen (`powered` NBT key), used for the impulse rising edge.
    pub powered: bool,
    pub track_output: bool,
    pub update_last_execution: bool,
    pub last_execution: i64,
    pub last_output: Option<Tag>,
    pub success_count: i32,
    /// An impulse block just switched to "always active": it runs once on the next tick
    /// (vanilla `CommandBlockEntity.onAutomatic`).
    pub triggered: bool,
}

fn boolean(data: &Compound, key: &str, default: bool) -> bool {
    match data.get(key) {
        Some(Tag::Byte(value)) => *value != 0,
        Some(Tag::Short(value)) => *value != 0,
        Some(Tag::Int(value)) => *value != 0,
        Some(Tag::Long(value)) => *value != 0,
        _ => default,
    }
}

impl State {
    /// A fresh block entity: empty command, output tracking on (vanilla defaults).
    pub fn new(mode: Mode) -> Self {
        Self {
            mode,
            command: String::new(),
            auto: false,
            condition_met: false,
            powered: false,
            track_output: true,
            update_last_execution: true,
            last_execution: -1,
            last_output: None,
            success_count: 0,
            triggered: false,
        }
    }

    /// Vanilla `BaseCommandBlock.load`.
    pub fn load(mode: Mode, data: &Compound) -> Self {
        let mut state = Self::new(mode);
        if let Some(Tag::String(command)) = data.get("Command") {
            state.command.clone_from(command);
        }
        state.auto = boolean(data, "auto", false);
        state.condition_met = boolean(data, "conditionMet", false);
        state.powered = boolean(data, "powered", false);
        state.triggered = boolean(data, "ferriteTriggered", false);
        state.track_output = boolean(data, "TrackOutput", true);
        state.update_last_execution = boolean(data, "UpdateLastExecution", true);
        state.last_execution = match data.get("LastExecution") {
            Some(Tag::Long(value)) => *value,
            Some(Tag::Int(value)) => i64::from(*value),
            _ => -1,
        };
        state.last_output = data.get("LastOutput").cloned();
        state.success_count = match data.get("SuccessCount") {
            Some(Tag::Int(value)) => *value,
            _ => 0,
        };
        state
    }

    /// Vanilla `BaseCommandBlock.save`; keys with default values are written too, so a block
    /// edited through `/data` keeps the same shape as one saved by vanilla.
    pub fn save(&self, data: &mut Compound) {
        self.save_command(data);
        data.insert("auto".into(), Tag::Byte(self.auto as i8));
        data.insert("conditionMet".into(), Tag::Byte(self.condition_met as i8));
        data.insert("powered".into(), Tag::Byte(self.powered as i8));
        if self.triggered {
            data.insert("ferriteTriggered".into(), Tag::Byte(1));
        } else {
            data.shift_remove("ferriteTriggered");
        }
    }

    /// The part a command block minecart has too (`BaseCommandBlock.save`).
    pub fn save_command(&self, data: &mut Compound) {
        data.insert("Command".into(), Tag::String(self.command.clone()));
        data.insert("TrackOutput".into(), Tag::Byte(self.track_output as i8));
        data.insert(
            "UpdateLastExecution".into(),
            Tag::Byte(self.update_last_execution as i8),
        );
        if self.update_last_execution && self.last_execution != -1 {
            data.insert("LastExecution".into(), Tag::Long(self.last_execution));
        } else {
            data.shift_remove("LastExecution");
        }
        data.insert("SuccessCount".into(), Tag::Int(self.success_count));
        match &self.last_output {
            Some(output) => {
                data.insert("LastOutput".into(), output.clone());
            }
            None => {
                data.shift_remove("LastOutput");
            }
        }
    }
}

fn block_at(
    source: &AnvilChunkSource,
    [x, y, z]: [i32; 3],
) -> Option<(&'static str, &'static [(&'static str, &'static str)])> {
    let state = u16::try_from(source.block(x, y, z)?).ok()?;
    blocks::state(state)
}

fn property<'a>(props: &'a [(&'static str, &'static str)], key: &str) -> Option<&'a str> {
    props
        .iter()
        .find(|(name, _)| *name == key)
        .map(|(_, value)| *value)
}

/// The block a command block's `facing` points at: the next chain block.
fn front([x, y, z]: [i32; 3], props: &[(&'static str, &'static str)]) -> Option<[i32; 3]> {
    let step = match property(props, "facing")? {
        "down" => [0, -1, 0],
        "up" => [0, 1, 0],
        "north" => [0, 0, -1],
        "south" => [0, 0, 1],
        "west" => [-1, 0, 0],
        "east" => [1, 0, 0],
        _ => return None,
    };
    Some([x + step[0], y + step[1], z + step[2]])
}

/// Whether the block state's `conditional` property is set (chain blocks only).
fn conditional(props: &[(&'static str, &'static str)]) -> bool {
    property(props, "conditional") == Some("true")
}

/// All three command block blocks share one block entity type in the registry, and the save
/// format writes its name (`minecraft:command_block`) as `id`, not the block's own name.
const ENTITY_TYPE: &str = "minecraft:command_block";

fn type_id() -> Option<u32> {
    u32::try_from(ferrite_data::registries::id(
        "minecraft:block_entity_type",
        ENTITY_TYPE,
    )?)
    .ok()
}

fn entity_for(_block: &str, [x, y, z]: [i32; 3]) -> Option<BlockEntity> {
    let mut data = Compound::new();
    data.insert("id".into(), Tag::String(ENTITY_TYPE.into()));
    data.insert("x".into(), Tag::Int(x));
    data.insert("y".into(), Tag::Int(y));
    data.insert("z".into(), Tag::Int(z));
    Some(BlockEntity {
        type_id: type_id()?,
        data,
    })
}

/// The block entity at `pos`, created with vanilla defaults when the block is a command block
/// that does not have one yet (vanilla creates it when the block is placed).
pub fn ensure(source: &AnvilChunkSource, pos: [i32; 3], block: &str) -> Option<State> {
    let mode = Mode::of_block(block)?;
    if let Some(entity) = source.block_entity(pos[0], pos[1], pos[2]) {
        return Some(State::load(mode, &entity.data));
    }
    let fresh = entity_for(block, pos)?;
    let state = State::load(mode, &fresh.data);
    source
        .update_block_entity(pos[0], pos[1], pos[2], |entity| {
            if entity.is_some() {
                return (false, ());
            }
            *entity = Some(fresh.clone());
            (true, ())
        })
        .ok()?;
    Some(state)
}

/// Writes a command block state back, keeping every NBT key this module does not own.
pub fn store(source: &AnvilChunkSource, pos: [i32; 3], block: &str, state: &State) -> bool {
    let Some(fresh) = entity_for(block, pos) else {
        return false;
    };
    source
        .update_block_entity(pos[0], pos[1], pos[2], |entity| {
            let entity = entity.get_or_insert(fresh.clone());
            state.save(&mut entity.data);
            (true, ())
        })
        .is_ok()
}

/// Creates (or replaces) the block entity at `pos` and writes `state`. Used by `/setblock`.
pub fn place(source: &AnvilChunkSource, pos: [i32; 3], block: &str, state: &State) -> bool {
    let Some(fresh) = entity_for(block, pos) else {
        return false;
    };
    source
        .update_block_entity(pos[0], pos[1], pos[2], |entity| {
            let entity = entity.get_or_insert(fresh.clone());
            state.save(&mut entity.data);
            (true, ())
        })
        .is_ok()
}

/// `/setblock ... {nbt}`: creates the block entity with the given tag, then fills in the keys
/// the command block owns (leaving every other key of the tag intact).
pub fn place_with(source: &AnvilChunkSource, pos: [i32; 3], block: &str, data: &Compound) -> bool {
    let Some(mode) = Mode::of_block(block) else {
        return false;
    };
    let Some(fresh) = entity_for(block, pos) else {
        return false;
    };
    let mut entity = fresh;
    for (key, value) in data {
        entity.data.insert(key.clone(), value.clone());
    }
    let state = State::load(mode, &entity.data);
    state.save(&mut entity.data);
    source
        .update_block_entity(pos[0], pos[1], pos[2], |slot| {
            *slot = Some(entity.clone());
            (true, ())
        })
        .is_ok()
}

/// Applies a `SetCommandBlock` editor packet (vanilla `CommandBlockEntity` setters). The mode
/// is stored in the block, the conditional flag in the block state, the rest in the NBT.
pub fn edit(
    source: &AnvilChunkSource,
    pos: [i32; 3],
    packet: &ferrite_protocol::packets::play::SetCommandBlock,
) -> bool {
    let [x, y, z] = pos;
    let Some((block, props)) = block_at(source, pos) else {
        return false;
    };
    let Some(mode) = Mode::of_block(block) else {
        return false;
    };
    let Some(new_mode) = Mode::from_id(packet.mode.0) else {
        return false;
    };
    let facing = property(props, "facing").unwrap_or("north");
    let conditional_value = if packet.conditional { "true" } else { "false" };
    if new_mode != mode || conditional(props) != packet.conditional {
        let Some(state) = blocks::state_id(
            new_mode.block(),
            &[("facing", facing), ("conditional", conditional_value)],
        ) else {
            return false;
        };
        if source.set_block(x, y, z, u32::from(state)).is_err() {
            return false;
        }
    }
    let mut state = source.block_entity(x, y, z).map_or_else(
        || State::new(new_mode),
        |entity| State::load(new_mode, &entity.data),
    );
    state.triggered = packet.automatic && !state.auto && !state.powered && new_mode != Mode::Chain;
    state.mode = new_mode;
    state.command = packet.command.clone();
    state.track_output = packet.track_output;
    state.auto = packet.automatic;
    state.success_count = 0;
    place(source, pos, new_mode.block(), &state)
}

/// Who runs a command (`BaseCommandBlock.createCommandSourceStack`).
#[derive(Debug, Clone)]
pub struct Speaker {
    pub origin: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub name: String,
    /// The command block minecart, which `@s` names.
    pub entity: Option<uuid::Uuid>,
}

/// What a command did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ran {
    /// How many times it succeeded: once for each source it ran for.
    pub successes: i32,
    /// The last line it answered, and whether that reports a success.
    pub output: Option<(String, bool)>,
}

/// Runs commands for command blocks (implemented by the region).
pub trait Runner {
    fn run(&mut self, speaker: &Speaker, command: &str) -> Ran;
}

/// `BaseCommandBlock.performCommand` over the stored data: `false` when this game time already
/// ran the block.
pub fn perform(
    state: &mut State,
    runner: &mut dyn Runner,
    speaker: &Speaker,
    game_time: i64,
    outputs: &mut Vec<(String, String)>,
) -> bool {
    if state.last_execution == game_time {
        return false;
    }
    if state.command.eq_ignore_ascii_case("Searge") {
        state.last_output = Some(super::op_feed::text_tag("#itzlipofutzli"));
        state.success_count = 1;
        return true;
    }
    state.success_count = 0;
    if !state.command.is_empty() {
        let ran = runner.run(speaker, &state.command);
        state.success_count = ran.successes;
        state.last_output = None;
        if let Some((line, success)) = ran.output.filter(|_| state.track_output) {
            state.last_output = Some(super::op_feed::last_output(
                &line,
                success,
                &super::op_feed::clock(),
            ));
            if success {
                outputs.push((speaker.name.clone(), line));
            }
        }
    }
    state.last_execution = if state.update_last_execution {
        game_time
    } else {
        -1
    };
    true
}

/// `CommandBlockEntity.markConditionMet`: a conditional block needs the command block behind it
/// to have succeeded.
fn condition_met(
    source: &AnvilChunkSource,
    pos: [i32; 3],
    props: &[(&'static str, &'static str)],
) -> bool {
    if !conditional(props) {
        return true;
    }
    let Some(front) = front(pos, props) else {
        return false;
    };
    let behind = std::array::from_fn(|axis| 2 * pos[axis] - front[axis]);
    block_at(source, behind).is_some_and(|(name, _)| Mode::of_block(name).is_some())
        && source
            .block_entity(behind[0], behind[1], behind[2])
            .is_some_and(|entity| {
                matches!(entity.data.get("SuccessCount"), Some(Tag::Int(count)) if *count > 0)
            })
}

/// `CommandBlockEntity.createCommandSourceStack`.
fn speaker(
    source: &AnvilChunkSource,
    pos: [i32; 3],
    props: &[(&'static str, &'static str)],
) -> Speaker {
    Speaker {
        origin: pos.map(|axis| f64::from(axis) + 0.5),
        yaw: match property(props, "facing") {
            Some("west") => 90.0,
            Some("north") => 180.0,
            Some("east") => 270.0,
            _ => 0.0,
        },
        pitch: 0.0,
        name: source
            .block_entity(pos[0], pos[1], pos[2])
            .and_then(|entity| super::entity_layout::plain_text(entity.data.get("CustomName")?))
            .unwrap_or_else(|| "@".to_owned()),
        entity: None,
    }
}

/// The region's command blocks: the positions seen so far.
#[derive(Debug, Default)]
pub struct CommandBlocks {
    tracked: HashSet<[i32; 3]>,
    /// Who answered what in the last tick, drained by the region for `command_block_output`.
    outputs: Vec<(String, String)>,
}

impl CommandBlocks {
    pub fn track(&mut self, pos: [i32; 3]) {
        self.tracked.insert(pos);
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn len(&self) -> usize {
        self.tracked.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tracked.is_empty() && self.outputs.is_empty()
    }

    /// Moves the tracked positions of `sections` into a new region (`RegionData::split`).
    pub fn split(&mut self, keep: impl Fn(i32, i32) -> bool) -> Self {
        let mut result = Self::default();
        let moving: Vec<[i32; 3]> = self
            .tracked
            .iter()
            .copied()
            .filter(|pos| keep(pos[0], pos[2]))
            .collect();
        for pos in moving {
            self.tracked.remove(&pos);
            result.tracked.insert(pos);
        }
        result
    }

    /// Absorbs another region's tracked blocks (`RegionData::merge`).
    pub fn merge(&mut self, other: Self) {
        self.tracked.extend(other.tracked);
    }

    /// Picks up command blocks whose neighbours changed (a lever next to an impulse block, a
    /// `/setblock` or a placed block) and the changed block itself.
    pub fn blocks_changed(&mut self, source: &AnvilChunkSource, changed: &[[i32; 3]]) {
        for &pos in changed {
            for (dx, dy, dz) in [
                (0, 0, 0),
                (1, 0, 0),
                (-1, 0, 0),
                (0, 1, 0),
                (0, -1, 0),
                (0, 0, 1),
                (0, 0, -1),
            ] {
                let target = [pos[0] + dx, pos[1] + dy, pos[2] + dz];
                if block_at(source, target).is_some_and(|(name, _)| Mode::of_block(name).is_some())
                {
                    self.track(target);
                }
            }
        }
    }

    /// Runs one region tick's command blocks. `power` is the redstone input at a block and
    /// `game_time` the world tick, which `LastExecution` is compared against.
    #[cfg(test)]
    pub fn tick(
        &mut self,
        source: &AnvilChunkSource,
        power: &dyn Fn([i32; 3]) -> u8,
        runner: &mut dyn Runner,
        game_time: i64,
    ) -> Vec<([i32; 3], BlockEntity)> {
        self.tick_in(source, power, runner, game_time, &|_, _| true)
    }

    /// [`Self::tick`] for the command blocks whose column satisfies `ticking` (block-ticking
    /// chunks). A frozen block keeps its latch and runs once the chunk ticks again.
    pub fn tick_in(
        &mut self,
        source: &AnvilChunkSource,
        power: &dyn Fn([i32; 3]) -> u8,
        runner: &mut dyn Runner,
        game_time: i64,
        ticking: &dyn Fn(i32, i32) -> bool,
    ) -> Vec<([i32; 3], BlockEntity)> {
        let mut updated = Vec::new();
        self.outputs.clear();
        let mut positions: Vec<[i32; 3]> = self.tracked.iter().copied().collect();
        positions.sort_unstable();
        for pos in positions {
            if !ticking(pos[0], pos[2]) {
                continue;
            }
            let Some((block, props)) = block_at(source, pos) else {
                self.tracked.remove(&pos);
                continue;
            };
            let Some(mode) = Mode::of_block(block) else {
                self.tracked.remove(&pos);
                continue;
            };
            let Some(before) = ensure(source, pos, block) else {
                continue;
            };
            let mut state = before.clone();
            state.powered = power(pos) != 0;
            let rising = state.powered && !before.powered;
            let triggered = std::mem::take(&mut state.triggered);
            let condition = condition_met(source, pos, props);
            // Whether the block's tick runs its command (`CommandBlock.tick`).
            let runs = match mode {
                Mode::Repeat if state.powered || state.auto => {
                    // The condition was marked when the tick was scheduled: one tick ago.
                    let was_met = if (rising && !state.auto) || triggered || !conditional(props) {
                        condition
                    } else {
                        before.condition_met
                    };
                    state.condition_met = condition;
                    was_met
                }
                Mode::Impulse if (rising && !state.auto) || triggered => {
                    state.condition_met = condition;
                    condition
                }
                // A chain block only runs from its predecessor.
                _ => {
                    self.keep(source, pos, block, &before, &state, &mut updated);
                    continue;
                }
            };
            if runs {
                if state.command.is_empty() {
                    state.success_count = 0;
                } else {
                    let speaker = speaker(source, pos, props);
                    perform(&mut state, runner, &speaker, game_time, &mut self.outputs);
                }
            } else {
                state.success_count = 0;
            }
            self.keep(source, pos, block, &before, &state, &mut updated);
            if runs {
                self.run_chain(source, power, runner, game_time, pos, props, &mut updated);
            }
        }
        updated
    }

    fn keep(
        &self,
        source: &AnvilChunkSource,
        pos: [i32; 3],
        block: &str,
        before: &State,
        state: &State,
        updated: &mut Vec<([i32; 3], BlockEntity)>,
    ) {
        if state != before
            && store(source, pos, block, state)
            && let Some(entity) = source.block_entity(pos[0], pos[1], pos[2])
        {
            updated.push((pos, entity));
        }
    }

    /// `CommandBlock.executeChain`: the chain blocks in front of `pos`, one after another, at
    /// most `max_command_sequence_length` of them.
    #[allow(clippy::too_many_arguments)]
    fn run_chain(
        &mut self,
        source: &AnvilChunkSource,
        power: &dyn Fn([i32; 3]) -> u8,
        runner: &mut dyn Runner,
        game_time: i64,
        mut pos: [i32; 3],
        mut props: &'static [(&'static str, &'static str)],
        updated: &mut Vec<([i32; 3], BlockEntity)>,
    ) {
        let limit = ferrite_command::limits::max_sequence();
        for _ in 0..limit {
            let Some(next) = front(pos, props) else {
                return;
            };
            let Some((block, next_props)) = block_at(source, next) else {
                return;
            };
            if Mode::of_block(block) != Some(Mode::Chain) {
                return;
            }
            let Some(before) = ensure(source, next, block) else {
                return;
            };
            (pos, props) = (next, next_props);
            let mut state = before.clone();
            state.powered = power(pos) != 0;
            if state.powered || state.auto {
                state.condition_met = condition_met(source, pos, props);
                if state.condition_met {
                    let speaker = speaker(source, pos, props);
                    if !perform(&mut state, runner, &speaker, game_time, &mut self.outputs) {
                        return;
                    }
                } else {
                    state.success_count = 0;
                }
            }
            self.keep(source, pos, block, &before, &state, updated);
        }
        tracing::warn!("Command Block chain tried to execute more than {limit} steps!");
    }

    /// Drains the feedback from this tick's command blocks. The region sends it to operators
    /// when `command_block_output` is enabled, matching vanilla's broadcast to permission level 2.
    pub fn take_outputs(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.outputs)
    }
}

/// Vanilla `PistonBaseBlock.isPushable`: command blocks are not movable. Pistons are not in
/// this tree yet (another worker owns them); this is the check their push table must call.
#[cfg_attr(not(test), allow(dead_code))]
pub fn is_unmovable(state: u16) -> bool {
    blocks::state(state).is_some_and(|(name, _)| Mode::of_block(name).is_some())
}

#[cfg(test)]
mod tests {
    use super::super::commands_data::{BlockData, apply_block};
    use super::*;
    use ferrite_nbt::snbt;
    use std::collections::HashMap;
    use std::sync::Arc;

    /// The answer inside `LastOutput`, after checking the `[HH:mm:ss] ` in front of it.
    fn tracked_output(state: &State) -> String {
        let Some(Tag::Compound(output)) = &state.last_output else {
            panic!("no output: {:?}", state.last_output);
        };
        let Some(Tag::String(time)) = output.get("text") else {
            panic!("no time: {output:?}");
        };
        assert!(
            chrono::NaiveTime::parse_from_str(time, "[%H:%M:%S] ").is_ok(),
            "{time:?}"
        );
        let Some(Tag::List(ferrite_nbt::List::Compound(extra))) = output.get("extra") else {
            panic!("no answer: {output:?}");
        };
        assert_eq!(extra.len(), 1);
        snbt::format(&Tag::Compound(extra[0].clone()))
    }

    #[derive(Default)]
    struct Recorder {
        runs: Vec<(String, [i32; 3])>,
    }

    impl Runner for Recorder {
        fn run(&mut self, speaker: &Speaker, command: &str) -> Ran {
            let pos = speaker.origin.map(|axis| axis.floor() as i32);
            self.runs.push((command.to_owned(), pos));
            let failed = command.starts_with("fail");
            Ran {
                successes: i32::from(!failed),
                output: Some(if failed {
                    (format!("unknown command '{command}'"), false)
                } else {
                    (format!("ran '{command}'"), true)
                }),
            }
        }
    }

    async fn source() -> Arc<AnvilChunkSource> {
        let source = AnvilChunkSource::new_memory();
        load(&source, 0, 0).await;
        source
    }

    /// Generates one chunk of the flat test world, so blocks in it can be edited.
    async fn load(source: &Arc<AnvilChunkSource>, x: i32, z: i32) {
        while source.get(x, z, 0).is_none() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }

    fn state_of(block: &str, facing: &str, conditional: bool) -> u16 {
        ferrite_data::blocks::state_id(
            block,
            &[
                ("facing", facing),
                ("conditional", if conditional { "true" } else { "false" }),
            ],
        )
        .expect("command block state")
    }

    fn place(source: &AnvilChunkSource, pos: [i32; 3], block: &str, facing: &str) -> State {
        source
            .set_block(
                pos[0],
                pos[1],
                pos[2],
                u32::from(state_of(block, facing, false)),
            )
            .unwrap();
        ensure(source, pos, block).expect("block entity")
    }

    fn write(source: &AnvilChunkSource, pos: [i32; 3], block: &str, f: impl FnOnce(&mut State)) {
        let mut state = ensure(source, pos, block).expect("block entity");
        f(&mut state);
        assert!(store(source, pos, block, &state));
    }

    fn power_grid(power: &HashMap<[i32; 3], u8>) -> impl Fn([i32; 3]) -> u8 + '_ {
        move |pos| power.get(&pos).copied().unwrap_or(0)
    }

    #[test]
    fn modes_map_to_their_blocks_and_protocol_ids() {
        for (id, block) in BLOCKS.iter().enumerate() {
            let mode = Mode::of_block(block).unwrap();
            assert_eq!(mode.block(), *block);
            assert_eq!(Mode::from_id(mode.id()), Some(mode), "{id}");
        }
        // Vanilla `CommandBlockEntity.Mode`: SEQUENCE, AUTO, REDSTONE.
        assert_eq!(Mode::from_id(0), Some(Mode::Chain));
        assert_eq!(Mode::from_id(1), Some(Mode::Repeat));
        assert_eq!(Mode::from_id(2), Some(Mode::Impulse));
        assert_eq!(Mode::of_block("minecraft:stone"), None);
        assert_eq!(Mode::from_id(3), None);
    }

    #[test]
    fn state_round_trips_every_vanilla_key() {
        let mut state = State::new(Mode::Chain);
        state.command = "say hi".into();
        state.auto = true;
        state.condition_met = true;
        state.powered = true;
        state.track_output = false;
        state.last_execution = 41;
        state.last_output = Some(Tag::String("{\"text\":\"hi\"}".into()));
        state.success_count = 1;
        let mut data = Compound::new();
        data.insert("Custom".into(), Tag::Int(5));
        state.save(&mut data);
        assert_eq!(State::load(Mode::Chain, &data), state);
        // Keys this module does not own survive.
        assert_eq!(data.get("Custom"), Some(&Tag::Int(5)));
        assert_eq!(state.mode.block(), "minecraft:chain_command_block");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn nbt_round_trips_through_data_merge_and_get() {
        let source = source().await;
        let pos = [0, 70, 0];
        place(&source, pos, BLOCKS[0], "east");
        assert_eq!(source.block_entity(0, 70, 0).unwrap().type_id, 23);
        // `/data merge block 0 70 0 {Command:"say hi",auto:1b,TrackOutput:1b}`
        let data = snbt::parse("{Command:\"say hi\",auto:1b,TrackOutput:1b}").unwrap();
        apply_block(
            Some(&source),
            &BlockData::Merge {
                pos,
                data: data.clone(),
            },
        )
        .unwrap();
        let entity = source.block_entity(0, 70, 0).unwrap();
        let state = State::load(Mode::Impulse, &entity.data);
        assert_eq!(state.command, "say hi");
        assert!(state.auto);
        assert!(state.track_output);
        // `/data get block 0 70 0 Command` sees the merged value.
        let feedback = apply_block(
            Some(&source),
            &BlockData::Get {
                pos,
                path: "Command".into(),
                scale: None,
            },
        )
        .unwrap();
        assert!(feedback.0.text.contains("say hi"), "{}", feedback.0.text);
        // A state rewrite keeps the rest of the NBT (for example a custom key).
        let mut state = state;
        state.last_execution = 9;
        source
            .update_block_entity(0, 70, 0, |entity| {
                entity
                    .as_mut()
                    .unwrap()
                    .data
                    .insert("Custom".into(), Tag::Int(7));
                (true, ())
            })
            .unwrap();
        assert!(store(&source, pos, BLOCKS[0], &state));
        let entity = source.block_entity(0, 70, 0).unwrap();
        assert_eq!(entity.data.get("Custom"), Some(&Tag::Int(7)));
        assert_eq!(State::load(Mode::Impulse, &entity.data), state);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn setblock_nbt_creates_the_block_entity() {
        let source = source().await;
        let pos = [7, 70, 0];
        source
            .set_block(7, 70, 0, u32::from(state_of(BLOCKS[0], "east", false)))
            .unwrap();
        let Tag::Compound(data) = snbt::parse("{Command:\"say hi\",auto:1b,Custom:3}").unwrap()
        else {
            panic!("compound tag");
        };
        assert!(place_with(&source, pos, BLOCKS[0], &data));
        let entity = source.block_entity(7, 70, 0).unwrap();
        let state = State::load(Mode::Impulse, &entity.data);
        assert_eq!(state.command, "say hi");
        assert!(state.auto);
        // Keys that are not command block fields are kept by the new block entity.
        assert_eq!(entity.data.get("Custom"), Some(&Tag::Int(3)));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn impulse_runs_once_per_rising_edge() {
        let source = source().await;
        let pos = [0, 70, 0];
        place(&source, pos, BLOCKS[0], "east");
        write(&source, pos, BLOCKS[0], |state| {
            state.command = "say hi".into()
        });
        let mut blocks = CommandBlocks::default();
        blocks.track(pos);
        let mut power = HashMap::new();
        let mut runner = Recorder::default();
        blocks.tick(&source, &power_grid(&power), &mut runner, 1);
        assert!(
            runner.runs.is_empty(),
            "unpowered impulse block must not run"
        );
        power.insert(pos, 15);
        blocks.tick(&source, &power_grid(&power), &mut runner, 2);
        assert_eq!(runner.runs.len(), 1);
        // Still powered: no second run.
        blocks.tick(&source, &power_grid(&power), &mut runner, 3);
        blocks.tick(&source, &power_grid(&power), &mut runner, 4);
        assert_eq!(runner.runs.len(), 1);
        // Falling edge, then a new rising edge runs again.
        power.remove(&pos);
        blocks.tick(&source, &power_grid(&power), &mut runner, 5);
        power.insert(pos, 15);
        blocks.tick(&source, &power_grid(&power), &mut runner, 6);
        assert_eq!(runner.runs.len(), 2);
        assert_eq!(runner.runs[1].1, pos);
        let entity = source.block_entity(0, 70, 0).unwrap();
        let state = State::load(Mode::Impulse, &entity.data);
        assert!(state.powered);
        assert_eq!(state.success_count, 1);
        assert_eq!(
            tracked_output(&state),
            "{text:\"ran 'say hi'\"}",
            "TrackOutput defaults to on"
        );
    }

    /// A repeating command block outside the simulation distance does not run, and runs again
    /// once the chunk ticks.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_command_block_outside_the_simulation_distance_does_not_run() {
        let source = source().await;
        let pos = [2, 70, 0];
        place(&source, pos, BLOCKS[2], "south");
        write(&source, pos, BLOCKS[2], |state| {
            state.command = "say tick".into();
            state.auto = true;
            state.update_last_execution = false;
        });
        let mut blocks = CommandBlocks::default();
        blocks.track(pos);
        let power = HashMap::new();
        let mut runner = Recorder::default();
        for tick in 1..=5 {
            blocks.tick_in(&source, &power_grid(&power), &mut runner, tick, &|_, _| {
                false
            });
        }
        assert!(runner.runs.is_empty(), "frozen");
        blocks.tick_in(&source, &power_grid(&power), &mut runner, 6, &|_, _| true);
        assert_eq!(runner.runs.len(), 1, "it resumes");
    }

    /// A chain goes on into a chunk that does not tick itself, as in vanilla.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_chain_runs_on_into_a_frozen_chunk() {
        let source = source().await;
        let head = [1, 70, 0];
        let link = [1, 70, 1];
        place(&source, head, BLOCKS[2], "south");
        write(&source, head, BLOCKS[2], |state| {
            state.command = "say head".into();
            state.auto = true;
            state.update_last_execution = false;
        });
        place(&source, link, BLOCKS[1], "south");
        write(&source, link, BLOCKS[1], |state| {
            state.command = "say link".into();
            state.auto = true;
        });
        let mut blocks = CommandBlocks::default();
        blocks.track(head);
        let power = HashMap::new();
        let mut runner = Recorder::default();
        // The head's column ticks, the link's does not.
        blocks.tick_in(&source, &power_grid(&power), &mut runner, 1, &|_, z| z == 0);
        let ran: Vec<_> = runner.runs.iter().map(|(_, pos)| *pos).collect();
        assert_eq!(ran, vec![head, link]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn repeat_runs_every_tick_while_powered_and_auto_bypasses_redstone() {
        let source = source().await;
        let pos = [2, 70, 0];
        place(&source, pos, BLOCKS[2], "south");
        write(&source, pos, BLOCKS[2], |state| {
            state.command = "say tick".into();
            // Runs every tick with the same game time; each tick gets a new one below.
            state.update_last_execution = false;
        });
        let mut blocks = CommandBlocks::default();
        blocks.track(pos);
        let mut power = HashMap::new();
        let mut runner = Recorder::default();
        for tick in 1..=3 {
            blocks.tick(&source, &power_grid(&power), &mut runner, tick);
        }
        assert!(runner.runs.is_empty(), "unpowered and not automatic");
        power.insert(pos, 15);
        for tick in 4..=6 {
            blocks.tick(&source, &power_grid(&power), &mut runner, tick);
        }
        assert_eq!(runner.runs.len(), 3, "one run per tick while powered");
        // `auto` runs without redstone.
        power.remove(&pos);
        write(&source, pos, BLOCKS[2], |state| state.auto = true);
        for tick in 7..=9 {
            blocks.tick(&source, &power_grid(&power), &mut runner, tick);
        }
        assert_eq!(runner.runs.len(), 6);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn chain_follows_its_predecessor_and_conditional_blocks_skip_failures() {
        let source = source().await;
        let impulse = [0, 70, 0];
        let chain = [1, 70, 0];
        place(&source, impulse, BLOCKS[0], "east");
        place(&source, chain, BLOCKS[1], "east");
        write(&source, impulse, BLOCKS[0], |state| {
            state.command = "say a".into()
        });
        write(&source, chain, BLOCKS[1], |state| {
            state.command = "say b".into();
            state.auto = true;
        });
        let mut blocks = CommandBlocks::default();
        blocks.track(impulse);
        blocks.track(chain);
        let mut power = HashMap::new();
        let mut runner = Recorder::default();
        power.insert(impulse, 15);
        blocks.tick(&source, &power_grid(&power), &mut runner, 1);
        assert_eq!(
            runner
                .runs
                .iter()
                .map(|(command, _)| command.as_str())
                .collect::<Vec<_>>(),
            vec!["say a", "say b"],
            "the chain block runs in the same tick as its predecessor"
        );
        let entity = source.block_entity(1, 70, 0).unwrap();
        assert!(State::load(Mode::Chain, &entity.data).condition_met);

        // A failing predecessor skips a conditional chain block and records conditionMet=false.
        let source2 = source.clone();
        let far = [5, 70, 0];
        let chain2 = [6, 70, 0];
        place(&source2, far, BLOCKS[0], "east");
        source2
            .set_block(6, 70, 0, u32::from(state_of(BLOCKS[1], "east", true)))
            .unwrap();
        write(&source2, far, BLOCKS[0], |state| {
            state.command = "fail here".into()
        });
        ensure(&source2, chain2, BLOCKS[1]);
        write(&source2, chain2, BLOCKS[1], |state| {
            state.command = "say never".into();
            state.auto = true;
        });
        let mut blocks = CommandBlocks::default();
        blocks.track(far);
        blocks.track(chain2);
        let mut power = HashMap::new();
        power.insert(far, 15);
        let mut runner = Recorder::default();
        blocks.tick(&source2, &power_grid(&power), &mut runner, 2);
        assert_eq!(
            runner
                .runs
                .iter()
                .map(|(command, _)| command.as_str())
                .collect::<Vec<_>>(),
            vec!["fail here"]
        );
        let entity = source2.block_entity(6, 70, 0).unwrap();
        let state = State::load(Mode::Chain, &entity.data);
        assert!(!state.condition_met);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn command_block_output_is_drained_for_the_region() {
        let source = source().await;
        let pos = [2, 70, 0];
        place(&source, pos, BLOCKS[0], "east");
        write(&source, pos, BLOCKS[0], |state| {
            state.command = "say out".into();
        });
        let mut blocks = CommandBlocks::default();
        blocks.track(pos);
        let mut runner = Recorder::default();
        let mut power = HashMap::new();
        power.insert(pos, 15);
        blocks.tick(&source, &power_grid(&power), &mut runner, 1);
        assert_eq!(
            blocks.take_outputs(),
            vec![("@".to_owned(), "ran 'say out'".to_owned())]
        );
        assert!(blocks.take_outputs().is_empty(), "outputs drain once");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn last_execution_guards_a_second_run_in_the_same_tick() {
        let source = source().await;
        let pos = [3, 70, 0];
        place(&source, pos, BLOCKS[2], "east");
        write(&source, pos, BLOCKS[2], |state| {
            state.command = "say once".into();
            state.auto = true;
        });
        let mut blocks = CommandBlocks::default();
        blocks.track(pos);
        let mut runner = Recorder::default();
        let power = HashMap::new();
        // Two ticks with the same game time: `UpdateLastExecution` (default on) writes the
        // time on the first run, and the guard skips the second.
        blocks.tick(&source, &power_grid(&power), &mut runner, 10);
        blocks.tick(&source, &power_grid(&power), &mut runner, 10);
        assert_eq!(runner.runs.len(), 1);
        let entity = source.block_entity(3, 70, 0).unwrap();
        assert_eq!(State::load(Mode::Repeat, &entity.data).last_execution, 10);
        // Turning `UpdateLastExecution` off (with the stale time cleared) removes the guard:
        // this is the documented reason a chain loop needs the explicit cap.
        write(&source, pos, BLOCKS[2], |state| {
            state.update_last_execution = false;
            state.last_execution = 0;
        });
        blocks.tick(&source, &power_grid(&power), &mut runner, 10);
        assert_eq!(runner.runs.len(), 2);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_chain_loop_stops_at_the_sequence_limit() {
        let source = source().await;
        load(&source, 1, 0).await;
        let first = [20, 70, 0];
        let second = [21, 70, 0];
        source
            .set_block(20, 70, 0, u32::from(state_of(BLOCKS[1], "east", false)))
            .unwrap();
        source
            .set_block(21, 70, 0, u32::from(state_of(BLOCKS[1], "west", false)))
            .unwrap();
        ensure(&source, first, BLOCKS[1]);
        ensure(&source, second, BLOCKS[1]);
        for pos in [first, second] {
            write(&source, pos, BLOCKS[1], |state| {
                state.command = "say loop".into();
                state.update_last_execution = false;
                state.auto = true;
            });
        }
        let mut blocks = CommandBlocks::default();
        let mut runner = Recorder::default();
        let props = block_at(&source, second).unwrap().1;
        blocks.run_chain(
            &source,
            &|_| 0,
            &mut runner,
            30,
            second,
            props,
            &mut Vec::new(),
        );
        assert_eq!(
            runner.runs.len() as u64,
            ferrite_command::limits::max_sequence()
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_repeating_block_that_keeps_failing_goes_on() {
        let source = source().await;
        load(&source, 1, 0).await;
        let pos = [30, 70, 0];
        place(&source, pos, BLOCKS[2], "east");
        write(&source, pos, BLOCKS[2], |state| {
            state.command = "fail always".into();
            state.auto = true;
        });
        let mut blocks = CommandBlocks::default();
        blocks.track(pos);
        let mut runner = Recorder::default();
        let power = HashMap::new();
        for tick in 1..=40 {
            blocks.tick(&source, &power_grid(&power), &mut runner, tick);
        }
        assert_eq!(runner.runs.len(), 40);
        let entity = source.block_entity(30, 70, 0).unwrap();
        let state = State::load(Mode::Repeat, &entity.data);
        assert_eq!(state.success_count, 0);
        assert_eq!(
            tracked_output(&state),
            "{text:\"\",color:\"red\",extra:[{text:\"unknown command 'fail always'\"}]}"
        );
    }

    /// `CommandBlock.tick`: a conditional impulse or repeating block needs the command block
    /// behind it to have succeeded, and a chain block neither powered nor automatic is passed by.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn conditions_and_skipped_chain_blocks_follow_vanilla() {
        let source = source().await;
        let at = |x: i32| [x, 70, 4];
        for (x, block, conditional, command) in [
            (0, BLOCKS[0], false, "fail first"),
            (1, BLOCKS[0], true, "say conditional"),
            (4, BLOCKS[0], false, "say head"),
            (5, BLOCKS[1], false, "say off"),
            (6, BLOCKS[1], false, "say on"),
            (7, BLOCKS[1], true, "say too"),
        ] {
            source
                .set_block(x, 70, 4, u32::from(state_of(block, "east", conditional)))
                .unwrap();
            write(&source, at(x), block, |state| {
                state.command = command.into();
                state.auto = x >= 6;
            });
        }
        let mut blocks = CommandBlocks::default();
        for x in [0, 1, 4, 5, 6, 7] {
            blocks.track(at(x));
        }
        let mut runner = Recorder::default();
        let power = HashMap::from([(at(0), 15), (at(1), 15), (at(4), 15)]);
        blocks.tick(&source, &power_grid(&power), &mut runner, 1);
        let ran: Vec<_> = runner.runs.iter().map(|(line, _)| line.as_str()).collect();
        assert_eq!(ran, vec!["fail first", "say head", "say on", "say too"]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn blocks_changed_discovers_a_command_block_next_to_a_lever() {
        let source = source().await;
        load(&source, 2, 0).await;
        source
            .set_block(40, 70, 0, u32::from(state_of(BLOCKS[0], "east", false)))
            .unwrap();
        let mut blocks = CommandBlocks::default();
        // A lever at 40 70 -1 turns on; its neighbour set includes the command block.
        blocks.blocks_changed(&source, &[[40, 70, -1]]);
        assert_eq!(blocks.len(), 1);
        // The command block itself changing is discovered too.
        source
            .set_block(45, 70, 0, u32::from(state_of(BLOCKS[2], "east", false)))
            .unwrap();
        blocks.blocks_changed(&source, &[[45, 70, 0]]);
        assert_eq!(blocks.len(), 2);
    }

    #[test]
    fn command_blocks_are_unmovable_by_pistons() {
        for block in BLOCKS {
            let state = state_of(block, "north", false);
            assert!(is_unmovable(state), "{block} must not be pushed");
        }
        assert!(!is_unmovable(
            ferrite_data::blocks::default_state("minecraft:stone").unwrap()
        ));
    }
}
