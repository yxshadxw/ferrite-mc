//! Region-local redstone, following the vanilla block classes:
//! `RedStoneWireBlock`, `LeverBlock`, `ButtonBlock`, `PressurePlateBlock`,
//! `RedstoneTorchBlock`/`RedstoneWallTorchBlock`, `RedstoneBlock`, `ObserverBlock`,
//! `TargetBlock`, `DaylightDetectorBlock`, `DiodeBlock` (`RepeaterBlock`) and
//! `ComparatorBlock`, plus the blocks they drive (`RedstoneLampBlock`, `DoorBlock`,
//! `TrapDoorBlock`, `FenceGateBlock`, `NoteBlock`, `TntBlock`, `PoweredRailBlock`).
//!
//! Like the neighbour and fluid systems, only chunks this region holds may be read or
//! written. Signal propagation mirrors vanilla's two notions of power:
//!
//! - weak power (`BlockState.getSignal`) reaches a directly adjacent wire or consumer;
//! - strong power (`BlockState.getDirectSignal`) also travels through one conductive block,
//!   which is why a torch attached to a stone block powers wire on top of that stone.
//!
//! Wire networks are recomputed as a connected component (bounded by [`WIRE_LIMIT`]) with a
//! highest-power-first relaxation, so removing a source anywhere in a loop settles instead of
//! keeping a stale value. Delayed components use the region's own scheduled block ticks
//! (`Level.scheduleTick`), advanced once per region tick.

use super::piston::{self, PistonWorld};
use super::{
    fluid::RegionFluidWorld,
    fx::{FxMap, FxSet},
    region::Signal,
};
use ferrite_data::block_props::NoteBlockInstrument;
use ferrite_data::blocks;
use ferrite_math::Direction;
// [PATCH NOTE] Replaced SipHash HashMap/HashSet with FxMap/FxSet for internal `[i32; 3]`
// redstone propagation maps (preserving `std::collections::HashMap` on public `set_chest_viewers`).
use std::cmp::Reverse;
use std::collections::{BinaryHeap, VecDeque};

/// A scheduled tick as ordered by the queue: `(time, priority, insertion order, pos, kind)`.
type QueuedTick = (u64, i8, u64, [i32; 3], Kind);

/// Vanilla `Block.UPDATE_LIMIT` scale for one region tick's redstone work.
const UPDATE_LIMIT: usize = 4096;
/// Longest wire network recomputed from scratch; bigger networks update incrementally.
const WIRE_LIMIT: usize = 4096;
/// Vanilla `RedstoneTorchBlock.RECENT_TOGGLE_TIMER` and `MAX_RECENT_TOGGLES`.
const TORCH_TOGGLE_WINDOW: u64 = 60;
const TORCH_MAX_TOGGLES: usize = 8;
/// `scheduleTick(pos, block, 160)` after a burnout.
const TORCH_BURNOUT_TICKS: u64 = 160;
/// Vanilla button press lengths: stone 1 s, wooden 1.5 s.
const STONE_BUTTON_TICKS: u64 = 20;
const WOOD_BUTTON_TICKS: u64 = 30;

const POWER: [&str; 16] = [
    "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15",
];
/// A cross-region wake: the block to re-evaluate (in the other region) and the block here
/// whose change caused it. Blocks that watch a face (observers) need to know which one.
pub type Wake = ([i32; 3], [i32; 3]);

/// Block access for the engine. `block` returns `None` for chunks this region does not own,
/// so a signal never leaks into another region's territory (Folia ownership).
pub trait RedstoneWorld {
    fn block(&self, pos: [i32; 3]) -> Option<u16>;
    fn set_block(&mut self, pos: [i32; 3], state: u16);
    /// The power a daylight detector gives at `pos`.
    fn daylight(&self, pos: [i32; 3], inverted: bool) -> u8;

    /// Read a block across a region boundary for power computation. Unlike [`Self::block`],
    /// this may see a loaded chunk another region owns. The read is never accompanied by a
    /// write, so a network still stops at the boundary.
    fn signal_block(&self, pos: [i32; 3]) -> Option<u16> {
        self.block(pos)
    }

    /// Ask the regions owning the `Wake` targets to re-evaluate redstone there. The default is a
    /// no-op for local worlds and tests.
    fn wake_redstone(&mut self, _wakes: &[Wake]) {}

    /// Vanilla `BlockState.getAnalogOutputSignal` for a container (`hasAnalogOutputSignal`),
    /// which a comparator compares instead of the block's weak power.
    fn container_signal(&self, _pos: [i32; 3]) -> Option<u8> {
        None
    }

    /// Whether the chunk of `pos` is block ticking. Scheduled redstone ticks, pressure plates
    /// and daylight detectors in a frozen chunk wait for a player; instant power propagation
    /// is not a tick and still runs.
    fn ticking(&self, _pos: [i32; 3]) -> bool {
        true
    }

    /// Whether plugins let `who` press the plate.
    fn may_press(&mut self, _plate: [i32; 3], _who: uuid::Uuid) -> bool {
        true
    }
}

impl<H: std::hash::BuildHasher> RedstoneWorld for RegionFluidWorld<'_, H> {
    fn may_press(&mut self, plate: [i32; 3], who: uuid::Uuid) -> bool {
        self.decide(true, |plugins| plugins.presses(plate, who))
    }

    fn ticking(&self, pos: [i32; 3]) -> bool {
        RegionFluidWorld::ticking(self, pos[0], pos[2])
    }

    fn block(&self, pos: [i32; 3]) -> Option<u16> {
        if !self.owns(pos[0], pos[2]) {
            return None;
        }
        self.read_block_opt(pos[0], pos[1], pos[2])
            .and_then(|state| u16::try_from(state).ok())
    }

    fn set_block(&mut self, pos: [i32; 3], state: u16) {
        ferrite_fluid::FluidWorld::set_block(self, pos[0], pos[1], pos[2], u32::from(state));
    }

    fn daylight(&self, pos: [i32; 3], inverted: bool) -> u8 {
        RegionFluidWorld::daylight(self, pos, inverted)
    }

    fn signal_block(&self, pos: [i32; 3]) -> Option<u16> {
        self.read_block_opt(pos[0], pos[1], pos[2])
            .and_then(|state| u16::try_from(state).ok())
    }

    fn wake_redstone(&mut self, wakes: &[Wake]) {
        let Some(signals) = &self.signals else {
            return;
        };
        let wakes: Vec<_> = wakes
            .iter()
            .copied()
            .filter(|(pos, _)| self.read_block_opt(pos[0], pos[1], pos[2]).is_some())
            .collect();
        if !wakes.is_empty() {
            let _ = signals.send(Signal::RedstoneChange {
                dimension: self.source.dimension(),
                positions: wakes,
            });
        }
    }

    fn container_signal(&self, pos: [i32; 3]) -> Option<u8> {
        let state = self.signal_block(pos)?;
        let (name, _) = blocks::state(state)?;
        match name.strip_prefix("minecraft:").unwrap_or(name) {
            // `CrafterBlockEntity.getRedstoneSignal`: every filled or disabled slot counts.
            "crafter" => return Some(super::dispenser::crafter_signal(self.source, pos)),
            "chiseled_bookshelf" => {
                return Some(super::bookshelf::load(self.source, pos).comparator_signal());
            }
            "jukebox" => return Some(super::jukebox::comparator_signal(self.source, pos)),
            "lectern" => {
                return Some(if property_bool(state, "has_book") {
                    super::block_entities_extra::lectern_signal(self.source, pos)
                } else {
                    0
                });
            }
            "sculk_sensor" | "calibrated_sculk_sensor" => {
                let active = property(state, "sculk_sensor_phase") == Some("active");
                let frequency = if active {
                    super::sculk::last_frequency(self.source, pos)
                } else {
                    0
                };
                return Some(frequency);
            }
            "decorated_pot" => {
                return Some(super::block_entities_extra::pot_signal(self.source, pos));
            }
            "command_block" | "chain_command_block" | "repeating_command_block" => {
                let entity = self.source.block_entity(pos[0], pos[1], pos[2]);
                return Some(
                    match entity.as_ref().and_then(|e| e.data.get("SuccessCount")) {
                        Some(ferrite_nbt::Tag::Int(count)) => (*count).clamp(0, 15) as u8,
                        _ => 0,
                    },
                );
            }
            _ if is_shelf(state) => {
                let items = super::block_container::load_slots(self.source, pos, 3);
                return Some(
                    (0..3)
                        .filter(|&slot| !items[slot].is_empty())
                        .map(|slot| 1 << slot)
                        .sum(),
                );
            }
            _ => {}
        }
        let size = super::block_container::inventory_slots(name)?;
        let mut items = super::block_container::load_slots(self.source, pos, size);
        // `ChestBlock.getContainer`: both halves of a large chest.
        if let Some(other) = super::block_container::chest_partner(state)
            && let step = offset(pos, other)
            && let Some(half) = self.signal_block(step)
            && blocks::state(half).is_some_and(|(other, _)| other == name)
            && super::block_container::chest_partner(half) == Some(other.opposite())
        {
            items.extend(super::block_container::load_slots(self.source, step, size));
        }
        Some(super::hopper::comparator_signal(&items))
    }
}

fn name(state: u16) -> Option<&'static str> {
    blocks::state(state).map(|(name, _)| name.strip_prefix("minecraft:").unwrap_or(name))
}

fn property(state: u16, key: &str) -> Option<&'static str> {
    let (_, props) = blocks::state(state)?;
    props
        .iter()
        .find(|(name, _)| *name == key)
        .map(|(_, value)| *value)
}

fn property_bool(state: u16, key: &str) -> bool {
    property(state, key) == Some("true")
}

fn property_u8(state: u16, key: &str) -> Option<u8> {
    property(state, key)?.parse().ok()
}

/// The same block state with some properties replaced (`BlockState.setValue`).
fn with_properties(state: u16, changes: &[(&str, &str)]) -> Option<u16> {
    let (name, props) = blocks::state(state)?;
    let mut updated = [("", ""); 16];
    if props.len() <= updated.len() {
        for (dst, &(key, value)) in updated.iter_mut().zip(props.iter()) {
            let value = changes
                .iter()
                .find(|(changed, _)| *changed == key)
                .map_or(value, |(_, value)| *value);
            *dst = (key, value);
        }
        return blocks::state_id(name, &updated[..props.len()]);
    }
    let props: Vec<(&str, &str)> = props
        .iter()
        .map(|&(key, value)| {
            let value = changes
                .iter()
                .find(|(changed, _)| *changed == key)
                .map_or(value, |(_, value)| *value);
            (key, value)
        })
        .collect();
    blocks::state_id(name, &props)
}

/// `NoteBlock.useWithoutItem`: `BlockState.cycle(NOTE)` steps the note through 0..24.
pub(crate) fn cycle_note(state: u16) -> Option<u16> {
    let note = property_u8(state, "note")?;
    let next = if note >= 24 { 0 } else { note + 1 }.to_string();
    with_properties(state, &[("note", next.as_str())])
}

/// `NoteBlock.setInstrument`: the block above decides when its instrument works above a note
/// block (a mob head); otherwise the block below does, unless it is a base-block instrument,
/// which leaves the note block as a `harp`. Returns `None` for states without an instrument.
pub(crate) fn note_block_instrument(state: u16, above: u16, below: u16) -> Option<u16> {
    property(state, "instrument")?;
    let above_instrument = ferrite_data::block_props::get(above).instrument;
    let instrument = if above_instrument.works_above_note_block() {
        above_instrument
    } else {
        let below_instrument = ferrite_data::block_props::get(below).instrument;
        if below_instrument.works_above_note_block() {
            NoteBlockInstrument::Harp
        } else {
            below_instrument
        }
    };
    with_properties(state, &[("instrument", instrument.name())])
}

/// `NoteBlock.triggerEvent` for a block state: the sound and pitch to play, or `None` when the
/// note is silent because a base-block instrument is covered by the block above it.
pub(crate) fn note_block_play(
    instrument: NoteBlockInstrument,
    note: u8,
    above_air: bool,
) -> Option<(&'static str, f32)> {
    let sound = instrument.sound()?;
    if !instrument.is_tunable() {
        return Some((sound, 1.0));
    }
    if !above_air {
        return None;
    }
    let pitch = 2.0f64.powf((f64::from(note) - 12.0) / 12.0) as f32;
    Some((sound, pitch))
}

/// `SkullBlockEntity.noteBlockSound`: the custom sound a player head above a note block plays,
/// or `None` when it has none (vanilla then keeps the note block silent).
pub(crate) fn skull_note_sound(data: &ferrite_nbt::Compound) -> Option<String> {
    match data.get("note_block_sound") {
        Some(ferrite_nbt::Tag::String(sound)) if !sound.is_empty() => Some(sound.clone()),
        _ => None,
    }
}

/// Toggle a boolean property (`LeverBlock.use`).
fn toggle(state: u16, key: &str) -> Option<u16> {
    let value = if property_bool(state, key) {
        "false"
    } else {
        "true"
    };
    with_properties(state, &[(key, value)])
}

fn direction_of(name: &str) -> Option<Direction> {
    match name {
        "down" => Some(Direction::Down),
        "up" => Some(Direction::Up),
        "north" => Some(Direction::North),
        "south" => Some(Direction::South),
        "west" => Some(Direction::West),
        "east" => Some(Direction::East),
        _ => None,
    }
}

fn facing(state: u16) -> Option<Direction> {
    direction_of(property(state, "facing")?)
}

fn offset(pos: [i32; 3], direction: Direction) -> [i32; 3] {
    let (dx, dy, dz) = direction.step();
    [pos[0] + dx, pos[1] + dy, pos[2] + dz]
}

mod tripwire;

/// What the hot redstone loops ask about a block state, as bits of one number per state, so they
/// do not compare block names.
mod class {
    use super::{blocks, can_hold_wire_by_name, is_signal_source_by_name, name, reacts};

    pub(super) const WIRE: u16 = 1;
    /// `BlockState.isRedstoneConductor`.
    pub(super) const CONDUCTOR: u16 = 1 << 1;
    /// `BlockState.isSignalSource`; every block that can emit any signal is one.
    pub(super) const SOURCE: u16 = 1 << 2;
    pub(super) const PISTON: u16 = 1 << 3;
    /// A wire on top of this block is reachable from the side (`canSurviveOn` or a trapdoor).
    pub(super) const HOLDS_WIRE: u16 = 1 << 4;
    /// `Redstone::update_component` does something for this block.
    pub(super) const REACTS: u16 = 1 << 5;
    /// It breaks as soon as it hears of a change without a block that holds it.
    pub(super) const NEEDS_FLOOR: u16 = 1 << 6;
    pub(super) const DISPENSES: u16 = 1 << 7;
    pub(super) const LIQUID: u16 = 1 << 8;
    /// A rail that curves.
    pub(super) const TRACK: u16 = 1 << 9;
    /// A block that a comparator reads (`hasAnalogOutputSignal`).
    pub(super) const ANALOG: u16 = 1 << 10;

    pub(super) fn of(state: u16) -> u16 {
        static TABLE: std::sync::LazyLock<Box<[u16]>> = std::sync::LazyLock::new(|| {
            (0..blocks::STATE_COUNT)
                .map(|id| {
                    let state = id as u16;
                    let name = name(state).unwrap_or("");
                    let bit = |on: bool, bit: u16| if on { bit } else { 0 };
                    bit(name == "redstone_wire", WIRE)
                        | bit(
                            ferrite_data::block_props::get(state).is_redstone_conductor,
                            CONDUCTOR,
                        )
                        | bit(is_signal_source_by_name(name), SOURCE)
                        | bit(matches!(name, "piston" | "sticky_piston"), PISTON)
                        | bit(
                            name.ends_with("_trapdoor") || can_hold_wire_by_name(state, name),
                            HOLDS_WIRE,
                        )
                        | bit(reacts(name), REACTS)
                        | bit(
                            matches!(name, "redstone_wire" | "repeater" | "comparator")
                                || name.ends_with("rail"),
                            NEEDS_FLOOR,
                        )
                        | bit(
                            matches!(name, "dispenser" | "dropper" | "crafter"),
                            DISPENSES,
                        )
                        | bit(ferrite_fluid::is_liquid_block(u32::from(state)), LIQUID)
                        | bit(name == "rail", TRACK)
                        | bit(
                            super::analog_property_signal(state).is_some() || holds_signal(name),
                            ANALOG,
                        )
                })
                .collect()
        });
        TABLE.get(usize::from(state)).copied().unwrap_or(0)
    }

    /// The blocks whose strength comes from what is in them or on them.
    fn holds_signal(name: &str) -> bool {
        matches!(
            name,
            "barrel"
                | "brewing_stand"
                | "chiseled_bookshelf"
                | "crafter"
                | "creaking_heart"
                | "decorated_pot"
                | "detector_rail"
                | "dispenser"
                | "dropper"
                | "hopper"
                | "furnace"
                | "blast_furnace"
                | "smoker"
                | "jukebox"
                | "lectern"
                | "test_block"
        ) || name.ends_with("chest")
            || name.ends_with("shulker_box")
            || name.ends_with("command_block")
            || name.ends_with("sculk_sensor")
            || name.ends_with("_shelf")
    }

    pub(super) fn has(state: u16, bits: u16) -> bool {
        of(state) & bits != 0
    }
}

fn is_wire(state: u16) -> bool {
    class::has(state, class::WIRE)
}

/// The power and sides (north, east, south, west; index into [`SIDES`]) of every wire state,
/// and the state for each combination.
struct WireStates {
    first: u16,
    decoded: Vec<Option<(u8, [u8; 4])>>,
    encoded: Vec<u16>,
}

const SIDES: [&str; 3] = ["none", "side", "up"];

impl WireStates {
    fn get() -> &'static Self {
        static STATES: std::sync::LazyLock<WireStates> = std::sync::LazyLock::new(|| {
            let wires: Vec<u16> = (0..blocks::STATE_COUNT as u16)
                .filter(|&s| is_wire(s))
                .collect();
            let (first, last) = (wires[0], wires[wires.len() - 1]);
            let mut states = WireStates {
                first,
                decoded: vec![None; usize::from(last - first) + 1],
                encoded: vec![0; POWER.len() * 81],
            };
            for state in wires {
                let power = property_u8(state, "power").expect("a wire has a power");
                let sides = HORIZONTAL.map(|direction| {
                    let side = property(state, connection_key(direction));
                    SIDES
                        .iter()
                        .position(|&s| Some(s) == side)
                        .expect("a wire has four sides") as u8
                });
                states.decoded[usize::from(state - first)] = Some((power, sides));
                states.encoded[WireStates::index(power, sides)] = state;
            }
            states
        });
        &STATES
    }

    fn index(power: u8, sides: [u8; 4]) -> usize {
        sides.iter().fold(usize::from(power), |index, &side| {
            index * 3 + usize::from(side)
        })
    }

    fn decode(&self, state: u16) -> Option<(u8, [u8; 4])> {
        *self
            .decoded
            .get(usize::from(state.checked_sub(self.first)?))?
    }
}

/// The power of a wire state, 0 for any other block.
fn wire_power(state: u16) -> u8 {
    WireStates::get()
        .decode(state)
        .map_or(0, |(power, _)| power)
}

fn is_button(state: u16) -> bool {
    name(state).is_some_and(|name| name.ends_with("_button"))
}

#[inline]
fn is_detector_rail(state: u16) -> bool {
    name(state) == Some("detector_rail")
}

/// What an entity standing in it can press: a pressure plate, a detector rail or string.
fn is_pressed_by_entities(state: u16) -> bool {
    is_pressure_plate(state) || is_detector_rail(state) || tripwire::is_wire(state)
}

fn is_pressure_plate(state: u16) -> bool {
    if state == 0 {
        return false;
    }
    static TABLE: std::sync::OnceLock<Box<[u64]>> = std::sync::OnceLock::new();
    let bits = TABLE.get_or_init(|| {
        let mut max_id = 0usize;
        for id in 0..=u16::MAX {
            if ferrite_data::blocks::state(id).is_some() {
                max_id = id as usize;
            }
        }
        let mut words = vec![0u64; (max_id >> 6) + 1];
        for id in 0..=max_id as u16 {
            if name(id).is_some_and(|n| n.ends_with("_pressure_plate")) {
                words[(id as usize) >> 6] |= 1u64 << ((id as usize) & 63);
            }
        }
        words.into_boxed_slice()
    });
    let idx = state as usize;
    bits.get(idx >> 6)
        .is_some_and(|&w| (w >> (idx & 63)) & 1 != 0)
}

fn is_repeater(state: u16) -> bool {
    name(state) == Some("repeater")
}

fn is_comparator(state: u16) -> bool {
    name(state) == Some("comparator")
}

fn is_diode(state: u16) -> bool {
    is_repeater(state) || is_comparator(state)
}

fn is_observer(state: u16) -> bool {
    name(state) == Some("observer")
}

/// Whether `state` is one of the wooden shelves.
pub(super) fn is_shelf(state: u16) -> bool {
    name(state).is_some_and(|name| name.ends_with("_shelf"))
}

/// The rows powered shelves form (`SideChainPartBlock`). Left and right are as seen from the
/// front: the left neighbour is clockwise of the way the shelf faces.
pub(super) mod shelf {
    use super::{
        Direction, RedstoneWorld, clockwise, counter_clockwise, facing, is_shelf, offset, property,
        property_bool, with_properties,
    };

    /// `ShelfBlock.getMaxChainLength`.
    const LONGEST: usize = 3;

    /// Whether a shelf holds on to its left and to its right.
    fn links(state: u16) -> (bool, bool) {
        match property(state, "side_chain") {
            Some("center") => (true, true),
            Some("right") => (true, false),
            Some("left") => (false, true),
            _ => (false, false),
        }
    }

    fn with_links(state: u16, (left, right): (bool, bool)) -> u16 {
        let part = match (left, right) {
            (true, true) => "center",
            (true, false) => "right",
            (false, true) => "left",
            (false, false) => "unconnected",
        };
        with_properties(state, &[("side_chain", part)]).unwrap_or(state)
    }

    /// The powered shelf at `pos`, if it faces `front`.
    fn member(
        read: &impl Fn([i32; 3]) -> Option<u16>,
        pos: [i32; 3],
        front: Direction,
    ) -> Option<u16> {
        read(pos).filter(|&state| {
            is_shelf(state) && property_bool(state, "powered") && facing(state) == Some(front)
        })
    }

    /// `getAllBlocksConnectedTo`: the row the shelf at `pos` is part of, from left to right.
    pub(crate) fn row(read: &impl Fn([i32; 3]) -> Option<u16>, pos: [i32; 3]) -> Vec<[i32; 3]> {
        let Some(front) = read(pos)
            .filter(|&state| is_shelf(state) && property_bool(state, "powered"))
            .and_then(facing)
        else {
            return Vec::new();
        };
        let walk = |side: Direction, leftwards: bool| {
            let mut found = Vec::new();
            let mut at = pos;
            for _ in 1..LONGEST {
                at = offset(at, side);
                let Some(state) = member(read, at, front) else {
                    break;
                };
                let (left, right) = links(state);
                // The neighbour has to hold on to this side too.
                if if leftwards { right } else { left } {
                    found.push(at);
                }
                if !(left && right) {
                    break;
                }
            }
            found
        };
        let mut row = walk(clockwise(front), true);
        row.reverse();
        row.push(pos);
        row.extend(walk(counter_clockwise(front), false));
        row
    }

    /// `updateSelfAndNeighborsOnPoweringUp`: the states a newly powered shelf changes.
    pub(super) fn connect(
        world: &impl RedstoneWorld,
        pos: [i32; 3],
        state: u16,
    ) -> Vec<([i32; 3], u16)> {
        let Some(front) = facing(state) else {
            return Vec::new();
        };
        let read = |at| world.block(at);
        let mut changes = Vec::new();
        let mut own = (false, false);
        let mut length = 1;
        for (side, leftwards) in [(clockwise(front), true), (counter_clockwise(front), false)] {
            let at = offset(pos, side);
            let Some(neighbour) = member(&read, at, front) else {
                continue;
            };
            let chain = row(&read, at).len();
            if length + chain > LONGEST {
                continue;
            }
            let (left, right) = links(neighbour);
            if leftwards {
                own.0 = true;
                length += chain;
                changes.push((at, with_links(neighbour, (left, true))));
            } else {
                own.1 = true;
                changes.push((at, with_links(neighbour, (true, right))));
            }
        }
        changes.push((pos, with_links(state, own)));
        changes
    }

    /// `updateNeighborsAfterPoweringDown`.
    pub(super) fn disconnect(
        world: &impl RedstoneWorld,
        pos: [i32; 3],
        state: u16,
    ) -> Vec<([i32; 3], u16)> {
        let Some(front) = facing(state) else {
            return Vec::new();
        };
        let read = |at| world.block(at);
        let mut changes = Vec::new();
        for (side, leftwards) in [(clockwise(front), true), (counter_clockwise(front), false)] {
            let at = offset(pos, side);
            if let Some(neighbour) = member(&read, at, front) {
                let (left, right) = links(neighbour);
                let kept = if leftwards {
                    (left, false)
                } else {
                    (false, right)
                };
                changes.push((at, with_links(neighbour, kept)));
            }
        }
        changes
    }

    /// The shelf at `pos` without the sides whose neighbour is no longer in the row.
    pub(super) fn settled(world: &impl RedstoneWorld, pos: [i32; 3], state: u16) -> u16 {
        let (left, right) = links(state);
        let Some(front) = facing(state).filter(|_| left || right) else {
            return state;
        };
        let read = |at| world.block(at);
        let holds = |side| member(&read, offset(pos, side), front).is_some();
        with_links(
            state,
            (
                left && holds(clockwise(front)),
                right && holds(counter_clockwise(front)),
            ),
        )
    }
}

fn is_torch(state: u16) -> bool {
    matches!(name(state), Some("redstone_torch" | "redstone_wall_torch"))
}

/// The blocks [`Redstone::update_component`] handles; keep the two in step.
fn reacts(name: &str) -> bool {
    matches!(
        name,
        "redstone_wire"
            | "repeater"
            | "comparator"
            | "redstone_torch"
            | "redstone_wall_torch"
            | "redstone_lamp"
            | "note_block"
            | "bell"
            | "tnt"
            | "powered_rail"
            | "activator_rail"
            | "hopper"
            | "daylight_detector"
    ) || [
        "_button",
        "_pressure_plate",
        "_door",
        "_trapdoor",
        "_fence_gate",
        "_shelf",
        "copper_bulb",
        "lightning_rod",
        "_head",
        "_skull",
    ]
    .iter()
    .any(|suffix| name.ends_with(suffix))
}

/// `NeighborUpdater.UPDATE_ORDER`: the order a changed block notifies its neighbours in, which
/// differs from `Direction.values()` and decides which of two reacting blocks updates first.
const UPDATE_ORDER: [Direction; 6] = [
    Direction::West,
    Direction::East,
    Direction::Down,
    Direction::Up,
    Direction::North,
    Direction::South,
];

const HORIZONTAL: [Direction; 4] = [
    Direction::North,
    Direction::East,
    Direction::South,
    Direction::West,
];

fn clockwise(direction: Direction) -> Direction {
    match direction {
        Direction::North => Direction::East,
        Direction::East => Direction::South,
        Direction::South => Direction::West,
        Direction::West => Direction::North,
        other => other,
    }
}

fn counter_clockwise(direction: Direction) -> Direction {
    clockwise(direction).opposite()
}

/// Vanilla `BlockState.isRedstoneConductor`: a full block that carries strong power. Redstone
/// components, pistons, observers and the like are excluded by the generated block data.
fn is_conductor(state: u16) -> bool {
    class::has(state, class::CONDUCTOR)
}

/// Vanilla `BlockState.isSignalSource`: what a wire connects to sideways.
fn is_signal_source(state: u16) -> bool {
    class::has(state, class::SOURCE)
}

fn is_signal_source_by_name(name: &str) -> bool {
    matches!(
        name,
        "redstone_wire"
            | "lever"
            | "redstone_torch"
            | "redstone_wall_torch"
            | "redstone_block"
            | "test_block"
            | "repeater"
            | "comparator"
            | "observer"
            | "target"
            | "daylight_detector"
            | "tripwire_hook"
            | "detector_rail"
            | "trapped_chest"
            | "lectern"
            | "sculk_sensor"
            | "calibrated_sculk_sensor"
    ) || name.ends_with("_button")
        || name.ends_with("lightning_rod")
        || name.ends_with("_pressure_plate")
}

/// `FaceAttachedHorizontalDirectionalBlock.getConnectedDirection`: the way from the block
/// the lever or button sits on towards the lever.
fn connected_direction(state: u16) -> Option<Direction> {
    match property(state, "face") {
        Some("floor") => Some(Direction::Up),
        Some("ceiling") => Some(Direction::Down),
        _ => facing(state),
    }
}

fn connection_key(direction: Direction) -> &'static str {
    match direction {
        Direction::North => "north",
        Direction::East => "east",
        Direction::South => "south",
        _ => "west",
    }
}

/// Weak signal `state` emits towards a consumer standing at the other end of `toward`
/// (`BlockState.getSignal(level, pos, toward)`: `toward` points from the consumer to the
/// source). `output` is a comparator's computed strength. `wires` is false while a wire
/// network computes its own targets (`RedStoneWireBlock.shouldSignal`).
fn signal_toward(state: u16, output: u8, toward: Direction, wires: bool) -> u8 {
    if !is_signal_source(state) {
        return 0;
    }
    let Some(block) = name(state) else {
        return 0;
    };
    let lit = |on: bool| if on { 15 } else { 0 };
    match block {
        "redstone_block" => 15,
        "test_block" if property(state, "mode") == Some("start") => output.min(15),
        "redstone_torch" => lit(property_bool(state, "lit") && toward != Direction::Up),
        "redstone_wall_torch" => lit(property_bool(state, "lit") && facing(state) != Some(toward)),
        "lever" | "detector_rail" | "tripwire_hook" | "lectern" => {
            lit(property_bool(state, "powered"))
        }
        // `TrappedChestBlock.getSignal`: the number of viewers, clamped to 0..=15.
        "trapped_chest" => output.min(15),
        "observer" | "repeater" => {
            lit(property_bool(state, "powered") && facing(state) == Some(toward))
        }
        "comparator" => {
            if property_bool(state, "powered") && facing(state) == Some(toward) {
                output
            } else {
                0
            }
        }
        "target"
        | "daylight_detector"
        | "light_weighted_pressure_plate"
        | "heavy_weighted_pressure_plate"
        | "sculk_sensor" => property_u8(state, "power").unwrap_or(0),
        // `CalibratedSculkSensorBlock.getSignal`: nothing towards the side it listens on.
        "calibrated_sculk_sensor" if facing(state) != Some(toward) => {
            property_u8(state, "power").unwrap_or(0)
        }
        "redstone_wire" => {
            if !wires || toward == Direction::Down {
                return 0;
            }
            let power = property_u8(state, "power").unwrap_or(0);
            let connected = toward != Direction::Up
                && property(state, connection_key(toward.opposite()))
                    .is_some_and(|value| value != "none");
            if toward == Direction::Up || connected {
                power
            } else {
                0
            }
        }
        name if name.ends_with("_button")
            || name.ends_with("_pressure_plate")
            || name.ends_with("lightning_rod") =>
        {
            lit(property_bool(state, "powered"))
        }
        _ => 0,
    }
}

/// Strong signal towards `toward` (`BlockState.getDirectSignal`): only what a conductive
/// block can pass on.
fn direct_toward(state: u16, output: u8, toward: Direction, wires: bool) -> u8 {
    let Some(block) = name(state) else {
        return 0;
    };
    match block {
        "redstone_torch" | "redstone_wall_torch" if toward == Direction::Down => {
            signal_toward(state, output, toward, wires)
        }
        "lever" => {
            if property_bool(state, "powered") && connected_direction(state) == Some(toward) {
                15
            } else {
                0
            }
        }
        name if name.ends_with("_button") => {
            if property_bool(state, "powered") && connected_direction(state) == Some(toward) {
                15
            } else {
                0
            }
        }
        // `LightningRodBlock.getDirectSignal`: only into the block it stands on.
        name if name.ends_with("lightning_rod") && facing(state) == Some(toward) => {
            signal_toward(state, output, toward, wires)
        }
        // `DetectorRailBlock.getDirectSignal`: powered rails only push upwards.
        "detector_rail" if toward == Direction::Up => signal_toward(state, output, toward, wires),
        // `TripWireHookBlock.getDirectSignal`: powered and facing `toward`.
        "tripwire_hook" if facing(state) == Some(toward) => {
            signal_toward(state, output, toward, wires)
        }
        // `TrappedChestBlock.getDirectSignal`: only upwards.
        // `LecternBlock.getDirectSignal`: a turned page powers the block below.
        // `SculkSensorBlock.getDirectSignal`: only upwards.
        "trapped_chest" | "lectern" | "sculk_sensor" | "calibrated_sculk_sensor"
            if toward == Direction::Up =>
        {
            signal_toward(state, output, toward, wires)
        }
        name if name.ends_with("_pressure_plate") && toward == Direction::Up => {
            signal_toward(state, output, toward, wires)
        }
        "repeater" | "observer" | "comparator" | "redstone_wire" => {
            signal_toward(state, output, toward, wires)
        }
        _ => 0,
    }
}

/// `BlockState.getAnalogOutputSignal` for blocks whose level is a property.
fn analog_property_signal(state: u16) -> Option<u8> {
    match name(state)? {
        "composter" => property_u8(state, "level"),
        "cake" => property_u8(state, "bites").map(|bites| 7u8.saturating_sub(bites) * 2),
        "end_portal_frame" => Some(if property_bool(state, "eye") { 15 } else { 0 }),
        "respawn_anchor" => {
            property_u8(state, "charges").map(|c| (f32::from(c) / 4.0 * 15.0) as u8)
        }
        "beehive" | "bee_nest" => property_u8(state, "honey_level"),
        // `CakeBlock.FULL_CAKE_SIGNAL`.
        candle_cake if candle_cake.ends_with("candle_cake") => Some(14),
        bulb if bulb.ends_with("copper_bulb") => {
            Some(if property_bool(state, "lit") { 15 } else { 0 })
        }
        statue if statue.ends_with("copper_golem_statue") => {
            // `Pose.ordinal() + 1`.
            Some(match property(state, "copper_golem_pose")? {
                "standing" => 1,
                "sitting" => 2,
                "running" => 3,
                _ => 4,
            })
        }
        "cauldron" => Some(0),
        "lava_cauldron" => Some(3),
        "water_cauldron" | "powder_snow_cauldron" => property_u8(state, "level"),
        _ => None,
    }
}

/// `analog` also carries item-frame strengths, under a key that cannot collide with a block
/// position (y is shifted by a million per direction). One frame per block face matters:
/// `ComparatorBlock.getItemFrame` accepts exactly one frame facing the comparator's direction.
const FRAME_BIAS: i32 = 1_000_000;

fn frame_key(pos: [i32; 3], facing: Direction) -> [i32; 3] {
    let index = Direction::ALL
        .iter()
        .position(|&d| d == facing)
        .map_or(0, |i| i as i32 + 1);
    [pos[0], pos[1].saturating_add(FRAME_BIAS * index), pos[2]]
}

/// Reads power the way `Level`/`SignalGetter` does, over blocks this region may read.
struct Probe<'a, W: RedstoneWorld> {
    world: &'a W,
    analog: &'a FxMap<[i32; 3], u8>,
    /// Whether wires emit (false while a wire network computes its own target).
    wires: bool,
}

impl<'a, W: RedstoneWorld> Probe<'a, W> {
    fn new(world: &'a W, analog: &'a FxMap<[i32; 3], u8>) -> Self {
        Self {
            world,
            analog,
            wires: true,
        }
    }

    fn output(&self, pos: [i32; 3]) -> u8 {
        self.analog.get(&pos).copied().unwrap_or(0)
    }

    /// `Level.getDirectSignal(pos, toward)`.
    fn direct(&self, pos: [i32; 3], toward: Direction) -> u8 {
        match self.world.signal_block(pos) {
            Some(state) if self.may_emit(state) => {
                direct_toward(state, self.output(pos), toward, self.wires)
            }
            _ => 0,
        }
    }

    /// Whether `state` can emit any signal here; most blocks cannot.
    fn may_emit(&self, state: u16) -> bool {
        is_signal_source(state) && (self.wires || !is_wire(state))
    }

    /// `Level.getDirectSignalTo(pos)`: the strongest direct signal reaching a conductor.
    fn direct_to(&self, pos: [i32; 3]) -> u8 {
        Direction::ALL
            .iter()
            .map(|&direction| self.direct(offset(pos, direction), direction))
            .max()
            .unwrap_or(0)
    }

    /// `Level.getSignal(pos, toward)`: a conductor also passes on the strong power it carries.
    fn signal(&self, pos: [i32; 3], toward: Direction) -> u8 {
        let Some(state) = self.world.signal_block(pos) else {
            return 0;
        };
        let weak = if self.may_emit(state) {
            signal_toward(state, self.output(pos), toward, self.wires)
        } else {
            0
        };
        if is_conductor(state) {
            weak.max(self.direct_to(pos))
        } else {
            weak
        }
    }

    /// `Level.getBestNeighborSignal` (also what `hasNeighborSignal` tests for non-zero).
    fn neighbor_signal(&self, pos: [i32; 3]) -> u8 {
        Direction::ALL
            .iter()
            .map(|&direction| self.signal(offset(pos, direction), direction))
            .max()
            .unwrap_or(0)
    }

    /// `DiodeBlock.getInputSignal`: the block behind a repeater or comparator, wires included.
    fn diode_input(&self, pos: [i32; 3], facing: Direction) -> u8 {
        let behind = offset(pos, facing);
        let power = self.signal(behind, facing);
        if power >= 15 {
            return power;
        }
        match self.world.signal_block(behind) {
            Some(state) if is_wire(state) => power.max(property_u8(state, "power").unwrap_or(0)),
            _ => power,
        }
    }

    /// Strength a block reports to a comparator (`hasAnalogOutputSignal`).
    fn analog_block(&self, pos: [i32; 3], state: u16) -> Option<u8> {
        if name(state) == Some("detector_rail") {
            // `DetectorRailBlock.getAnalogOutputSignal`: the cart the region saw on it.
            return Some(if property_bool(state, "powered") {
                self.output(pos)
            } else {
                0
            });
        }
        analog_property_signal(state).or_else(|| self.world.container_signal(pos))
    }

    /// [`Self::analog_block`] for a comparator looking towards `toward`: a shelf only shows its
    /// back (`ShelfBlock.getAnalogOutputSignal`).
    fn analog_towards(&self, pos: [i32; 3], state: u16, toward: Direction) -> Option<u8> {
        let signal = self.analog_block(pos, state)?;
        let hidden = is_shelf(state) && facing(state) != Some(toward);
        Some(if hidden { 0 } else { signal })
    }

    /// `ComparatorBlock.getInputSignal`: containers and other analog blocks directly behind,
    /// or one block further behind through a conductor.
    fn comparator_input(&self, pos: [i32; 3], facing: Direction) -> u8 {
        let mut input = self.diode_input(pos, facing);
        let behind = offset(pos, facing);
        let Some(state) = self.world.signal_block(behind) else {
            return input;
        };
        if let Some(analog) = self.analog_towards(behind, state, facing) {
            input = analog;
        } else if input < 15 && is_conductor(state) {
            let far = offset(behind, facing);
            if let Some(far_state) = self.world.signal_block(far) {
                // `Math.max(block analog, item frame analog)`; either one alone counts.
                let block = self.analog_towards(far, far_state, facing);
                let frame = self.analog.get(&frame_key(far, facing)).copied();
                if let Some(best) = block.into_iter().chain(frame).max() {
                    input = best;
                }
            }
        }
        input
    }

    /// `SignalGetter.getControlInputSignal`.
    fn control_input(&self, pos: [i32; 3], toward: Direction, diodes_only: bool) -> u8 {
        let Some(state) = self.world.signal_block(pos) else {
            return 0;
        };
        if diodes_only {
            return if is_diode(state) {
                self.direct(pos, toward)
            } else {
                0
            };
        }
        if name(state) == Some("redstone_block") {
            15
        } else if is_wire(state) {
            property_u8(state, "power").unwrap_or(0)
        } else if is_signal_source(state) {
            self.direct(pos, toward)
        } else {
            0
        }
    }

    /// `DiodeBlock.getAlternateSignal`: the larger of the two side inputs.
    fn side_input(&self, pos: [i32; 3], facing: Direction, diodes_only: bool) -> u8 {
        [clockwise(facing), counter_clockwise(facing)]
            .into_iter()
            .map(|side| self.control_input(offset(pos, side), side, diodes_only))
            .max()
            .unwrap_or(0)
    }

    /// `ComparatorBlock.calculateOutputSignal`.
    fn comparator_output(&self, pos: [i32; 3], state: u16) -> u8 {
        let Some(facing) = facing(state) else {
            return 0;
        };
        let input = self.comparator_input(pos, facing);
        let side = self.side_input(pos, facing, false);
        if side > input {
            0
        } else if property(state, "mode") == Some("subtract") {
            input - side
        } else {
            input
        }
    }
}

/// Power arriving at `pos` from `direction` (`Level.getSignal(pos.relative(direction), direction)`).
fn power_from(
    world: &impl RedstoneWorld,
    pos: [i32; 3],
    direction: Direction,
    analog: &FxMap<[i32; 3], u8>,
) -> u8 {
    Probe::new(world, analog).signal(offset(pos, direction), direction)
}

/// The powered blocks with a `neighborChanged` but no `onPlace`.
fn ignores_its_own_placement(state: u16) -> bool {
    name(state).is_some_and(|name| {
        matches!(name, "bell" | "note_block" | "redstone_lamp" | "comparator")
            || name.ends_with("_head")
            || name.ends_with("_skull")
            || name.ends_with("_door")
            || name.ends_with("_trapdoor")
            || name.ends_with("_fence_gate")
    })
}

/// Every direction an adjacent block can power `pos` from (`Level.getBestNeighborSignal`).
fn input_power(world: &impl RedstoneWorld, pos: [i32; 3], analog: &FxMap<[i32; 3], u8>) -> u8 {
    Probe::new(world, analog).neighbor_signal(pos)
}

/// A chunk source read as a redstone world, for blocks about to be placed.
struct Placing<'a>(&'a super::anvil::AnvilChunkSource);

impl RedstoneWorld for Placing<'_> {
    fn block(&self, pos: [i32; 3]) -> Option<u16> {
        self.0
            .block(pos[0], pos[1], pos[2])
            .and_then(|state| u16::try_from(state).ok())
    }

    fn set_block(&mut self, _pos: [i32; 3], _state: u16) {}

    fn daylight(&self, _pos: [i32; 3], _inverted: bool) -> u8 {
        0
    }
}

/// `getStateForPlacement` of the blocks that already look powered when they are placed beside a
/// signal: they open without a sound.
pub(super) fn placement_state(
    source: &super::anvil::AnvilChunkSource,
    pos: [i32; 3],
    state: u16,
) -> u16 {
    let Some(name) = name(state) else {
        return state;
    };
    let world = Placing(source);
    let analog = FxMap::default();
    // `RedstoneWireBlock.getStateForPlacement` starts from the cross.
    if name == "redstone_wire" {
        let cross = SIDES.iter().position(|&side| side == "side").unwrap_or(0) as u8;
        let cross = WireStates::get().encoded[WireStates::index(0, [cross; 4])];
        return with_wire_shape(cross, 0, &world, pos).unwrap_or(state);
    }
    if name == "repeater" {
        let locked = facing(state).is_some_and(|way| is_locked(&world, pos, way, &analog));
        return with_properties(state, &[("locked", if locked { "true" } else { "false" })])
            .unwrap_or(state);
    }
    let door = name.ends_with("_door");
    let opens = door || name.ends_with("_trapdoor") || name.ends_with("_fence_gate");
    let powers = name.ends_with("_shelf") || name.ends_with("_head") || name.ends_with("_skull");
    if !opens && !powers && !matches!(name, "redstone_lamp" | "crafter") {
        return state;
    }
    let powered = input_power(&world, pos, &analog) > 0
        || door && input_power(&world, offset(pos, Direction::Up), &analog) > 0;
    if !powered {
        return state;
    }
    let changes: &[_] = match name {
        "redstone_lamp" => &[("lit", "true")],
        "crafter" => &[("triggered", "true")],
        _ if opens => &[("open", "true"), ("powered", "true")],
        _ => &[("powered", "true")],
    };
    with_properties(state, changes).unwrap_or(state)
}

/// `RedStoneWireBlock.shouldConnectTo`.
fn should_connect_to(state: u16, direction: Option<Direction>) -> bool {
    if !is_signal_source(state) {
        return false;
    }
    match name(state) {
        Some("redstone_wire") => true,
        Some("repeater") => {
            facing(state).is_some_and(|f| Some(f) == direction || Some(f.opposite()) == direction)
        }
        Some("observer") => direction.is_some() && facing(state) == direction,
        _ => direction.is_some() && is_signal_source(state),
    }
}

/// `RedStoneWireBlock.canSurviveOn`: a sturdy top, or a hopper.
fn can_hold_wire_by_name(state: u16, name: &str) -> bool {
    super::neighbors::sturdy(state, Direction::Up) || name == "hopper"
}

/// `RedStoneWireBlock.canSurvive` on top of `below`.
pub(super) fn can_hold_wire(below: u16) -> bool {
    name(below).is_some_and(|name| can_hold_wire_by_name(below, name))
}

/// `RedStoneWireBlock.getConnectingSide`.
fn connecting_side(
    world: &impl RedstoneWorld,
    pos: [i32; 3],
    direction: Direction,
    non_solid_above: bool,
) -> &'static str {
    let neighbour = offset(pos, direction);
    let Some(state) = world.signal_block(neighbour) else {
        return "none";
    };
    if non_solid_above {
        let above_connects = class::has(state, class::HOLDS_WIRE)
            && world
                .signal_block(offset(neighbour, Direction::Up))
                .is_some_and(|above| should_connect_to(above, None));
        if above_connects {
            let sturdy = super::neighbors::sturdy(state, direction.opposite());
            return if sturdy { "up" } else { "side" };
        }
    }
    let below_connects = world
        .signal_block(offset(neighbour, Direction::Down))
        .is_some_and(|below| should_connect_to(below, None));
    if !should_connect_to(state, Some(direction)) && (is_conductor(state) || !below_connects) {
        "none"
    } else {
        "side"
    }
}

/// `RedStoneWireBlock.getConnectionState`: sides in north, east, south, west order. A dot
/// with nothing to connect to stays a dot; any other wire without a line along an axis
/// reaches out to both sides of that axis.
fn wire_shape(world: &impl RedstoneWorld, pos: [i32; 3], old: u16) -> [&'static str; 4] {
    let non_solid_above = world
        .signal_block(offset(pos, Direction::Up))
        .is_none_or(|above| !is_conductor(above));
    let mut shape =
        HORIZONTAL.map(|direction| connecting_side(world, pos, direction, non_solid_above));
    let was_dot = WireStates::get()
        .decode(old)
        .is_some_and(|(_, sides)| sides == [0; 4]);
    if was_dot && shape.iter().all(|side| *side == "none") {
        return shape;
    }
    let [north, east, south, west] = shape.map(|side| side != "none");
    let no_north_south = !north && !south;
    let no_east_west = !east && !west;
    if !west && no_north_south {
        shape[3] = "side";
    }
    if !east && no_north_south {
        shape[1] = "side";
    }
    if !north && no_east_west {
        shape[0] = "side";
    }
    if !south && no_east_west {
        shape[2] = "side";
    }
    shape
}

/// `RedstoneWireBlock.useWithoutItem`: a dot becomes a cross and a cross a dot, unless the wires
/// around it shape it. `None` when the click does nothing.
pub(super) fn toggle_wire(
    state: u16,
    pos: [i32; 3],
    read: impl Fn([i32; 3]) -> Option<u16>,
) -> Option<u16> {
    struct Around<F>(F);
    impl<F: Fn([i32; 3]) -> Option<u16>> RedstoneWorld for Around<F> {
        fn block(&self, pos: [i32; 3]) -> Option<u16> {
            (self.0)(pos)
        }
        fn set_block(&mut self, _: [i32; 3], _: u16) {}
        fn daylight(&self, _: [i32; 3], _: bool) -> u8 {
            0
        }
    }
    let states = WireStates::get();
    let (power, sides) = states.decode(state)?;
    let side = SIDES.iter().position(|&side| side == "side")? as u8;
    let turned = if sides == [0; 4] {
        [side; 4]
    } else if sides == [side; 4] {
        [0; 4]
    } else {
        return None;
    };
    let turned = states.encoded[WireStates::index(power, turned)];
    let next = with_wire_shape(turned, power, &Around(read), pos)?;
    (next != state).then_some(next)
}

fn power_of_wire(state: u16) -> u8 {
    WireStates::get()
        .decode(state)
        .map_or(0, |(power, _)| power)
}

/// The wire `state` reaching out to every side.
fn crossed(state: u16) -> Option<u16> {
    let states = WireStates::get();
    let (power, sides) = states.decode(state)?;
    let side = SIDES.iter().position(|&side| side == "side")? as u8;
    (sides == [0; 4]).then(|| states.encoded[WireStates::index(power, [side; 4])])
}

fn with_wire_shape(
    state: u16,
    power: u8,
    world: &impl RedstoneWorld,
    pos: [i32; 3],
) -> Option<u16> {
    let shape = wire_shape(world, pos, state);
    let sides = shape.map(|side| SIDES.iter().position(|&s| s == side).unwrap_or(0) as u8);
    let states = WireStates::get();
    states.decode(state)?;
    Some(states.encoded[WireStates::index(power, sides)])
}

/// A wire that exchanges power with another one, seen from that other wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WireLink {
    pos: [i32; 3],
    /// It feeds the wire the links were collected for.
    feeds: bool,
    /// That wire feeds it.
    fed: bool,
}

/// The wires a wire at `pos` exchanges power with, appended to `links`
/// (`RedStoneWireBlock.getIncomingWireSignal`, read from both ends). A wire takes power from its
/// horizontal neighbours, from the wire one step up over a conductor (unless the block above this
/// wire is one) and from the wire one step down off a non-conductor. So power climbs onto a wire
/// on glass but does not come back down from it. Both ends of a link always see each other.
fn wire_links(world: &impl RedstoneWorld, pos: [i32; 3], links: &mut Vec<WireLink>) {
    let conductor = |at: [i32; 3]| world.signal_block(at).is_some_and(is_conductor);
    let above_clear = world
        .signal_block(offset(pos, Direction::Up))
        .is_some_and(|above| !is_conductor(above));
    let wire_at = |at: [i32; 3]| world.signal_block(at).is_some_and(is_wire);
    for direction in HORIZONTAL {
        let neighbour = offset(pos, direction);
        let Some(state) = world.signal_block(neighbour) else {
            continue;
        };
        if is_wire(state) {
            links.push(WireLink {
                pos: neighbour,
                feeds: true,
                fed: true,
            });
        }
        let solid = is_conductor(state);
        let above = offset(neighbour, Direction::Up);
        if above_clear && wire_at(above) {
            links.push(WireLink {
                pos: above,
                feeds: solid,
                fed: true,
            });
        }
        let below = offset(neighbour, Direction::Down);
        if !solid && wire_at(below) {
            links.push(WireLink {
                pos: below,
                feeds: true,
                fed: conductor(offset(pos, Direction::Down)),
            });
        }
    }
}

/// A connected wire network with the power each wire settles at.
struct WireNetwork {
    /// Members in breadth-first order from the start. Only wires this region owns are members;
    /// wires across the boundary feed the network.
    wires: Vec<[i32; 3]>,
    /// The power of each member, in the order of `wires`.
    powers: Vec<u8>,
    /// Whether a walk from any other member finds the same network. It does unless the network
    /// was cut at [`WIRE_LIMIT`].
    closed: bool,
}

/// The wire network around `start`, bounded by [`WIRE_LIMIT`], recomputed from its non-wire
/// sources and relaxed along the links. This is `RedStoneWireBlock.calculateTargetStrength`
/// applied until the network settles.
fn wire_network(
    world: &impl RedstoneWorld,
    start: [i32; 3],
    analog: &FxMap<[i32; 3], u8>,
) -> WireNetwork {
    /// Index of a visited wire that is no member (another region owns it).
    const OUTSIDE: u32 = u32::MAX;
    let mut index: FxMap<[i32; 3], u32> = FxMap::default();
    let mut wires: Vec<[i32; 3]> = Vec::new();
    // The links of member `i` are `links[ends[i - 1]..ends[i]]`.
    let mut links: Vec<WireLink> = Vec::new();
    let mut ends: Vec<usize> = Vec::new();
    let mut closed = true;
    let mut queue = VecDeque::from([start]);
    while let Some(pos) = queue.pop_front() {
        if wires.len() >= WIRE_LIMIT {
            closed = false;
            break;
        }
        let std::collections::hash_map::Entry::Vacant(slot) = index.entry(pos) else {
            continue;
        };
        if !world.block(pos).is_some_and(is_wire) {
            slot.insert(OUTSIDE);
            continue;
        }
        slot.insert(wires.len() as u32);
        wires.push(pos);
        let from = links.len();
        wire_links(world, pos, &mut links);
        ends.push(links.len());
        queue.extend(
            links[from..]
                .iter()
                .map(|link| link.pos)
                .filter(|pos| !index.contains_key(pos)),
        );
    }

    let member = |link: &WireLink| match index.get(&link.pos) {
        Some(&i) if i != OUTSIDE => Some(i as usize),
        _ => None,
    };
    let targets: Vec<Option<usize>> = links.iter().map(member).collect();
    let range = |i: usize| if i == 0 { 0 } else { ends[i - 1] }..ends[i];
    let probe = Probe {
        world,
        analog,
        wires: false,
    };
    let mut powers = vec![0u8; wires.len()];
    let mut queue = VecDeque::new();
    for (i, &pos) in wires.iter().enumerate() {
        // `getBestNeighborSignal` with wires silenced, then the neighbours' own wires.
        let mut target = probe.neighbor_signal(pos);
        for at in range(i) {
            // A wire across the boundary feeds this network with vanilla attenuation.
            // Its own region keeps its power up to date and wakes this one on changes.
            if targets[at].is_none()
                && links[at].feeds
                && let Some(state) = world.signal_block(links[at].pos)
            {
                target = target.max(wire_power(state).saturating_sub(1));
            }
        }
        if target > 0 {
            powers[i] = target;
            queue.push_back(i);
        }
    }
    while let Some(i) = queue.pop_front() {
        let strength = powers[i];
        if strength <= 1 {
            continue;
        }
        for at in range(i) {
            if let Some(other) = targets[at]
                && links[at].fed
                && powers[other] < strength - 1
            {
                powers[other] = strength - 1;
                queue.push_back(other);
            }
        }
    }
    WireNetwork {
        wires,
        powers,
        closed,
    }
}

/// Toggle the blocks a player right-clicks (`LeverBlock.use`, `ButtonBlock.use`).
pub fn use_block(state: u16) -> Option<u16> {
    match name(state) {
        Some("lever") => toggle(state, "powered"),
        Some(name) if name.ends_with("_button") => with_properties(state, &[("powered", "true")]),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Kind {
    Diode,
    Torch,
    Button,
    /// It starts the pulse of an observer or ends it, whichever is due then.
    Observer,
    // 4 was the end of a pulse; files may still say so.
    Daylight = 5,
    LampOff,
    /// `TripWireHookBlock.tick`.
    Hook,
}

/// Vanilla `TickPriority`: lower runs first among ticks due together.
const EXTREMELY_HIGH: i8 = -3;
const VERY_HIGH: i8 = -2;
const HIGH: i8 = -1;
const NORMAL: i8 = 0;

/// One region's redstone state: scheduled ticks, dirty blocks and the wire work list.
/// Something standing on a pressure plate (vanilla `BasePressurePlateBlock.getEntityCount`
/// counts entities whose box meets the plate's touch box).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Occupant {
    /// Feet position.
    pub pos: [f64; 3],
    /// Half the box width, and its height.
    pub half: f64,
    pub height: f64,
    /// A `LivingEntity` (stone plates ignore everything else).
    pub living: bool,
    /// A minecart (detector rails ignore everything else) with what a comparator reads from it:
    /// a command block's success count or how full its container is.
    pub cart: Option<u8>,
    /// Who it is, for plugins that decide whether a plate moves.
    pub id: Option<uuid::Uuid>,
}

impl Occupant {
    #[cfg(test)]
    /// A player's box: 0.6 wide, 1.8 tall.
    pub fn player(pos: [f64; 3]) -> Self {
        Self {
            pos,
            half: 0.3,
            height: 1.8,
            living: true,
            cart: None,
            id: None,
        }
    }

    /// A player's box in a pose: 1.8 tall standing, 1.5 sneaking, 0.2 square and tall asleep.
    pub fn player_in_pose(pos: [f64; 3], sleeping: bool, sneaking: bool) -> Self {
        let (half, height) = match (sleeping, sneaking) {
            (true, _) => (0.1, 0.2),
            (false, true) => (0.3, 1.5),
            _ => (0.3, 1.8),
        };
        Self {
            pos,
            half,
            height,
            living: true,
            cart: None,
            id: None,
        }
    }

    /// `DetectorRailBlock.getSearchBB`: the rail's cube, 0.2 smaller on every side but the bottom.
    fn on_rail(&self, rail: [i32; 3]) -> bool {
        let [x, y, z] = rail.map(f64::from);
        self.pos[0] + self.half > x + 0.2
            && self.pos[0] - self.half < x + 0.8
            && self.pos[2] + self.half > z + 0.2
            && self.pos[2] - self.half < z + 0.8
            && self.pos[1] + self.height > y
            && self.pos[1] < y + 0.8
    }

    /// `BasePressurePlateBlock.TOUCH_AABB` (14 px wide, 4 px tall) moved to `plate`.
    fn touches(&self, plate: [i32; 3]) -> bool {
        let (px, py, pz) = (
            f64::from(plate[0]),
            f64::from(plate[1]),
            f64::from(plate[2]),
        );
        self.pos[0] + self.half > px + 0.0625
            && self.pos[0] - self.half < px + 0.9375
            && self.pos[2] + self.half > pz + 0.0625
            && self.pos[2] - self.half < pz + 0.9375
            && self.pos[1] + self.height > py
            && self.pos[1] < py + 0.25
    }
}

/// A block sound the region plays at the middle of `pos`; doors pitch it between 0.9 and 1.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockCue {
    pub pos: [i32; 3],
    pub sound: String,
    pub random_pitch: bool,
}

#[derive(Debug, Default)]
pub struct Redstone {
    /// Blocks set by a command since the last pass (see [`Redstone::set_by_command`]).
    /// With what was there before.
    set_by_command: FxMap<[i32; 3], Option<u16>>,
    /// Entities other than players this tick (set by the region before [`Redstone::tick`]).
    occupants: Vec<Occupant>,
    /// When a pressed plate looks again (`getPressedTime` after the last check).
    plate_due: FxMap<[i32; 3], u64>,
    clock: u64,
    scheduled: FxMap<([i32; 3], Kind), u64>,
    /// `TickPriority` of a scheduled tick (absent means normal).
    priorities: FxMap<([i32; 3], Kind), i8>,
    /// Insertion order of a scheduled tick (`TickNextTickData.subTickOrder`): ticks due at the
    /// same time with the same priority run in the order they were scheduled.
    sequence: FxMap<([i32; 3], Kind), u64>,
    next_sequence: u64,
    /// Min-heap over `(time, priority, order, pos)` of the ticks in `scheduled`, so a tick only
    /// looks at what is due instead of scanning every pending tick. `scheduled` stays the source
    /// of truth: a heap entry whose time or order no longer matches it is stale and skipped.
    queue: BinaryHeap<Reverse<QueuedTick>>,
    /// Reused list of the ticks due this tick.
    due_scratch: Vec<([i32; 3], Kind)>,
    /// The ticks of this moment that did not run yet. A block may ask for another meanwhile.
    running: FxSet<([i32; 3], Kind)>,
    dirty: VecDeque<[i32; 3]>,
    /// Wires that only turned their sides.
    turned: Vec<[i32; 3]>,
    /// What stood where a block changed, for those the region knows it of.
    known: FxMap<[i32; 3], u16>,
    /// Components that broke because nothing held them, to be told to those around them.
    gone: VecDeque<([i32; 3], u16)>,
    /// The same for the region, which drops them.
    fallen: Vec<([i32; 3], u16)>,
    /// Components other than wires that switched: the blocks around them see a new shape.
    reshaped: Vec<[i32; 3]>,
    wires: FxSet<[i32; 3]>,
    /// Computed comparator strength per position (the state only carries `powered`).
    analog: FxMap<[i32; 3], u8>,
    /// Trapped chests with a non-zero viewer count in `analog`.
    chests: FxSet<[i32; 3]>,
    /// Recent off->on transitions for `RedstoneTorchBlock` burnout.
    toggles: FxMap<[i32; 3], VecDeque<u64>>,
    plates: FxSet<[i32; 3]>,
    daylights: FxSet<[i32; 3]>,
    primed: Vec<([i32; 3], i32)>,
    /// Note blocks whose signal turned on this tick, with the state they are played in
    /// (`NoteBlock.neighborChanged` -> `NoteBlock.playNote`).
    notes: Vec<([i32; 3], u16)>,
    /// Doors that moved and plates or buttons that clicked this tick.
    sounds: Vec<BlockCue>,
    /// What the hooks of tripwires sounded like this tick.
    line_sounds: Vec<tripwire::LineSound>,
    /// String players cut with shears since the last pass.
    sheared: FxSet<[i32; 3]>,
    /// Pistons told of a change, in that order; they look at their power before the next block
    /// events (`PistonBaseBlock.checkIfExtend`).
    pistons: Vec<[i32; 3]>,
    told_pistons: FxSet<[i32; 3]>,
    /// Dispensers, droppers and crafters told of a change.
    dispensers: Vec<[i32; 3]>,
    /// Fluids told of a change two steps away.
    fluids: Vec<[i32; 3]>,
    /// Whether the change that is being told of is one of something that sends power.
    from_source: bool,
    /// Whether the block that is gone broke as a command set it.
    fleeting: bool,
    /// Whether fluids hear of it from here and not from the region.
    wets: bool,
}

/// What stood where a block changed, as far as it is known.
#[derive(Debug, Clone, Copy)]
enum Before {
    /// The same block in another state.
    Same,
    /// The same wire with other sides: only the shape is another one.
    Shape,
    Was(u16),
    /// A component that broke for want of support tells everything two blocks around.
    Fell(u16),
    Unknown,
}

impl Redstone {
    fn schedule(&mut self, pos: [i32; 3], kind: Kind, delay: u64) {
        self.schedule_with(pos, kind, delay, NORMAL);
    }

    /// `Level.scheduleTick(pos, block, delay, priority)`: a tick already pending for the
    /// same block keeps its original time and priority, as in vanilla's tick queue.
    fn schedule_with(&mut self, pos: [i32; 3], kind: Kind, delay: u64, priority: i8) {
        let due = self.clock + delay;
        if let std::collections::hash_map::Entry::Vacant(slot) = self.scheduled.entry((pos, kind)) {
            slot.insert(due);
            self.sequence.insert((pos, kind), self.next_sequence);
            self.next_sequence += 1;
            if priority != NORMAL {
                self.priorities.insert((pos, kind), priority);
            }
            self.queue
                .push(Reverse((due, priority, self.next_sequence - 1, pos, kind)));
        }
    }

    /// Every pending tick in the order it would run: position, kind number, ticks left and
    /// priority.
    pub fn delays(&self) -> Vec<([i32; 3], u8, u64, i8)> {
        let mut entries: Vec<_> = (self.scheduled.iter())
            .map(|(&(pos, kind), &due)| {
                let priority = self.priorities.get(&(pos, kind)).copied().unwrap_or(NORMAL);
                let order = self.sequence.get(&(pos, kind)).copied().unwrap_or(0);
                (due, priority, order, pos, kind)
            })
            .collect();
        entries.sort_unstable();
        (entries.into_iter())
            .map(|(due, priority, _, pos, kind)| {
                (pos, kind as u8, due.saturating_sub(self.clock), priority)
            })
            .collect()
    }

    /// Schedules a tick that [`Self::delays`] listed.
    pub fn restore(&mut self, pos: [i32; 3], kind: u8, delay: u64, priority: i8) {
        const KINDS: [Kind; 8] = [
            Kind::Diode,
            Kind::Torch,
            Kind::Button,
            Kind::Observer,
            Kind::Observer,
            Kind::Daylight,
            Kind::LampOff,
            Kind::Hook,
        ];
        if let Some(&kind) = KINDS.get(usize::from(kind)) {
            self.schedule_with(pos, kind, delay, priority);
        }
    }

    /// Rebuilds `queue` from `scheduled` after a split or merge changed the maps directly.
    fn rebuild_queue(&mut self) {
        self.queue = self
            .scheduled
            .iter()
            .map(|(&(pos, kind), &time)| {
                let priority = self.priorities.get(&(pos, kind)).copied().unwrap_or(NORMAL);
                let order = self.sequence.get(&(pos, kind)).copied().unwrap_or(0);
                Reverse((time, priority, order, pos, kind))
            })
            .collect();
    }

    /// `TickNextTickData`/`willTickThisTick`: a tick for this block is already due now.
    fn will_tick_this_tick(&self, pos: [i32; 3], kind: Kind) -> bool {
        self.running.contains(&(pos, kind))
    }

    /// `Level.markAndNotifyBlock`: notify the changed block and its six neighbours.
    pub fn blocks_changed(&mut self, world: &mut impl RedstoneWorld, positions: &[[i32; 3]]) {
        for &pos in positions {
            // A wire never saw what broke as it was set. Diodes and rails hear of it only later;
            // another wire is gone at once.
            self.fleeting = self.set_by_command.contains_key(&pos)
                && self
                    .known
                    .get(&pos)
                    .is_some_and(|&state| is_wire(state) || !class::has(state, class::NEEDS_FLOOR));
            // What a command set may be gone again already.
            let before = (self.known.get(&pos).copied())
                .or_else(|| self.set_by_command.get(&pos).copied().flatten())
                .map_or(Before::Unknown, Before::Was);
            self.after_change(world, pos, true, before);
            self.fleeting = false;
            self.line_changed(world, pos);
            // `ShelfBlock.onPlace`: a shelf placed with power joins the row beside it.
            if let Some(state) = world.block(pos)
                && is_shelf(state)
                && property_bool(state, "powered")
                && property(state, "side_chain") == Some("unconnected")
            {
                for (at, state) in shelf::connect(world, pos, state) {
                    self.write(world, at, state);
                }
            }
        }
        self.set_by_command.clear();
        self.known.clear();
        self.sheared.clear();
    }

    /// `/setblock` tells the neighbours of a block, not the block: a gate, lamp, bell or note
    /// block without an `onPlace` keeps the state it was given beside a power source.
    pub fn set_by_command(&mut self, pos: [i32; 3], before: Option<u16>) {
        self.set_by_command.insert(pos, before);
    }

    /// What stood at `pos` before the change the next pass hears of.
    pub fn was_there(&mut self, pos: [i32; 3], before: u16) {
        self.known.insert(pos, before);
    }

    /// The components that broke, for the region to drop.
    pub fn take_fallen(&mut self) -> Vec<([i32; 3], u16)> {
        std::mem::take(&mut self.fallen)
    }

    /// The components that switched.
    pub fn take_reshaped(&mut self) -> Vec<[i32; 3]> {
        std::mem::take(&mut self.reshaped)
    }

    /// Re-evaluates a change another region made across the boundary. It never wakes back to
    /// the source, so two regions cannot ping-pong the same edge forever.
    pub fn foreign_changed(
        &mut self,
        world: &mut impl RedstoneWorld,
        pos: [i32; 3],
        origin: [i32; 3],
    ) {
        self.tell(world, pos);
        // `ObserverBlock.updateShape`: an observer looking at the changed block across the
        // boundary pulses; the region that made the change cannot schedule it.
        if let Some(state) = world.block(pos)
            && is_observer(state)
            && facing(state).is_some_and(|facing| offset(pos, facing) == origin)
            && !property_bool(state, "powered")
        {
            self.schedule(pos, Kind::Observer, 2);
        }
    }

    pub fn take_primed(&mut self) -> Vec<([i32; 3], i32)> {
        std::mem::take(&mut self.primed)
    }

    /// The sounds of this tick's changes, played by the region.
    pub fn take_sounds(&mut self) -> Vec<BlockCue> {
        std::mem::take(&mut self.sounds)
    }

    /// Note blocks powered this tick (`[pos, state]`), played by the region.
    pub fn take_notes(&mut self) -> Vec<([i32; 3], u16)> {
        std::mem::take(&mut self.notes)
    }

    /// The dispensers, droppers and crafters that heard of a change since the last time.
    pub fn take_told_dispensers(&mut self) -> Vec<[i32; 3]> {
        std::mem::take(&mut self.dispensers)
    }

    /// The fluids that heard of a change since the last time.
    pub fn take_told_fluids(&mut self) -> Vec<[i32; 3]> {
        std::mem::take(&mut self.fluids)
    }

    /// The piston at `pos` has just answered whatever it was told.
    pub fn piston_answered(&mut self, pos: [i32; 3]) {
        if self.told_pistons.remove(&pos) {
            self.pistons.retain(|&told| told != pos);
        }
    }

    pub fn has_told_pistons(&self) -> bool {
        !self.pistons.is_empty()
    }

    /// `PistonBaseBlock.checkIfExtend` of every piston told of a change: the block events that
    /// follow. `leaving` says which way a block still on its way out of a piston goes.
    pub fn take_piston_events(
        &mut self,
        world: &(impl RedstoneWorld + PistonWorld),
        leaving: impl Fn([i32; 3]) -> Option<Direction>,
    ) -> Vec<piston::Event> {
        let told = std::mem::take(&mut self.pistons);
        self.told_pistons.clear();
        let mut events = Vec::new();
        for pos in told {
            let Some((facing, _, extended)) =
                RedstoneWorld::block(world, pos).and_then(piston::piston)
            else {
                continue;
            };
            let powered = self.piston_powered(world, pos, facing);
            let kind = if powered && !extended {
                // One that finds no room now does not look again by itself.
                if piston::resolve(world, pos, facing, true).is_none() {
                    continue;
                }
                piston::EventKind::Extend
            } else if !powered && extended {
                let last = offset(offset(pos, facing), facing);
                if leaving(last) == Some(facing) {
                    piston::EventKind::Drop
                } else {
                    piston::EventKind::Retract
                }
            } else {
                continue;
            };
            events.push(piston::Event { pos, kind });
        }
        events
    }

    /// `PistonBaseBlock.getNeighborSignal`.
    pub fn piston_powered(
        &self,
        world: &impl RedstoneWorld,
        pos: [i32; 3],
        facing: Direction,
    ) -> bool {
        piston::powered(pos, facing, |at, side| {
            power_from(world, at, side, &self.analog) > 0
        })
    }

    /// The redstone power arriving at a block (`Level.getSignal`), including comparator
    /// outputs this region computed. Dispensers use it for their rising edge.
    pub fn power_at(&self, world: &impl RedstoneWorld, pos: [i32; 3]) -> u8 {
        input_power(world, pos, &self.analog)
    }

    /// `Level.getSignal` of the block beside `pos` in `direction`.
    pub(super) fn power_from(
        &self,
        world: &impl RedstoneWorld,
        pos: [i32; 3],
        direction: Direction,
    ) -> u8 {
        power_from(world, pos, direction, &self.analog)
    }

    /// Carries changes made after this tick's pass through gates and wires at once.
    pub(super) fn settle(&mut self, world: &mut impl RedstoneWorld, changed: &[[i32; 3]]) {
        self.blocks_changed(world, changed);
        self.settle_rest(world);
    }

    /// [`Self::settle`] for blocks a piston took away or put down. The neighbours of the cells
    /// in `told` hear of it, with what was there before; those of `seen` only see the new shape.
    pub(super) fn settle_moved(
        &mut self,
        world: &mut impl RedstoneWorld,
        told: &[([i32; 3], u16)],
        seen: &[[i32; 3]],
    ) {
        for &pos in seen {
            for direction in UPDATE_ORDER {
                let neighbour = offset(pos, direction);
                let Some(state) = world.block(neighbour) else {
                    continue;
                };
                if is_wire(state) {
                    self.wires.insert(neighbour);
                } else if is_observer(state)
                    && facing(state) == Some(direction.opposite())
                    && !property_bool(state, "powered")
                {
                    self.schedule(neighbour, Kind::Observer, 2);
                }
            }
        }
        for &(pos, before) in told {
            self.after_change(world, pos, true, Before::Was(before));
        }
        self.settle_rest(world);
    }

    /// An observer a piston put down saw its new neighbours; one moved in the middle of a pulse
    /// ends it (`ObserverBlock.onPlace`).
    pub(super) fn observer_arrived(&mut self, world: &mut impl RedstoneWorld, pos: [i32; 3]) {
        let Some(state) = world.block(pos).filter(|&state| is_observer(state)) else {
            return;
        };
        if !property_bool(state, "powered") {
            self.schedule(pos, Kind::Observer, 2);
        } else if !self.scheduled.contains_key(&(pos, Kind::Observer)) {
            self.unpulse_observer(world, pos);
        }
    }

    fn settle_rest(&mut self, world: &mut impl RedstoneWorld) {
        self.flush_dirty(world);
        self.update_wires(world);
        self.flush_dirty(world);
    }

    pub(super) fn test_pulse(&mut self, world: &mut impl RedstoneWorld, pos: [i32; 3], high: bool) {
        if high {
            self.analog.insert(pos, 15);
        } else {
            self.analog.remove(&pos);
        }
        self.after_change(world, pos, true, Before::Unknown);
    }

    /// What changed blocks do at once, without any time passing: `/tick freeze` holds the
    /// scheduled ticks back, not the block updates.
    pub fn tick_frozen(&mut self, world: &mut impl RedstoneWorld) {
        self.flush_dirty(world);
        self.update_wires(world);
        self.flush_dirty(world);
    }

    /// A whole tick at once: [`Redstone::advance`], then the entities, then [`Redstone::press`].
    #[cfg(test)]
    pub fn tick(&mut self, world: &mut impl RedstoneWorld, players: &[[f64; 3]]) {
        let others = self.occupants.clone();
        let players = players.iter().map(|&pos| Occupant::player(pos));
        self.occupants = players.chain(others.iter().copied()).collect();
        self.advance(world);
        for occupant in self.occupants.clone() {
            self.find_plates(&occupant, |at| world.block(at));
        }
        self.press(world);
        self.occupants = others;
    }

    /// The scheduled ticks and what follows from them.
    pub fn advance(&mut self, world: &mut impl RedstoneWorld) {
        self.clock = self.clock.wrapping_add(1);
        if self.scheduled.is_empty()
            && self.dirty.is_empty()
            && self.wires.is_empty()
            && self.plates.is_empty()
            && self.daylights.is_empty()
        {
            return;
        }
        self.run_scheduled(world);
        self.tick_plates(world, true);
        self.flush_dirty(world);
        self.update_wires(world);
        // Wire writes can change adjacent components in the same tick.
        self.flush_dirty(world);
        if self.clock.is_multiple_of(20) {
            self.tick_daylights(world);
        }
    }

    /// Whether a pressed plate looks again in the next [`Redstone::advance`], which then needs the
    /// occupants.
    pub fn plates_are_due(&self) -> bool {
        self.plates
            .iter()
            .any(|pos| (self.plate_due.get(pos)).is_none_or(|due| *due <= self.clock + 1))
    }

    /// `BlockBehaviour.entityInside` of what entities press, after they moved: plates, detector
    /// rails and string that nothing pressed so far. Returns whether anything may have changed.
    pub fn press(&mut self, world: &mut impl RedstoneWorld) -> bool {
        if self.plates.is_empty() {
            return false;
        }
        self.tick_plates(world, false);
        if self.dirty.is_empty() && self.wires.is_empty() {
            return false;
        }
        self.settle_rest(world);
        true
    }

    /// Finds the plates, detector rails and strings that an entity is in.
    pub fn find_plates(
        &mut self,
        occupant: &Occupant,
        mut read: impl FnMut([i32; 3]) -> Option<u16>,
    ) {
        let [x, y, z] = occupant.pos;
        let block = |at: f64| at.floor() as i32;
        let half = occupant.half - 1.0E-5;
        for y in block(y + 1.0E-5)..=block(y + occupant.height - 1.0E-5) {
            for z in block(z - half)..=block(z + half) {
                for x in block(x - half)..=block(x + half) {
                    if read([x, y, z]).is_some_and(is_pressed_by_entities) {
                        self.plates.insert([x, y, z]);
                    }
                }
            }
        }
    }

    fn run_scheduled(&mut self, world: &mut impl RedstoneWorld) {
        // Vanilla runs ticks due together by (time, priority, insertion order), which is the
        // heap order. The due ticks are taken before any runs: one scheduled while this tick
        // runs waits for the next call.
        let mut due = std::mem::take(&mut self.due_scratch);
        due.clear();
        // Ticks due in a chunk outside the simulation distance go back on the queue untouched
        // (same time, priority and order) and run once a player is close enough.
        let mut frozen = Vec::new();
        while due.len() < UPDATE_LIMIT {
            let Some(&Reverse((time, ..))) = self.queue.peek() else {
                break;
            };
            if time > self.clock {
                break;
            }
            let Some(entry) = self.queue.pop() else {
                break;
            };
            let Reverse((time, _, order, pos, kind)) = entry;
            let key = (pos, kind);
            if self.scheduled.get(&key) == Some(&time) && self.sequence.get(&key) == Some(&order) {
                if world.ticking(pos) {
                    self.scheduled.remove(&key);
                    self.priorities.remove(&key);
                    self.sequence.remove(&key);
                    self.running.insert(key);
                    due.push(key);
                } else {
                    frozen.push(entry);
                }
            }
        }
        self.queue.extend(frozen);
        for (at, &(pos, kind)) in due.iter().enumerate() {
            // Everything a tick changed is heard before the next one runs.
            if at > 0
                && !(self.dirty.is_empty()
                    && self.wires.is_empty()
                    && self.gone.is_empty()
                    && self.turned.is_empty())
            {
                self.settle_rest(world);
            }
            self.running.remove(&(pos, kind));
            match kind {
                Kind::Diode => self.update_diode(world, pos),
                Kind::Torch => self.update_torch(world, pos),
                Kind::Button => self.release_button(world, pos),
                Kind::Observer => {
                    if world
                        .block(pos)
                        .is_some_and(|state| property_bool(state, "powered"))
                    {
                        self.unpulse_observer(world, pos);
                    } else {
                        self.pulse_observer(world, pos);
                    }
                }
                Kind::Daylight => self.update_daylight(world, pos),
                Kind::LampOff => self.lamp_off(world, pos),
                Kind::Hook => self.tick_hook(world, pos),
            }
        }
        due.clear();
        self.due_scratch = due;
    }

    fn flush_dirty(&mut self, world: &mut impl RedstoneWorld) {
        let mut budget = UPDATE_LIMIT;
        loop {
            let (pos, before) = if let Some((pos, state)) = self.gone.pop_front() {
                (pos, Before::Fell(state))
            } else if let Some(pos) = self.dirty.pop_front() {
                (pos, Before::Same)
            } else if let Some(pos) = self.turned.pop() {
                (pos, Before::Shape)
            } else {
                break;
            };
            if budget == 0 {
                self.dirty.clear();
                self.turned.clear();
                self.gone.clear();
                break;
            }
            budget -= 1;
            self.after_change(world, pos, true, before);
        }
    }

    fn update_wires(&mut self, world: &mut impl RedstoneWorld) {
        let mut budget = 256;
        while budget > 0 {
            let Some(pos) = self.wires.iter().next().copied() else {
                break;
            };
            self.wires.remove(&pos);
            budget -= 1;
            let network = wire_network(world, pos, &self.analog);
            let dirty_before = self.dirty.len();
            let mut rewired = 0;
            for (&wire, &power) in network.wires.iter().zip(&network.powers) {
                let Some(state) = world.block(wire) else {
                    continue;
                };
                let Some(next) = with_wire_shape(state, power, world, wire) else {
                    continue;
                };
                if next != state && power_of_wire(next) == power_of_wire(state) {
                    self.turn_wire(world, wire, state);
                } else if next != state {
                    self.write(world, wire, next);
                    rewired += 1;
                    // A wire that changed may reach components directly next to it.
                    for direction in Direction::ALL {
                        let neighbour = offset(wire, direction);
                        if let Some(state) = world.block(neighbour)
                            && !is_wire(state)
                        {
                            self.update_component(world, neighbour, state);
                        }
                    }
                }
            }
            // Every member of this network is up to date now, so the ones still waiting need no
            // walk of their own. If a component next to a wire changed as well (it is in `dirty`
            // too), they stay and see the new block.
            if network.closed && self.dirty.len() == dirty_before + rewired {
                for wire in &network.wires {
                    self.wires.remove(wire);
                }
            }
        }
    }

    fn write(&mut self, world: &mut impl RedstoneWorld, pos: [i32; 3], state: u16) {
        if world.block(pos) == Some(state) {
            return;
        }
        world.set_block(pos, state);
        self.dirty.push_back(pos);
        self.watched(world, pos);
        self.reshape(world, pos, state);
    }

    /// `ObserverBlock.updateShape` of the observers that look at `pos`. They see the change before
    /// whatever changed there asks for a tick of its own.
    fn watched(&mut self, world: &impl RedstoneWorld, pos: [i32; 3]) {
        for direction in UPDATE_ORDER {
            let at = offset(pos, direction);
            // One that is already pulsing ignores it.
            if let Some(state) = world.block(at)
                && is_observer(state)
                && facing(state) == Some(direction.opposite())
                && !property_bool(state, "powered")
            {
                self.schedule(at, Kind::Observer, 2);
            }
        }
    }

    /// The observers beside blocks that took another shape.
    pub(super) fn shapes_changed(&mut self, world: &impl RedstoneWorld, changed: &[[i32; 3]]) {
        for &pos in changed {
            self.watched(world, pos);
        }
    }

    /// The sides of a wire follow what is beside it at once; its power comes later.
    fn turn_wire(&mut self, world: &mut impl RedstoneWorld, pos: [i32; 3], state: u16) {
        if let Some(next) = with_wire_shape(state, power_of_wire(state), world, pos)
            && next != state
        {
            world.set_block(pos, next);
            self.turned.push(pos);
            self.watched(world, pos);
            self.reshape(world, pos, next);
        }
    }

    /// The blocks around `pos` see a new shape there. Few of them mind one of a wire.
    fn reshape(&mut self, world: &impl RedstoneWorld, pos: [i32; 3], state: u16) {
        let hangs = |direction: Direction| {
            world.block(offset(pos, direction)).is_some_and(|state| {
                state != 0
                    && !is_wire(state)
                    && !is_conductor(state)
                    && (direction == Direction::Up || holder(state) == Some(direction.opposite()))
            })
        };
        if !is_wire(state) || Direction::ALL.into_iter().any(hangs) {
            self.reshaped.push(pos);
        }
    }

    /// A wire, diode or rail that hears of a change and has lost its hold breaks
    /// (`DiodeBlock.neighborChanged`, `RedStoneWireBlock.neighborChanged`,
    /// `BaseRailBlock.neighborChanged`). Returns whether it did.
    fn falls(&mut self, world: &mut impl RedstoneWorld, pos: [i32; 3], state: u16) -> bool {
        let Some(below) = world.block(offset(pos, Direction::Down)) else {
            return false;
        };
        if !class::has(state, class::NEEDS_FLOOR) {
            return false;
        }
        let leans = |world: &_| {
            // `BaseRailBlock.shouldBeRemoved`: a slope leans on the block it climbs.
            let Some(up) = property(state, "shape").and_then(|s| s.strip_prefix("ascending_"))
            else {
                return true;
            };
            let side = HORIZONTAL
                .into_iter()
                .find(|&side| super::neighbors::direction_key(side) == up);
            side.and_then(|side| RedstoneWorld::block(world, offset(pos, side)))
                .is_none_or(super::neighbors::supports_rigid)
        };
        let holds = if is_wire(state) {
            can_hold_wire(below)
        } else {
            (class::has(below, class::CONDUCTOR) || super::neighbors::supports_rigid(below))
                && (is_repeater(state) || is_comparator(state) || leans(world))
        };
        if holds {
            return false;
        }
        world.set_block(pos, super::neighbors::left_behind(state, 0));
        self.gone.push_back((pos, state));
        self.fallen.push((pos, state));
        true
    }

    fn after_change(
        &mut self,
        world: &mut impl RedstoneWorld,
        pos: [i32; 3],
        wake: bool,
        before: Before,
    ) {
        let mut wakes = Vec::new();
        let now = world.block(pos).unwrap_or(0);
        let commanded = self.set_by_command.contains_key(&pos);
        let stood = match before {
            Before::Was(state) | Before::Fell(state) => Some(state),
            _ => None,
        };
        let arrived = stood.is_some_and(|before| name(before) != name(now));
        if matches!(before, Before::Shape) {
        } else if is_wire(now) {
            // `RedStoneWireBlock.onPlace`: a wire put where one lies waits to be told.
            if commanded && stood.is_some_and(is_wire) {
                self.turn_wire(world, pos, now);
            } else {
                self.wires.insert(pos);
            }
        } else if commanded && is_observer(now) {
            self.observer_arrived(world, pos);
        } else if commanded && is_repeater(now) {
            self.update_lock(world, pos, now);
        } else if class::has(now, class::NEEDS_FLOOR)
            && super::rails::is_rail(now)
            && (arrived || matches!(before, Before::Unknown))
        {
            self.connect_rail(world, pos, true);
            let now = world.block(pos).unwrap_or(now);
            self.update_component(world, pos, now);
        } else if is_piston(now) {
            // `PistonBaseBlock.onPlace`.
            if arrived {
                self.tell(world, pos);
            }
        } else if !(commanded && ignores_its_own_placement(now)) {
            self.update_component(world, pos, now);
        }
        // `updateShape` of the six blocks beside it.
        let still = matches!(before, Before::Same | Before::Shape);
        if !still {
            self.watched(world, pos);
        }
        for direction in UPDATE_ORDER {
            let neighbour = offset(pos, direction);
            let Some(state) = world.block(neighbour) else {
                if wake {
                    wakes.push((neighbour, pos));
                }
                continue;
            };
            if is_wire(state) {
                // It had reached out to what was here and lets go of it as a cross.
                let reached = |other: u16| should_connect_to(other, Some(direction.opposite()));
                if direction != Direction::Up
                    && direction != Direction::Down
                    && !self.fleeting
                    && stood.is_some_and(reached)
                    && !reached(now)
                    && let Some(cross) = crossed(state)
                {
                    self.turn_wire(world, neighbour, cross);
                    if world.block(neighbour) == Some(state) {
                        world.set_block(neighbour, cross);
                    }
                } else if !still {
                    self.turn_wire(world, neighbour, state);
                }
                self.wires.insert(neighbour);
            } else if is_repeater(state) {
                self.update_lock(world, neighbour, state);
            }
        }
        // Wires link up and down staircases (`updateIndirectNeighbourShapes`).
        let wired = |before| match before {
            Before::Same | Before::Shape => false,
            Before::Was(state) | Before::Fell(state) => is_wire(state),
            Before::Unknown => true,
        };
        if is_wire(now) || wired(before) {
            for side in HORIZONTAL {
                for way in [Direction::Down, Direction::Up] {
                    let beside = offset(offset(pos, side), way);
                    if world.block(beside).is_some_and(is_wire) {
                        self.wires.insert(beside);
                    }
                }
            }
        }
        // `PistonHeadBlock.affectNeighborsAfterRemoval`: a piston does not outlive its head.
        if let Some(head) = stood.filter(|&state| arrived && name(state) == Some("piston_head"))
            && let Some(front) = facing(head)
        {
            let base = offset(pos, front.opposite());
            if let Some(state) = world.block(base)
                && super::piston::piston(state)
                    == Some((front, property(head, "type") == Some("sticky"), true))
            {
                world.set_block(base, 0);
                self.gone.push_back((base, state));
                self.fallen.push((base, state));
            }
        }
        // `neighborChanged` of those who hear of it.
        let mut told = Told::of(pos, now, before, commanded);
        // `updateNeighbourForOutputSignal`. What switches may still have a frame on it.
        told.output &= class::has(now, class::ANALOG)
            || match before {
                Before::Same => !class::has(now, class::SOURCE | class::WIRE),
                Before::Shape => false,
                Before::Was(state) | Before::Fell(state) => class::has(state, class::ANALOG),
                Before::Unknown => true,
            };
        self.from_source = class::has(now, class::SOURCE)
            || (told.all || told.around[0].is_some())
                && stood.is_some_and(|state| class::has(state, class::SOURCE));
        // Whoever changes blocks himself tells the fluids beside them.
        self.wets = matches!(before, Before::Same);
        let first = self.fluids.len();
        if told.beside {
            for direction in UPDATE_ORDER {
                self.tell(world, offset(pos, direction));
            }
        } else {
            for direction in UPDATE_ORDER {
                let other = offset(pos, direction);
                if told.reaches(other) {
                    self.tell(world, other);
                }
            }
        }
        self.wets = true;
        let beside = self.fluids.len();
        for step in RING.iter() {
            let other = [pos[0] + step[0], pos[1] + step[1], pos[2] + step[2]];
            let hears = told.reaches(other)
                || told.output
                    && step[1] == 0
                    && (step[0] == 0 || step[2] == 0)
                    && world.block(other).is_some_and(is_comparator)
                    && (world.block([pos[0] + step[0] / 2, pos[1], pos[2] + step[2] / 2]))
                        .is_some_and(is_conductor);
            if hears && !self.tell(world, other) && wake {
                // Most of the cells two steps away hold nothing that listens.
                let listens = world.signal_block(other).is_none_or(|state| {
                    class::has(
                        state,
                        class::WIRE
                            | class::PISTON
                            | class::REACTS
                            | class::DISPENSES
                            | class::LIQUID
                            | class::TRACK,
                    )
                });
                if listens {
                    wakes.push((other, pos));
                }
            }
        }
        self.wets = false;
        if told.all {
            // Those beside it hear of it last.
            self.fluids[first..].rotate_left(beside - first);
        }
        // `RedStoneWireBlock.updateNeighborsOfNeighboringWires`.
        if arrived && (is_wire(now) || stood.is_some_and(is_wire)) {
            for side in HORIZONTAL {
                let beside = offset(pos, side);
                let solid = world.block(beside).is_some_and(is_conductor);
                let way = if solid {
                    Direction::Up
                } else {
                    Direction::Down
                };
                for wire in [beside, offset(beside, way)] {
                    if world.block(wire).is_some_and(is_wire) {
                        for direction in UPDATE_ORDER {
                            self.tell(world, offset(wire, direction));
                        }
                        for step in RING.iter() {
                            self.tell(
                                world,
                                [wire[0] + step[0], wire[1] + step[1], wire[2] + step[2]],
                            );
                        }
                    }
                }
            }
        }
        if told.itself {
            self.tell(world, pos);
        }
        wakes.sort_unstable();
        wakes.dedup();
        if !wakes.is_empty() {
            world.wake_redstone(&wakes);
        }
    }

    /// `neighborChanged` of the block at `pos`. False if this region does not know the block.
    fn tell(&mut self, world: &mut impl RedstoneWorld, pos: [i32; 3]) -> bool {
        let Some(state) = world.block(pos) else {
            return false;
        };
        if is_piston(state) {
            if self.told_pistons.insert(pos) {
                self.pistons.push(pos);
            }
        } else if class::has(state, class::DISPENSES) {
            self.dispensers.push(pos);
        } else if class::has(state, class::LIQUID) {
            if self.wets {
                self.fluids.push(pos);
            }
        } else if class::has(state, class::TRACK) {
            if !self.falls(world, pos, state)
                && self.from_source
                && super::rails::switches(|at| world.block(at), pos)
            {
                self.connect_rail(world, pos, false);
            }
        } else if is_wire(state) {
            if !self.falls(world, pos, state) {
                self.wires.insert(pos);
            }
        } else {
            self.update_component(world, pos, state);
        }
        true
    }

    /// `BaseRailBlock.updateDir`.
    fn connect_rail(&mut self, world: &mut impl RedstoneWorld, pos: [i32; 3], placed: bool) {
        let powered = input_power(world, pos, &self.analog) > 0;
        for (at, state) in super::rails::connect(|at| world.block(at), pos, powered, placed) {
            self.write(world, at, state);
        }
    }

    fn update_component(&mut self, world: &mut impl RedstoneWorld, pos: [i32; 3], state: u16) {
        if !class::has(state, class::REACTS) || self.falls(world, pos, state) {
            return;
        }
        let Some(name) = name(state) else {
            return;
        };
        match name {
            "redstone_wire" => {
                self.wires.insert(pos);
            }
            "repeater" => {
                // `RepeaterBlock.updateShape` refreshes `locked`; `DiodeBlock.neighborChanged`
                // then runs `checkTickOnNeighbor`.
                self.update_lock(world, pos, state);
                let state = world.block(pos).unwrap_or(state);
                self.check_repeater_tick(world, pos, state);
            }
            "comparator" => self.check_comparator_tick(world, pos, state),
            "redstone_torch" | "redstone_wall_torch" => {
                // `RedstoneTorchBlock.neighborChanged`: a torch that disagrees with its input
                // looks again in two ticks, unless it is already due.
                let input = torch_input(world, pos, state, &self.analog);
                if property_bool(state, "lit") == input
                    && !self.will_tick_this_tick(pos, Kind::Torch)
                {
                    self.schedule(pos, Kind::Torch, 2);
                }
            }
            "redstone_lamp" => {
                // `RedstoneLampBlock.neighborChanged`: lights at once, goes dark after 4 ticks.
                let signal = input_power(world, pos, &self.analog) > 0;
                let lit = property_bool(state, "lit");
                if lit && !signal {
                    self.schedule(pos, Kind::LampOff, 4);
                } else if !lit
                    && signal
                    && let Some(next) = with_properties(state, &[("lit", "true")])
                {
                    self.write(world, pos, next);
                }
            }
            "note_block" => {
                // `NoteBlock.neighborChanged`: only a rising signal plays the note, and playing
                // it does not change the note itself.
                let powered = input_power(world, pos, &self.analog) > 0;
                if powered != property_bool(state, "powered")
                    && let Some(next) = with_properties(
                        state,
                        &[("powered", if powered { "true" } else { "false" })],
                    )
                {
                    if powered {
                        self.notes.push((pos, next));
                    }
                    self.write(world, pos, next);
                }
            }
            "bell" => {
                // `BellBlock.neighborChanged` rings when the signal rises.
                let powered = input_power(world, pos, &self.analog) > 0;
                if powered != property_bool(state, "powered")
                    && let Some(next) = with_properties(
                        state,
                        &[("powered", if powered { "true" } else { "false" })],
                    )
                {
                    if powered {
                        self.sounds.push(BlockCue {
                            pos,
                            sound: "minecraft:block.bell.use".to_owned(),
                            random_pitch: false,
                        });
                    }
                    self.write(world, pos, next);
                }
            }
            "tnt" => {
                if input_power(world, pos, &self.analog) > 0 {
                    let air = blocks::default_state("air").unwrap_or(0);
                    self.write(world, pos, air);
                    self.primed.push((pos, ferrite_entity::tnt::FUSE));
                }
            }
            // `HopperBlock.checkPoweredState`.
            "hopper" => {
                let enabled = input_power(world, pos, &self.analog) == 0;
                if enabled != property_bool(state, "enabled")
                    && let Some(next) = with_properties(
                        state,
                        &[("enabled", if enabled { "true" } else { "false" })],
                    )
                {
                    self.write(world, pos, next);
                }
            }
            "powered_rail" | "activator_rail" => {
                let powered = rail_powered(world, pos, state, &self.analog);
                if powered != property_bool(state, "powered")
                    && let Some(next) = with_properties(
                        state,
                        &[("powered", if powered { "true" } else { "false" })],
                    )
                {
                    self.write(world, pos, next);
                    // `updateNeighborsAt(pos.below())`, and above on a slope, reach the rails
                    // diagonally up and down the track.
                    self.dirty.push_back(offset(pos, Direction::Down));
                    if property(state, "shape").is_some_and(|shape| shape.starts_with("ascending"))
                    {
                        self.dirty.push_back(offset(pos, Direction::Up));
                    }
                }
            }
            "daylight_detector" => {
                self.daylights.insert(pos);
                self.schedule(pos, Kind::Daylight, 20);
                self.update_daylight(world, pos);
            }
            _ if name.ends_with("_button") => {
                self.plates.remove(&pos);
                if property_bool(state, "powered") {
                    let delay = if name.starts_with("stone_") {
                        STONE_BUTTON_TICKS
                    } else {
                        WOOD_BUTTON_TICKS
                    };
                    self.schedule(pos, Kind::Button, delay);
                }
            }
            // `LightningRodBlock.ACTIVATION_TICKS`
            _ if name.ends_with("lightning_rod") => {
                if property_bool(state, "powered") {
                    self.schedule(pos, Kind::Button, 8);
                }
            }
            _ if name.ends_with("_pressure_plate") || name == "detector_rail" => {
                self.plates.insert(pos);
            }
            _ if name.ends_with("_door") => self.update_door(world, pos, state),
            _ if name.ends_with("_trapdoor") || name.ends_with("_fence_gate") => {
                self.update_openable(world, pos, state);
            }
            _ if name.ends_with("_shelf") => self.update_shelf(world, pos, state),
            _ if name.ends_with("copper_bulb") => self.update_bulb(world, pos, state),
            _ if name.ends_with("_head") || name.ends_with("_skull") => {
                // `AbstractSkullBlock.neighborChanged`: powered dragon and piglin heads move.
                let powered = input_power(world, pos, &self.analog) > 0;
                if property(state, "powered").is_some()
                    && powered != property_bool(state, "powered")
                    && let Some(next) = with_properties(
                        state,
                        &[("powered", if powered { "true" } else { "false" })],
                    )
                {
                    self.write(world, pos, next);
                }
            }
            _ => {}
        }
    }

    /// `CopperBulbBlock.checkAndFlip`: every rising signal switches the bulb.
    fn update_bulb(&mut self, world: &mut impl RedstoneWorld, pos: [i32; 3], state: u16) {
        let powered = input_power(world, pos, &self.analog) > 0;
        if powered == property_bool(state, "powered") {
            return;
        }
        let lit = property_bool(state, "lit") != powered;
        let flag = |on: bool| if on { "true" } else { "false" };
        if powered {
            self.sounds.push(BlockCue {
                pos,
                sound: if lit {
                    "minecraft:block.copper_bulb.turn_on".to_owned()
                } else {
                    "minecraft:block.copper_bulb.turn_off".to_owned()
                },
                random_pitch: false,
            });
        }
        if let Some(next) =
            with_properties(state, &[("lit", flag(lit)), ("powered", flag(powered))])
        {
            self.write(world, pos, next);
        }
    }

    /// `ShelfBlock.neighborChanged` and `onPlace`: a powered shelf joins the powered shelves
    /// beside it into a row of up to three, and leaves the row when the power goes.
    fn update_shelf(&mut self, world: &mut impl RedstoneWorld, pos: [i32; 3], state: u16) {
        let powered = input_power(world, pos, &self.analog) > 0;
        if powered == property_bool(state, "powered") {
            if powered {
                // A shelf that was broken or turned leaves its neighbours behind.
                self.write(world, pos, shelf::settled(world, pos, state));
            }
            return;
        }
        let next = if powered {
            with_properties(state, &[("powered", "true")])
        } else {
            with_properties(
                state,
                &[("powered", "false"), ("side_chain", "unconnected")],
            )
        };
        let Some(next) = next else {
            return;
        };
        self.write(world, pos, next);
        self.sounds.push(BlockCue {
            pos,
            sound: if powered {
                "minecraft:block.shelf.activate".to_owned()
            } else {
                "minecraft:block.shelf.deactivate".to_owned()
            },
            random_pitch: false,
        });
        let changes = if powered {
            shelf::connect(world, pos, next)
        } else {
            shelf::disconnect(world, pos, next)
        };
        for (at, state) in changes {
            self.write(world, at, state);
        }
    }

    fn update_openable(&mut self, world: &mut impl RedstoneWorld, pos: [i32; 3], state: u16) {
        let powered = input_power(world, pos, &self.analog) > 0;
        if powered == property_bool(state, "powered") {
            return;
        }
        let open = if powered { "true" } else { "false" };
        if let Some(next) = with_properties(state, &[("powered", open), ("open", open)]) {
            if property_bool(state, "open") != powered {
                self.open_sound(pos, state, powered);
            }
            self.write(world, pos, next);
        }
    }

    /// Doors, trapdoors and gates pitch their sound at random.
    fn open_sound(&mut self, pos: [i32; 3], state: u16, open: bool) {
        if let Some((name, _)) = ferrite_data::blocks::state(state) {
            self.sounds.push(BlockCue {
                pos,
                sound: super::block_sounds::openable(name, open),
                random_pitch: true,
            });
        }
    }

    fn click_sound(&mut self, pos: [i32; 3], state: u16, on: bool) {
        if let Some((name, _)) = ferrite_data::blocks::state(state) {
            self.sounds.push(BlockCue {
                pos,
                sound: super::block_sounds::click(name, on),
                random_pitch: false,
            });
        }
    }

    fn update_door(&mut self, world: &mut impl RedstoneWorld, pos: [i32; 3], state: u16) {
        // Vanilla `DoorBlock.getInputSignal`: the upper half reads the signal at the lower
        // half, so the two halves never fight over the power state.
        let (pos, state) = if property(state, "half") == Some("upper") {
            let lower = offset(pos, Direction::Down);
            match world.block(lower) {
                Some(lower_state) if name(lower_state) == name(state) => (lower, lower_state),
                _ => return,
            }
        } else {
            (pos, state)
        };
        // `DoorBlock.neighborChanged`: either half's neighbours power the door.
        let powered = input_power(world, pos, &self.analog) > 0
            || input_power(world, offset(pos, Direction::Up), &self.analog) > 0;
        if powered == property_bool(state, "powered") {
            return;
        }
        let open = if powered { "true" } else { "false" };
        if let Some(next) = with_properties(state, &[("powered", open), ("open", open)]) {
            if property_bool(state, "open") != powered {
                self.open_sound(pos, state, powered);
            }
            self.write(world, pos, next);
        }
        // `DoorBlock.setOpen` updates the other half too.
        let other_pos = offset(pos, Direction::Up);
        if let Some(other_state) = world.block(other_pos)
            && name(other_state) == name(state)
            && let Some(next) = with_properties(other_state, &[("powered", open), ("open", open)])
        {
            self.write(world, other_pos, next);
        }
    }

    fn release_button(&mut self, world: &mut impl RedstoneWorld, pos: [i32; 3]) {
        let Some(state) = world.block(pos) else {
            return;
        };
        let lectern = name(state) == Some("lectern");
        let rod = name(state).is_some_and(|name| name.ends_with("lightning_rod"));
        if (is_button(state) || lectern || rod)
            && property_bool(state, "powered")
            && let Some(next) = with_properties(state, &[("powered", "false")])
        {
            if !lectern && !rod {
                self.click_sound(pos, state, false);
            }
            self.write(world, pos, next);
        }
    }

    /// `RepeaterBlock.updateShape`: the `locked` property follows a powered diode on a side.
    fn update_lock(&mut self, world: &mut impl RedstoneWorld, pos: [i32; 3], state: u16) {
        let Some(direction) = facing(state) else {
            return;
        };
        // Comparators have no `locked` property and are never locked.
        if property(state, "locked").is_none() {
            return;
        }
        let locked = is_locked(world, pos, direction, &self.analog);
        if locked != property_bool(state, "locked")
            && let Some(next) =
                with_properties(state, &[("locked", if locked { "true" } else { "false" })])
        {
            self.write(world, pos, next);
        }
    }

    /// `DiodeBlock.checkTickOnNeighbor` for a repeater.
    fn check_repeater_tick(&mut self, world: &mut impl RedstoneWorld, pos: [i32; 3], state: u16) {
        let Some(facing) = facing(state) else {
            return;
        };
        if is_locked(world, pos, facing, &self.analog) {
            return;
        }
        let powered = property_bool(state, "powered");
        let should_turn_on = Probe::new(world, &self.analog).diode_input(pos, facing) > 0;
        if powered == should_turn_on || self.will_tick_this_tick(pos, Kind::Diode) {
            return;
        }
        // `shouldPrioritize`: a diode in front that points across this one reads it first.
        let front = offset(pos, facing.opposite());
        let priority = if world
            .signal_block(front)
            .is_some_and(|other| is_diode(other) && self::facing(other) != Some(facing.opposite()))
        {
            EXTREMELY_HIGH
        } else if powered {
            VERY_HIGH
        } else {
            HIGH
        };
        let delay = u64::from(property_u8(state, "delay").unwrap_or(1)) * 2;
        self.schedule_with(pos, Kind::Diode, delay, priority);
    }

    /// `ComparatorBlock.checkTickOnNeighbor`: look again when the output or `powered` is stale.
    fn check_comparator_tick(&mut self, world: &mut impl RedstoneWorld, pos: [i32; 3], state: u16) {
        let Some(facing) = facing(state) else {
            return;
        };
        if self.will_tick_this_tick(pos, Kind::Diode) {
            return;
        }
        let powered = property_bool(state, "powered");
        let output = Probe::new(world, &self.analog).comparator_output(pos, state);
        // The output lives in a block entity in vanilla; a powered comparator whose output
        // this region has not computed yet counts as stale.
        let stored = self
            .analog
            .get(&pos)
            .copied()
            .unwrap_or(if powered { u8::MAX } else { 0 });
        if output == stored && powered == (output > 0) {
            return;
        }
        let front = offset(pos, facing.opposite());
        let priority = if world
            .signal_block(front)
            .is_some_and(|other| is_diode(other) && self::facing(other) != Some(facing.opposite()))
        {
            HIGH
        } else {
            NORMAL
        };
        self.schedule_with(pos, Kind::Diode, 2, priority);
    }

    /// The tick of a repeater (`DiodeBlock.tick`) or comparator (`ComparatorBlock.tick`).
    fn update_diode(&mut self, world: &mut impl RedstoneWorld, pos: [i32; 3]) {
        let Some(state) = world.block(pos) else {
            return;
        };
        let Some(facing) = facing(state) else {
            return;
        };
        if is_repeater(state) {
            if is_locked(world, pos, facing, &self.analog) {
                return;
            }
            let powered = property_bool(state, "powered");
            let should_turn_on = Probe::new(world, &self.analog).diode_input(pos, facing) > 0;
            if powered && !should_turn_on {
                if let Some(next) = with_properties(state, &[("powered", "false")]) {
                    self.write(world, pos, next);
                }
            } else if !powered {
                if let Some(next) = with_properties(state, &[("powered", "true")]) {
                    self.write(world, pos, next);
                }
                if !should_turn_on {
                    // A pulse shorter than the delay is stretched to the full delay.
                    let delay = u64::from(property_u8(state, "delay").unwrap_or(1)) * 2;
                    self.schedule_with(pos, Kind::Diode, delay, VERY_HIGH);
                }
            }
            return;
        }
        // `ComparatorBlock.refreshOutputState`.
        let output = Probe::new(world, &self.analog).comparator_output(pos, state);
        let previous = self.analog.insert(pos, output);
        if previous != Some(output) {
            // The comparator's state only carries `powered`; a change between two non-zero
            // strengths must still refresh what it feeds (`DiodeBlock.updateNeighborsInFront`).
            let front = offset(pos, facing.opposite());
            self.tell(world, front);
            for direction in UPDATE_ORDER {
                let other = offset(front, direction);
                if other != pos {
                    self.tell(world, other);
                }
            }
        }
        let powered = output > 0;
        if powered != property_bool(state, "powered")
            && let Some(next) = with_properties(
                state,
                &[("powered", if powered { "true" } else { "false" })],
            )
        {
            self.write(world, pos, next);
        }
    }

    /// `RedstoneLampBlock.tick`: a lit lamp without a signal goes dark.
    fn lamp_off(&mut self, world: &mut impl RedstoneWorld, pos: [i32; 3]) {
        let Some(state) = world.block(pos) else {
            return;
        };
        if name(state) == Some("redstone_lamp")
            && property_bool(state, "lit")
            && input_power(world, pos, &self.analog) == 0
            && let Some(next) = with_properties(state, &[("lit", "false")])
        {
            self.write(world, pos, next);
        }
    }

    fn update_torch(&mut self, world: &mut impl RedstoneWorld, pos: [i32; 3]) {
        let Some(state) = world.block(pos) else {
            return;
        };
        if !is_torch(state) {
            return;
        }
        let input = torch_input(world, pos, state, &self.analog);
        let lit = property_bool(state, "lit");
        // `RedstoneTorchBlock.tick`: forget toggles older than 60 ticks (`RECENT_TOGGLES`).
        let clock = self.clock;
        let recent = self.toggles.entry(pos).or_default();
        while recent
            .front()
            .is_some_and(|&time| clock.saturating_sub(time) > TORCH_TOGGLE_WINDOW)
        {
            recent.pop_front();
        }
        if lit {
            if !input {
                return;
            }
            // Turning off is what counts; the eighth toggle in the window burns the torch out
            // and it looks again after 160 ticks (`isToggledTooFrequently(level, pos, true)`).
            recent.push_back(clock);
            let burnt_out = recent.len() >= TORCH_MAX_TOGGLES;
            if let Some(next) = with_properties(state, &[("lit", "false")]) {
                self.write(world, pos, next);
            }
            if burnt_out {
                self.schedule(pos, Kind::Torch, TORCH_BURNOUT_TICKS);
            }
        } else if !input
            && recent.len() < TORCH_MAX_TOGGLES
            && let Some(next) = with_properties(state, &[("lit", "true")])
        {
            self.write(world, pos, next);
        }
    }

    fn pulse_observer(&mut self, world: &mut impl RedstoneWorld, pos: [i32; 3]) {
        let Some(state) = world.block(pos) else {
            return;
        };
        if !is_observer(state) || property_bool(state, "powered") {
            return;
        }
        if let Some(next) = with_properties(state, &[("powered", "true")]) {
            self.write(world, pos, next);
            self.schedule(pos, Kind::Observer, 2);
        }
    }

    fn unpulse_observer(&mut self, world: &mut impl RedstoneWorld, pos: [i32; 3]) {
        let Some(state) = world.block(pos) else {
            return;
        };
        if is_observer(state)
            && property_bool(state, "powered")
            && let Some(next) = with_properties(state, &[("powered", "false")])
        {
            self.write(world, pos, next);
        }
    }

    fn update_daylight(&mut self, world: &mut impl RedstoneWorld, pos: [i32; 3]) {
        let Some(state) = world.block(pos) else {
            return;
        };
        if name(state) != Some("daylight_detector") {
            return;
        }
        let power = world
            .daylight(pos, property_bool(state, "inverted"))
            .min(15);
        if property_u8(state, "power") == Some(power) {
            return;
        }
        self.daylights.insert(pos);
        self.schedule(pos, Kind::Daylight, 20);
        if let Some(next) = with_properties(state, &[("power", POWER[usize::from(power)])]) {
            self.write(world, pos, next);
        }
    }

    fn tick_daylights(&mut self, world: &mut impl RedstoneWorld) {
        let detectors: Vec<_> = self.daylights.iter().copied().collect();
        for pos in detectors {
            if !world.ticking(pos) {
                continue;
            }
            self.update_daylight(world, pos);
        }
    }

    /// Vanilla `BasePressurePlateBlock`: a released plate presses as soon as something touches it
    /// (`entityInside`); a pressed one looks again only when its scheduled tick comes up, 20 ticks
    /// after the last look (10 for weighted plates), and keeps looking while it is occupied.
    ///
    /// `pressed` says which of the two: the pressed ones, in the time of the scheduled ticks, or
    /// the released ones, once the entities have moved.
    fn tick_plates(&mut self, world: &mut impl RedstoneWorld, pressed: bool) {
        let occupants = std::mem::take(&mut self.occupants);
        let plates: Vec<_> = self.plates.iter().copied().collect();
        for pos in plates {
            if !world.ticking(pos) {
                continue;
            }
            let Some(state) = world.block(pos) else {
                continue;
            };
            let is_pressed = property_bool(state, "powered")
                || property_u8(state, "power").is_some_and(|power| power > 0);
            if is_pressed != pressed && is_pressed_by_entities(state) {
                continue;
            }
            if is_detector_rail(state) {
                self.tick_detector_rail(world, pos, state, &occupants);
                continue;
            }
            if tripwire::is_wire(state) {
                self.tick_string(world, pos, state, &occupants);
                continue;
            }
            if !is_pressure_plate(state) {
                self.plates.remove(&pos);
                self.plate_due.remove(&pos);
                continue;
            }
            let Some(plate) = name(state) else {
                continue;
            };
            let weighted_max = match plate {
                "light_weighted_pressure_plate" => Some(15),
                "heavy_weighted_pressure_plate" => Some(150),
                _ => None,
            };
            let current = if weighted_max.is_some() {
                property_u8(state, "power").unwrap_or(0)
            } else if property_bool(state, "powered") {
                15
            } else {
                0
            };
            let looks = current == 0
                || self
                    .plate_due
                    .get(&pos)
                    .is_none_or(|due| *due <= self.clock);
            if !looks {
                continue;
            }
            // Stone and blackstone plates sense living entities only.
            let living_only =
                plate.starts_with("stone_") || plate.starts_with("polished_blackstone_");
            let mut touching = occupants
                .iter()
                .filter(|o| (!living_only || o.living) && o.touches(pos))
                .filter(|o| current > 0 || o.id.is_none_or(|who| world.may_press(pos, who)));
            let count = match weighted_max {
                Some(_) => touching.count(),
                None => usize::from(touching.next().is_some()),
            };
            let signal = match weighted_max {
                Some(max) if count > 0 => {
                    let held = count.min(max) as f32;
                    (held / max as f32 * 15.0).ceil() as u8
                }
                Some(_) => 0,
                None => u8::from(count > 0) * 15,
            };
            if signal != current {
                let changes: [(&str, String); 1] = if weighted_max.is_some() {
                    [("power", signal.to_string())]
                } else {
                    [("powered", (signal > 0).to_string())]
                };
                let refs = [(changes[0].0, changes[0].1.as_str())];
                if let Some(next) = with_properties(state, &refs) {
                    if (signal > 0) != (current > 0) {
                        self.click_sound(pos, state, signal > 0);
                    }
                    self.write(world, pos, next);
                }
            }
            if signal > 0 {
                let time = if weighted_max.is_some() { 10 } else { 20 };
                self.plate_due.insert(pos, self.clock + time);
            } else {
                self.plate_due.remove(&pos);
                self.plates.remove(&pos);
            }
        }
        self.occupants = occupants;
    }

    /// `DetectorRailBlock.checkPressed`: a cart presses the rail as soon as it touches it; a
    /// pressed rail looks again every 20 ticks and is let go when no cart is left.
    fn tick_detector_rail(
        &mut self,
        world: &mut impl RedstoneWorld,
        pos: [i32; 3],
        state: u16,
        occupants: &[Occupant],
    ) {
        let powered = property_bool(state, "powered");
        if powered
            && self
                .plate_due
                .get(&pos)
                .is_some_and(|due| *due > self.clock)
        {
            return;
        }
        let carts = || {
            occupants
                .iter()
                .filter(|o| o.cart.is_some() && o.on_rail(pos))
        };
        let pressed = carts().next().is_some();
        if pressed != powered
            && let Some(next) = with_properties(
                state,
                &[("powered", if pressed { "true" } else { "false" })],
            )
        {
            self.write(world, pos, next);
        }
        // `updateNeighbourForOutputSignal`.
        let signal = carts().filter_map(|o| o.cart).find(|&s| s > 0).unwrap_or(0);
        let before = if pressed {
            self.analog.insert(pos, signal)
        } else {
            self.analog.remove(&pos)
        };
        if before.unwrap_or(0) != signal {
            self.dirty.push_back(pos);
        }
        if pressed {
            self.plate_due.insert(pos, self.clock + 20);
        } else {
            self.plate_due.remove(&pos);
            self.plates.remove(&pos);
        }
    }

    /// Replaces the item-frame strengths (`ItemFrame.getAnalogOutput`) the region computed:
    /// `(block, facing, strength)` per frame. A face with two frames counts as none, like
    /// `ComparatorBlock.getItemFrame`, which needs exactly one. Blocks whose frame output
    /// changed update their neighbours (`updateNeighbourForOutputSignal`).
    pub fn set_item_frames(&mut self, frames: &[([i32; 3], Direction, u8)]) {
        let mut counted: FxMap<[i32; 3], (u32, u8)> = FxMap::default();
        for &(pos, facing, strength) in frames {
            let entry = counted
                .entry(frame_key(pos, facing))
                .or_insert((0, strength));
            entry.0 += 1;
        }
        let next: FxMap<[i32; 3], u8> = counted
            .into_iter()
            .filter_map(|(key, (count, strength))| (count == 1).then_some((key, strength)))
            .collect();
        self.replace_outputs(
            &next,
            |key| key[1].abs() >= FRAME_BIAS / 2,
            |key| {
                let index = (key[1] + FRAME_BIAS / 2).div_euclid(FRAME_BIAS);
                [key[0], key[1] - index * FRAME_BIAS, key[2]]
            },
        );
    }

    /// Replaces the open-viewer counts of trapped chests (`TrappedChestBlock.getSignal`,
    /// clamped to 0..=15 when read). A chest nobody has open is simply absent.
    pub fn set_chest_viewers(&mut self, viewers: &std::collections::HashMap<[i32; 3], u8>) {
        let next: FxMap<[i32; 3], u8> = viewers
            .iter()
            .filter(|&(_, &count)| count > 0)
            .map(|(&pos, &count)| (pos, count))
            .collect();
        let chests = std::mem::take(&mut self.chests);
        for pos in chests
            .iter()
            .filter(|pos| !next.contains_key(*pos))
            .copied()
        {
            self.analog.remove(&pos);
            self.dirty.push_back(pos);
        }
        for (&pos, &count) in &next {
            if self.analog.insert(pos, count) != Some(count) {
                self.dirty.push_back(pos);
            }
        }
        self.chests = next.keys().copied().collect();
    }

    fn replace_outputs(
        &mut self,
        next: &FxMap<[i32; 3], u8>,
        is_member: impl Fn([i32; 3]) -> bool,
        block_of: impl Fn([i32; 3]) -> [i32; 3],
    ) {
        let stale: Vec<[i32; 3]> = self
            .analog
            .keys()
            .copied()
            .filter(|&key| is_member(key) && !next.contains_key(&key))
            .collect();
        for key in stale {
            self.analog.remove(&key);
            self.dirty.push_back(block_of(key));
        }
        for (&key, &strength) in next {
            if self.analog.insert(key, strength) != Some(strength) {
                self.dirty.push_back(block_of(key));
            }
        }
    }

    /// Entities other than players for this tick's pressure plates.
    pub fn set_occupants(&mut self, occupants: Vec<Occupant>) {
        self.occupants = occupants;
    }

    /// Whether item-frame outputs are currently held, so the region can clear them.
    pub fn has_frames(&self) -> bool {
        self.analog.keys().any(|key| key[1].abs() >= FRAME_BIAS / 2)
    }

    /// Whether any trapped chest has viewers recorded.
    pub fn has_chests(&self) -> bool {
        !self.chests.is_empty()
    }

    /// Whether any pressure plate may be pressed or let go.
    pub fn has_plates(&self) -> bool {
        !self.plates.is_empty()
    }

    /// Whether the redstone engine has no scheduled ticks, dirty blocks, wires, plates, or
    /// daylight detectors active.
    #[inline]
    pub fn is_idle(&self) -> bool {
        self.scheduled.is_empty()
            && self.dirty.is_empty()
            && self.wires.is_empty()
            && self.plates.is_empty()
            && self.daylights.is_empty()
    }

    /// Advances the internal redstone clock when an idle fast-path tick completes without
    /// activating any plates or components.
    #[inline]
    pub fn advance_idle_clock(&mut self) {
        self.clock = self.clock.wrapping_add(1);
    }

    /// Keep tick data with the half of the region that still owns it (`RegionData::split`).
    pub fn split(&mut self, keep: impl Fn(i32, i32) -> bool) -> Self {
        let mut out = Self {
            clock: self.clock,
            ..Self::default()
        };
        let priorities = &mut self.priorities;
        let sequence = &mut self.sequence;
        out.next_sequence = self.next_sequence;
        self.scheduled.retain(|(pos, kind), due| {
            if keep(pos[0], pos[2]) {
                out.scheduled.insert((*pos, *kind), *due);
                if let Some(priority) = priorities.remove(&(*pos, *kind)) {
                    out.priorities.insert((*pos, *kind), priority);
                }
                if let Some(order) = sequence.remove(&(*pos, *kind)) {
                    out.sequence.insert((*pos, *kind), order);
                }
                false
            } else {
                true
            }
        });
        self.wires.retain(|pos| {
            if keep(pos[0], pos[2]) {
                out.wires.insert(*pos);
                false
            } else {
                true
            }
        });
        self.plate_due.retain(|pos, due| {
            if keep(pos[0], pos[2]) {
                out.plate_due.insert(*pos, *due);
                false
            } else {
                true
            }
        });
        self.plates.retain(|pos| {
            if keep(pos[0], pos[2]) {
                out.plates.insert(*pos);
                false
            } else {
                true
            }
        });
        self.daylights.retain(|pos| {
            if keep(pos[0], pos[2]) {
                out.daylights.insert(*pos);
                false
            } else {
                true
            }
        });
        self.analog.retain(|pos, power| {
            if keep(pos[0], pos[2]) {
                out.analog.insert(*pos, *power);
                false
            } else {
                true
            }
        });
        self.chests.retain(|pos| {
            if keep(pos[0], pos[2]) {
                out.chests.insert(*pos);
                false
            } else {
                true
            }
        });
        self.toggles.retain(|pos, recent| {
            if keep(pos[0], pos[2]) {
                out.toggles.insert(*pos, std::mem::take(recent));
                false
            } else {
                true
            }
        });
        self.dirty.retain(|pos| {
            if keep(pos[0], pos[2]) {
                out.dirty.push_back(*pos);
                false
            } else {
                true
            }
        });
        self.pistons.retain(|pos| {
            if keep(pos[0], pos[2]) {
                self.told_pistons.remove(pos);
                out.told_pistons.insert(*pos);
                out.pistons.push(*pos);
                false
            } else {
                true
            }
        });
        self.rebuild_queue();
        out.rebuild_queue();
        out
    }

    /// Merges another region's redstone work. Scheduled ticks and torch-toggle timestamps are
    /// absolute in the source region's clock, so both are re-based on this region's clock.
    pub fn merge(&mut self, other: Self) {
        self.priorities.extend(other.priorities);
        // Merged ticks queue behind the ones already here, keeping their own relative order.
        let mut incoming: Vec<_> = other.scheduled.into_iter().collect();
        incoming.sort_by_key(|(key, _)| other.sequence.get(key).copied().unwrap_or(0));
        for (key, due) in incoming {
            if !self.scheduled.contains_key(&key) {
                self.sequence.insert(key, self.next_sequence);
                self.next_sequence += 1;
            }
            let remaining = due.saturating_sub(other.clock);
            let due = self.clock.saturating_add(remaining);
            self.scheduled
                .entry(key)
                .and_modify(|current| *current = (*current).min(due))
                .or_insert(due);
        }
        self.dirty.extend(other.dirty);
        self.wires.extend(other.wires);
        for pos in other.pistons {
            if self.told_pistons.insert(pos) {
                self.pistons.push(pos);
            }
        }
        self.analog.extend(other.analog);
        self.chests.extend(other.chests);
        self.plates.extend(other.plates);
        self.plate_due.extend(other.plate_due);
        self.daylights.extend(other.daylights);
        self.primed.extend(other.primed);
        self.notes.extend(other.notes);
        self.sounds.extend(other.sounds);
        for (pos, mut toggles) in other.toggles {
            for time in &mut toggles {
                *time = rebase(*time, other.clock, self.clock);
            }
            self.toggles.entry(pos).or_default().append(&mut toggles);
        }
        self.rebuild_queue();
    }
}

/// Who hears of a changed block (`neighborChanged`).
#[derive(Default)]
struct Told {
    /// The six blocks beside it.
    beside: bool,
    /// Every block up to two steps away.
    all: bool,
    /// These blocks and those beside them.
    around: [Option<[i32; 3]>; 4],
    /// The comparators that read it through a block (`updateNeighbourForOutputSignal`).
    output: bool,
    /// The block itself, by way of those beside it.
    itself: bool,
}

impl Told {
    fn of(pos: [i32; 3], now: u16, before: Before, commanded: bool) -> Self {
        let mut told = Self {
            beside: true,
            output: true,
            ..Self::default()
        };
        match before {
            Before::Shape => return Self::default(),
            Before::Same => {
                told.beside = !switches_quietly(now);
                told.sends(pos, now);
            }
            Before::Was(state) if name(state) == name(now) => {
                told.beside = commanded || !switches_quietly(now);
                // `RedstoneTorchBlock.onPlace` and `DiodeBlock.onPlace` ask no questions.
                if matches!(
                    name(now),
                    Some("redstone_torch" | "redstone_wall_torch" | "repeater" | "comparator")
                ) {
                    told.sends(pos, now);
                }
            }
            Before::Was(state) => {
                told.leaves(pos, state);
                told.arrives(pos, now);
            }
            Before::Fell(state) => {
                told.leaves(pos, state);
                told.all |= matches!(name(state), Some("repeater" | "comparator"));
            }
            // Whatever sent power from here is gone; what was put here instead of air did not.
            Before::Unknown => {
                told.sends(pos, now);
                told.all |= now == 0 || class::has(now, class::LIQUID);
            }
        }
        told
    }

    fn around(&mut self, pos: [i32; 3], toward: Option<Direction>) {
        if let Some(toward) = toward
            && let Some(free) = self.around.iter_mut().find(|at| at.is_none())
        {
            *free = Some(offset(pos, toward));
        }
    }

    /// The notices of a component that switched.
    fn sends(&mut self, pos: [i32; 3], state: u16) {
        self.all |= is_wire(state);
        if !class::has(state, class::SOURCE) {
            return;
        }
        let Some(name) = name(state) else {
            return;
        };
        match name {
            "redstone_torch" | "redstone_wall_torch" => self.all = true,
            "repeater" | "comparator" | "observer" | "tripwire_hook" => {
                self.around(pos, facing(state).map(Direction::opposite));
            }
            "detector_rail"
            | "lectern"
            | "trapped_chest"
            | "sculk_sensor"
            | "calibrated_sculk_sensor" => self.around(pos, Some(Direction::Down)),
            "lever" => self.around(pos, support(state)),
            _ if name.ends_with("_pressure_plate") => self.around(pos, Some(Direction::Down)),
            _ if name.ends_with("_button") => self.around(pos, support(state)),
            _ if name.ends_with("lightning_rod") => {
                self.around(pos, facing(state).map(Direction::opposite));
            }
            _ => {}
        }
    }

    /// `BlockBehaviour.onPlace`.
    fn arrives(&mut self, pos: [i32; 3], state: u16) {
        match name(state) {
            Some("redstone_wire") => {
                self.around(pos, Some(Direction::Up));
                self.around(pos, Some(Direction::Down));
                self.itself = true;
            }
            Some("redstone_torch" | "redstone_wall_torch" | "repeater" | "comparator") => {
                self.sends(pos, state);
            }
            _ => {}
        }
    }

    /// `BlockBehaviour.affectNeighborsAfterRemoval`.
    fn leaves(&mut self, pos: [i32; 3], state: u16) {
        let Some(name) = name(state) else {
            return;
        };
        if name.ends_with("rail") {
            if property(state, "shape").is_some_and(|shape| shape.starts_with("ascending")) {
                self.around(pos, Some(Direction::Up));
            }
            if name != "rail" {
                self.around(pos, Some(Direction::Down));
            }
            self.itself = true;
            return;
        }
        match name {
            "redstone_wire" | "redstone_torch" | "redstone_wall_torch" => {
                self.all = true;
                self.itself = true;
            }
            "repeater" | "comparator" => self.sends(pos, state),
            "trapped_chest" => {}
            // Only what sent power is missed.
            _ if !class::has(state, class::SOURCE) => {}
            _ if property_bool(state, "powered")
                || property_u8(state, "power").is_some_and(|power| power > 0)
                || property(state, "sculk_sensor_phase") == Some("active") =>
            {
                self.sends(pos, state);
                self.itself = !matches!(name, "observer" | "tripwire_hook");
            }
            _ => {}
        }
    }

    fn reaches(&self, other: [i32; 3]) -> bool {
        self.all
            || self
                .around
                .iter()
                .flatten()
                .any(|at| (0..3).map(|i| (at[i] - other[i]).abs()).sum::<i32>() <= 1)
    }
}

/// The cells that hear that `state` is gone from `pos`, before those beside it do, in order.
pub(super) fn told_of_leaving(pos: [i32; 3], state: u16) -> Vec<[i32; 3]> {
    let mut told = Told::default();
    if class::has(state, class::SOURCE | class::NEEDS_FLOOR) {
        told.leaves(pos, state);
    }
    let all = Direction::ALL
        .into_iter()
        .filter(|_| told.all)
        .map(|side| offset(pos, side));
    (told.around.into_iter().flatten().chain(all))
        .flat_map(|at| UPDATE_ORDER.map(|side| offset(at, side)))
        .collect()
}

/// Whether a block does anything when a fluid beside it changes.
pub(super) fn minds_fluids(state: u16) -> bool {
    static TABLE: std::sync::LazyLock<Box<[bool]>> = std::sync::LazyLock::new(|| {
        (0..blocks::STATE_COUNT)
            .map(|id| {
                let state = id as u16;
                let Some(name) = name(state) else {
                    return false;
                };
                holder(state).is_some()
                    || class::has(
                        state,
                        class::WIRE | class::REACTS | class::PISTON | class::NEEDS_FLOOR,
                    )
                    || matches!(
                        name,
                        "observer" | "dispenser" | "dropper" | "crafter" | "sponge"
                    )
                    || name.ends_with("_concrete_powder")
                    || name.contains("coral")
            })
            .collect()
    });
    TABLE.get(usize::from(state)).copied().unwrap_or(false)
}

/// The components that switch without `Block.UPDATE_NEIGHBORS`; diodes and observers tell those in
/// front of them.
fn switches_quietly(state: u16) -> bool {
    name(state).is_some_and(|name| {
        matches!(
            name,
            "repeater"
                | "comparator"
                | "observer"
                | "redstone_lamp"
                | "hopper"
                | "redstone_wire"
                | "dispenser"
                | "dropper"
                | "crafter"
        ) || name.ends_with("_trapdoor")
            || name.ends_with("_fence_gate")
            || name.ends_with("_door")
    })
}

/// The cells two steps away, in the order in which `updateNeighborsAt` of the six blocks beside a
/// block reaches them.
static RING: std::sync::LazyLock<Vec<[i32; 3]>> = std::sync::LazyLock::new(|| {
    let mut ring = Vec::new();
    for first in Direction::ALL {
        for second in UPDATE_ORDER {
            let at = offset(offset([0; 3], first), second);
            if at != [0; 3] && !ring.contains(&at) {
                ring.push(at);
            }
        }
    }
    ring
});

fn is_piston(state: u16) -> bool {
    class::has(state, class::PISTON)
}

/// The side on which a block that hangs on another one or stands on it asks for it.
fn holder(state: u16) -> Option<Direction> {
    super::neighbors::holder(state)
}

/// The side a lever or button hangs on.
fn support(state: u16) -> Option<Direction> {
    match property(state, "face") {
        Some("floor") => Some(Direction::Down),
        Some("ceiling") => Some(Direction::Up),
        _ => facing(state).map(Direction::opposite),
    }
}

/// Moves an absolute clock value from one region timeline to another, never below zero.
fn rebase(time: u64, from: u64, to: u64) -> u64 {
    if to >= from {
        time.saturating_add(to - from)
    } else {
        time.saturating_sub(from - to)
    }
}

/// `RepeaterBlock.isLocked`: a powered diode on either side points into the repeater at `pos`.
fn is_locked(
    world: &impl RedstoneWorld,
    pos: [i32; 3],
    facing: Direction,
    analog: &FxMap<[i32; 3], u8>,
) -> bool {
    Probe::new(world, analog).side_input(pos, facing, true) > 0
}

/// `PoweredRailBlock.updateState`: a signal at the rail or, along the track, at a powered rail
/// of the same axis up to eight rails away in either direction.
fn rail_powered(
    world: &impl RedstoneWorld,
    pos: [i32; 3],
    state: u16,
    analog: &FxMap<[i32; 3], u8>,
) -> bool {
    input_power(world, pos, analog) > 0
        || rail_chain(world, pos, state, true, 0, analog)
        || rail_chain(world, pos, state, false, 0, analog)
}

/// `PoweredRailBlock.findPoweredRailSignal`.
#[allow(clippy::needless_late_init)]
fn rail_chain(
    world: &impl RedstoneWorld,
    pos: [i32; 3],
    state: u16,
    forward: bool,
    depth: i32,
    analog: &FxMap<[i32; 3], u8>,
) -> bool {
    if depth >= 8 {
        return false;
    }
    let [mut x, mut y, z] = pos;
    let mut z = z;
    let mut check = true;
    let axis_east_west;
    match property(state, "shape") {
        Some("north_south") => {
            z += if forward { 1 } else { -1 };
            axis_east_west = false;
        }
        Some("east_west") => {
            x += if forward { -1 } else { 1 };
            axis_east_west = true;
        }
        Some("ascending_east") => {
            if forward {
                x -= 1;
            } else {
                x += 1;
                y += 1;
                check = false;
            }
            axis_east_west = true;
        }
        Some("ascending_west") => {
            if forward {
                x -= 1;
                y += 1;
                check = false;
            } else {
                x += 1;
            }
            axis_east_west = true;
        }
        Some("ascending_north") => {
            if forward {
                z += 1;
            } else {
                z -= 1;
                y += 1;
                check = false;
            }
            axis_east_west = false;
        }
        Some("ascending_south") => {
            if forward {
                z += 1;
                y += 1;
                check = false;
            } else {
                z -= 1;
            }
            axis_east_west = false;
        }
        _ => return false,
    }
    rail_same_with_power(
        world,
        name(state),
        [x, y, z],
        forward,
        depth,
        axis_east_west,
        analog,
    ) || (check
        && rail_same_with_power(
            world,
            name(state),
            [x, y - 1, z],
            forward,
            depth,
            axis_east_west,
            analog,
        ))
}

/// `PoweredRailBlock.isSameRailWithPower`.
fn rail_same_with_power(
    world: &impl RedstoneWorld,
    kind: Option<&str>,
    pos: [i32; 3],
    forward: bool,
    depth: i32,
    axis_east_west: bool,
    analog: &FxMap<[i32; 3], u8>,
) -> bool {
    let Some(state) = world.signal_block(pos) else {
        return false;
    };
    if name(state) != kind {
        return false;
    }
    let crosses = match property(state, "shape") {
        Some("north_south" | "ascending_north" | "ascending_south") => axis_east_west,
        Some("east_west" | "ascending_east" | "ascending_west") => !axis_east_west,
        _ => true,
    };
    if crosses || !property_bool(state, "powered") {
        return false;
    }
    input_power(world, pos, analog) > 0 || rail_chain(world, pos, state, forward, depth + 1, analog)
}

/// `RedstoneTorchBlock.hasNeighborSignal`: the block the torch hangs on is powered from any
/// side but the torch's own.
fn torch_input(
    world: &impl RedstoneWorld,
    pos: [i32; 3],
    state: u16,
    analog: &FxMap<[i32; 3], u8>,
) -> bool {
    let attach = match name(state) {
        Some("redstone_wall_torch") => facing(state)
            .map(Direction::opposite)
            .unwrap_or(Direction::Down),
        _ => Direction::Down,
    };
    Probe::new(world, analog).signal(offset(pos, attach), attach) > 0
}

#[cfg(test)]
mod orders;
#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    pub(super) struct Grid {
        blocks: HashMap<[i32; 3], u16>,
        brightness: u8,
        frozen: bool,
    }

    impl Grid {
        pub(super) fn new() -> Self {
            Self {
                blocks: HashMap::new(),
                brightness: 15,
                frozen: false,
            }
        }

        pub(super) fn add(&mut self, pos: [i32; 3], state: u16) {
            self.blocks.insert(pos, state);
        }

        pub(super) fn state(&self, pos: [i32; 3]) -> u16 {
            self.block(pos).unwrap()
        }

        /// What stands on something in the real world stands on glass here, unless the test
        /// says what is below it.
        fn state_or_floor(&self, pos: [i32; 3]) -> u16 {
            let above = offset(pos, Direction::Up);
            let stands = |state: &u16| class::has(*state, class::NEEDS_FLOOR);
            match self.blocks.get(&pos) {
                Some(state) => *state,
                None if self.blocks.get(&above).is_some_and(stands) => {
                    // Glass holds them up and carries no power.
                    blocks::default_state("glass").expect("vanilla glass")
                }
                None => air(),
            }
        }
    }

    impl RedstoneWorld for Grid {
        fn block(&self, pos: [i32; 3]) -> Option<u16> {
            Some(self.state_or_floor(pos))
        }

        fn set_block(&mut self, pos: [i32; 3], state: u16) {
            self.blocks.insert(pos, state);
        }

        fn daylight(&self, _pos: [i32; 3], inverted: bool) -> u8 {
            if inverted {
                15 - self.brightness
            } else {
                self.brightness
            }
        }

        fn ticking(&self, _pos: [i32; 3]) -> bool {
            !self.frozen
        }
    }

    fn air() -> u16 {
        blocks::default_state("air").expect("vanilla air")
    }

    /// `RedStoneWireBlock.calculateTargetStrength` written out as vanilla has it and applied to
    /// every wire until nothing changes: the reference for [`wire_network`].
    fn vanilla_powers(grid: &Grid, wires: &[[i32; 3]]) -> FxMap<[i32; 3], u8> {
        let analog = FxMap::default();
        let probe = Probe {
            world: grid,
            analog: &analog,
            wires: false,
        };
        let conductor = |at| grid.signal_block(at).is_some_and(is_conductor);
        let mut powers: FxMap<[i32; 3], u8> = wires.iter().map(|&pos| (pos, 0)).collect();
        loop {
            let mut settled = true;
            for &pos in wires {
                let wire = |at: [i32; 3]| powers.get(&at).copied().unwrap_or(0);
                let mut incoming = 0;
                for direction in HORIZONTAL {
                    let neighbour = offset(pos, direction);
                    incoming = incoming.max(wire(neighbour));
                    if conductor(neighbour) {
                        if !conductor(offset(pos, Direction::Up)) {
                            incoming = incoming.max(wire(offset(neighbour, Direction::Up)));
                        }
                    } else {
                        incoming = incoming.max(wire(offset(neighbour, Direction::Down)));
                    }
                }
                let power = probe.neighbor_signal(pos).max(incoming.saturating_sub(1));
                settled &= powers.insert(pos, power) == Some(power);
            }
            if settled {
                return powers;
            }
        }
    }

    /// A box of random wires, steps, slabs of glass and sources.
    fn random_grid(rng: &mut ferrite_entity::Rng, size: i32) -> Grid {
        let mut palette = vec![air(), air()];
        for (block, times) in [
            ("stone", 4),
            ("glass", 2),
            ("redstone_wire", 9),
            ("redstone_block", 1),
            ("redstone_lamp", 1),
            ("hopper", 1),
        ] {
            let state = blocks::default_state(block).unwrap();
            palette.extend(std::iter::repeat_n(state, times));
        }
        let torch = blocks::default_state("redstone_torch").unwrap();
        palette.push(torch);
        palette.push(with_properties(torch, &[("lit", "false")]).unwrap());
        for facing in ["north", "east", "south", "west"] {
            for block in ["repeater", "observer", "lever"] {
                let state = blocks::default_state(block).unwrap();
                let changes = [("facing", facing), ("powered", "true")];
                palette.push(with_properties(state, &changes).unwrap());
            }
        }
        let mut grid = Grid::new();
        for x in 0..size {
            for y in 0..3 {
                for z in 0..size {
                    let state = palette[(rng.next_f32() * palette.len() as f32) as usize];
                    grid.add([x, y, z], state);
                }
            }
        }
        grid
    }

    #[test]
    fn a_wire_network_matches_the_vanilla_computation() {
        let mut rng = ferrite_entity::Rng::new(263);
        let analog = FxMap::default();
        let (mut joined, mut one_way) = (0, 0);
        for _ in 0..150 {
            let grid = random_grid(&mut rng, 7);
            let wires: Vec<_> = (0..7 * 7 * 3)
                .map(|i| [i % 7, i / 49, i / 7 % 7])
                .filter(|&pos| grid.block(pos).is_some_and(is_wire))
                .collect();
            let powers = vanilla_powers(&grid, &wires);
            for &start in &wires {
                let network = wire_network(&grid, start, &analog);
                assert!(network.closed);
                for (wire, power) in network.wires.iter().zip(&network.powers) {
                    assert_eq!(powers[wire], *power, "{wire:?} from {start:?}");
                }
                joined += usize::from(network.wires.len() > 1);
                // The promise that lets the other members skip their own walk.
                let members: FxSet<_> = network.wires.iter().copied().collect();
                for &other in &network.wires {
                    let again = wire_network(&grid, other, &analog).wires;
                    assert_eq!(again.into_iter().collect::<FxSet<_>>(), members);
                }
                let mut links = Vec::new();
                wire_links(&grid, start, &mut links);
                one_way += links.iter().filter(|link| link.feeds != link.fed).count();
            }
        }
        assert!(joined > 100 && one_way > 100, "{joined} {one_way}");
    }

    #[test]
    fn power_climbs_onto_a_wire_on_glass_but_not_back_down() {
        // A lit lever next to `[0, 64, 0]`; the raised wire sits on glass.
        let staircase = |lever_at: [i32; 3]| {
            let mut grid = Grid::new();
            grid.add([0, 63, 0], make("stone", &[]));
            grid.add([0, 64, 0], wire());
            grid.add([1, 64, 0], make("glass", &[]));
            grid.add([1, 65, 0], wire());
            let mut redstone = Redstone::default();
            grid.add(lever_at, use_block(lever()).unwrap());
            redstone.blocks_changed(&mut grid, &[lever_at]);
            tick(&mut redstone, &mut grid, 2);
            let power = |grid: &Grid, pos| property_u8(grid.state(pos), "power").unwrap();
            let on = [power(&grid, [0, 64, 0]), power(&grid, [1, 65, 0])];
            let shape = property(grid.state([0, 64, 0]), "east");
            assert_eq!(shape, Some("up"), "the lower wire climbs the glass");
            grid.add(lever_at, lever());
            redstone.blocks_changed(&mut grid, &[lever_at]);
            tick(&mut redstone, &mut grid, 2);
            let off = [power(&grid, [0, 64, 0]), power(&grid, [1, 65, 0])];
            assert_eq!(off, [0, 0], "both go dark with the lever");
            on
        };
        assert_eq!(staircase([-1, 64, 0]), [15, 14], "up");
        assert_eq!(staircase([2, 65, 0]), [0, 15], "not down");
    }

    #[test]
    fn wire_states_match_their_properties() {
        for state in (0..blocks::STATE_COUNT as u16).filter(|&s| is_wire(s)) {
            let (power, sides) = WireStates::get().decode(state).unwrap();
            let mut changes = vec![("power", POWER[usize::from(power)])];
            for (direction, side) in HORIZONTAL.into_iter().zip(sides) {
                changes.push((connection_key(direction), SIDES[usize::from(side)]));
            }
            let wire = blocks::default_state("redstone_wire").unwrap();
            assert_eq!(with_properties(wire, &changes), Some(state));
            assert_eq!(
                WireStates::get().encoded[WireStates::index(power, sides)],
                state
            );
        }
    }

    #[test]
    fn one_network_is_computed_once_per_tick() {
        let stone = blocks::default_state("stone").unwrap();
        let wire = blocks::default_state("redstone_wire").unwrap();
        let mut grid = Grid::new();
        let all: Vec<_> = (0..64).map(|i| [i % 8, 1, i / 8]).collect();
        for &[x, y, z] in &all {
            grid.add([x, y - 1, z], stone);
            grid.add([x, y, z], wire);
        }
        let mut redstone = Redstone::default();
        redstone.blocks_changed(&mut grid, &all);
        assert_eq!(redstone.wires.len(), all.len());
        redstone.update_wires(&mut grid);
        assert!(redstone.wires.is_empty());
        // The walk of one wire settles all of them: nothing is left to rewrite.
        let network = wire_network(&grid, [0, 1, 0], &redstone.analog);
        assert!(network.closed);
        for (&pos, &power) in network.wires.iter().zip(&network.powers) {
            let state = grid.state(pos);
            assert_eq!(with_wire_shape(state, power, &grid, pos), Some(state));
        }
    }

    #[test]
    fn piston_power_checks_quasi_connectivity_and_ignores_its_front() {
        let mut grid = Grid::new();
        let pos = [0, 64, 0];
        grid.add([1, 64, 0], make("redstone_block", &[]));
        let redstone = Redstone::default();
        let powered = |grid: &Grid| {
            super::super::piston::powered(pos, Direction::East, |at, side| {
                power_from(grid, at, side, &redstone.analog) > 0
            })
        };
        assert!(!powered(&grid));
        grid.add([1, 64, 0], air());
        grid.add([1, 65, 0], make("redstone_block", &[]));
        assert!(powered(&grid));
    }

    /// The grid as pistons see it.
    struct Pistons(Grid);
    impl RedstoneWorld for Pistons {
        fn block(&self, pos: [i32; 3]) -> Option<u16> {
            self.0.block(pos)
        }
        fn set_block(&mut self, pos: [i32; 3], state: u16) {
            self.0.set_block(pos, state);
        }
        fn daylight(&self, pos: [i32; 3], inverted: bool) -> u8 {
            self.0.daylight(pos, inverted)
        }
        fn ticking(&self, pos: [i32; 3]) -> bool {
            self.0.ticking(pos)
        }
    }
    impl super::super::piston::PistonWorld for Pistons {
        fn block(&self, pos: [i32; 3]) -> Option<u16> {
            self.0.block(pos)
        }
        fn has_block_entity(&self, _: [i32; 3]) -> bool {
            false
        }
    }

    #[test]
    fn changed_power_source_schedules_a_nearby_piston() {
        let mut grid = Grid::new();
        let pos = [0, 64, 0];
        grid.add(
            pos,
            make("piston", &[("facing", "east"), ("extended", "false")]),
        );
        grid.add([-1, 64, 0], make("redstone_block", &[]));
        let mut redstone = Redstone::default();
        redstone.blocks_changed(&mut grid, &[[-1, 64, 0]]);
        redstone.tick(&mut grid, &[]);
        let event = |kind| super::super::piston::Event { pos, kind };
        assert_eq!(
            redstone.take_piston_events(&Pistons(grid), |_| None),
            [event(super::super::piston::EventKind::Extend)]
        );
        assert!(!redstone.has_told_pistons());
    }

    /// A region owning one side of the x=15/16 boundary. `signal_block` sees the other side.
    struct Edge {
        owns_left: bool,
        blocks: HashMap<[i32; 3], u16>,
        wakes: Vec<Wake>,
    }

    impl Edge {
        fn new(owns_left: bool) -> Self {
            Self {
                owns_left,
                blocks: HashMap::new(),
                wakes: Vec::new(),
            }
        }

        fn state(&self, pos: [i32; 3]) -> u16 {
            self.blocks.get(&pos).copied().unwrap_or_else(air)
        }
    }

    impl RedstoneWorld for Edge {
        fn block(&self, pos: [i32; 3]) -> Option<u16> {
            ((pos[0] <= 15) == self.owns_left).then(|| self.state(pos))
        }

        fn set_block(&mut self, pos: [i32; 3], state: u16) {
            self.blocks.insert(pos, state);
        }

        fn daylight(&self, _pos: [i32; 3], _inverted: bool) -> u8 {
            15
        }

        fn signal_block(&self, pos: [i32; 3]) -> Option<u16> {
            Some(self.state(pos))
        }

        fn wake_redstone(&mut self, wakes: &[Wake]) {
            self.wakes.extend_from_slice(wakes);
        }
    }

    #[test]
    fn an_edge_change_wakes_the_neighbouring_region_once() {
        let mut world = Edge::new(true);
        let mut redstone = Redstone::default();
        redstone.blocks_changed(&mut world, &[[15, 64, 0]]);
        assert_eq!(world.wakes, [([16, 64, 0], [15, 64, 0])]);
        world.wakes.clear();
        // Handling a foreign change must not bounce the wake back to its source.
        redstone.foreign_changed(&mut world, [15, 64, 0], [16, 64, 0]);
        assert!(world.wakes.is_empty());
    }

    #[test]
    fn a_lever_across_the_boundary_lights_a_lamp_on_this_side() {
        let mut world = Edge::new(false);
        world.blocks.insert(
            [15, 64, 0],
            make(
                "lever",
                &[("face", "floor"), ("facing", "east"), ("powered", "true")],
            ),
        );
        world.blocks.insert([16, 64, 0], lamp());
        let mut redstone = Redstone::default();
        redstone.foreign_changed(&mut world, [16, 64, 0], [15, 64, 0]);
        assert_eq!(
            world.state([16, 64, 0]),
            make("redstone_lamp", &[("lit", "true")])
        );
    }

    pub(super) fn make(name: &str, changes: &[(&str, &str)]) -> u16 {
        let full = format!("minecraft:{name}");
        let base = blocks::default_state(&full).unwrap_or_else(|| panic!("vanilla {name}"));
        with_properties(base, changes).unwrap_or_else(|| panic!("properties for {name}"))
    }

    pub(super) fn tick(redstone: &mut Redstone, grid: &mut Grid, ticks: usize) {
        for _ in 0..ticks {
            redstone.tick(grid, &[]);
        }
    }

    fn lever() -> u16 {
        make(
            "lever",
            &[("face", "floor"), ("facing", "north"), ("powered", "false")],
        )
    }

    fn wire() -> u16 {
        make("redstone_wire", &[("power", "0")])
    }

    fn lamp() -> u16 {
        make("redstone_lamp", &[("lit", "false")])
    }

    #[test]
    fn powered_shelves_form_rows_of_up_to_three() {
        let mut grid = Grid::new();
        let mut redstone = Redstone::default();
        let shelf = make("oak_shelf", &[("facing", "north")]);
        let block = make("redstone_block", &[]);
        for x in 0..4 {
            grid.add([x, 64, 0], shelf);
        }
        let mut set = |grid: &mut Grid, x: i32, state: u16| {
            grid.add([x, 65, 0], state);
            redstone.blocks_changed(grid, &[[x, 65, 0]]);
            tick(&mut redstone, grid, 1);
        };
        let parts = |grid: &Grid| -> Vec<&'static str> {
            (0..4)
                .map(|x| property(grid.state([x, 64, 0]), "side_chain").unwrap())
                .collect()
        };
        // Facing north, east is the left side of the front.
        set(&mut grid, 0, block);
        assert_eq!(parts(&grid)[0], "unconnected");
        set(&mut grid, 1, block);
        assert_eq!(parts(&grid)[..2], ["right", "left"]);
        set(&mut grid, 2, block);
        assert_eq!(parts(&grid)[..3], ["right", "center", "left"]);
        set(&mut grid, 3, block);
        assert_eq!(parts(&grid)[3], "unconnected", "a fourth stays alone");
        let read = |at| grid.block(at);
        assert_eq!(
            shelf::row(&read, [0, 64, 0]),
            [[2, 64, 0], [1, 64, 0], [0, 64, 0]]
        );
        assert_eq!(shelf::row(&read, [3, 64, 0]), [[3, 64, 0]]);
        set(&mut grid, 1, air());
        assert_eq!(parts(&grid), ["unconnected"; 4]);
        assert!(!property_bool(grid.state([1, 64, 0]), "powered"));
    }

    #[test]
    fn a_copper_bulb_switches_on_every_rising_signal() {
        let mut grid = Grid::new();
        let mut redstone = Redstone::default();
        grid.add([0, 64, 0], make("copper_bulb", &[]));
        let block = make("redstone_block", &[]);
        for (state, lit, powered) in [
            (block, true, true),
            (air(), true, false),
            (block, false, true),
            (air(), false, false),
        ] {
            grid.add([1, 64, 0], state);
            redstone.blocks_changed(&mut grid, &[[1, 64, 0]]);
            tick(&mut redstone, &mut grid, 1);
            let bulb = grid.state([0, 64, 0]);
            assert_eq!(
                (property_bool(bulb, "lit"), property_bool(bulb, "powered")),
                (lit, powered)
            );
        }
        let sounds: Vec<_> = redstone
            .take_sounds()
            .into_iter()
            .map(|cue| cue.sound)
            .collect();
        assert_eq!(
            sounds,
            [
                "minecraft:block.copper_bulb.turn_on",
                "minecraft:block.copper_bulb.turn_off"
            ]
        );
    }

    #[test]
    fn lever_powers_wire_and_lamp_and_turning_it_off_clears_the_wire() {
        let mut grid = Grid::new();
        let source = lever();
        grid.add([0, 64, 0], source);
        grid.add([1, 64, 0], wire());
        grid.add([2, 64, 0], lamp());
        let mut redstone = Redstone::default();

        let powered = use_block(source).unwrap();
        grid.add([0, 64, 0], powered);
        redstone.blocks_changed(&mut grid, &[[0, 64, 0]]);
        tick(&mut redstone, &mut grid, 1);
        assert_eq!(property(grid.state([1, 64, 0]), "power"), Some("15"));
        assert!(property_bool(grid.state([2, 64, 0]), "lit"));

        let off = use_block(powered).unwrap();
        grid.add([0, 64, 0], off);
        redstone.blocks_changed(&mut grid, &[[0, 64, 0]]);
        tick(&mut redstone, &mut grid, 2);
        assert_eq!(property(grid.state([1, 64, 0]), "power"), Some("0"));
        assert!(
            property_bool(grid.state([2, 64, 0]), "lit"),
            "`RedstoneLampBlock` waits 4 ticks before going dark"
        );
        tick(&mut redstone, &mut grid, 4);
        assert!(!property_bool(grid.state([2, 64, 0]), "lit"));
    }

    #[test]
    fn repeater_waits_delay_times_two_ticks_before_switching() {
        let mut grid = Grid::new();
        let source = lever();
        grid.add([0, 64, 0], source);
        grid.add(
            [1, 64, 0],
            make(
                "repeater",
                &[("facing", "west"), ("delay", "2"), ("powered", "false")],
            ),
        );
        grid.add([2, 64, 0], lamp());
        let mut redstone = Redstone::default();

        grid.add([0, 64, 0], use_block(source).unwrap());
        redstone.blocks_changed(&mut grid, &[[0, 64, 0]]);
        tick(&mut redstone, &mut grid, 3);
        assert!(!property_bool(grid.state([2, 64, 0]), "lit"));
        tick(&mut redstone, &mut grid, 1);
        assert!(property_bool(grid.state([2, 64, 0]), "lit"));
    }

    /// Scheduled redstone ticks in a chunk outside the simulation distance wait for a player; the
    /// repeater finishes its delay as soon as the chunk ticks again.
    #[test]
    fn a_repeater_in_a_frozen_chunk_waits_for_a_player() {
        let mut grid = Grid::new();
        let source = lever();
        grid.add([0, 64, 0], source);
        grid.add(
            [1, 64, 0],
            make(
                "repeater",
                &[("facing", "west"), ("delay", "2"), ("powered", "false")],
            ),
        );
        grid.add([2, 64, 0], lamp());
        let mut redstone = Redstone::default();
        grid.frozen = true;
        grid.add([0, 64, 0], use_block(source).unwrap());
        redstone.blocks_changed(&mut grid, &[[0, 64, 0]]);
        tick(&mut redstone, &mut grid, 40);
        assert!(!property_bool(grid.state([1, 64, 0]), "powered"));
        assert!(!property_bool(grid.state([2, 64, 0]), "lit"));
        grid.frozen = false;
        tick(&mut redstone, &mut grid, 1);
        assert!(property_bool(grid.state([1, 64, 0]), "powered"));
        assert!(property_bool(grid.state([2, 64, 0]), "lit"));
    }

    #[test]
    fn torch_inverts_the_block_it_is_attached_to() {
        let mut grid = Grid::new();
        grid.add([1, 63, 0], make("stone", &[]));
        grid.add([1, 64, 0], make("redstone_torch", &[("lit", "true")]));
        grid.add([2, 64, 0], lamp());
        let source = make(
            "lever",
            &[("face", "wall"), ("facing", "west"), ("powered", "false")],
        );
        grid.add([0, 63, 0], source);
        let mut redstone = Redstone::default();

        redstone.blocks_changed(&mut grid, &[[1, 64, 0]]);
        tick(&mut redstone, &mut grid, 1);
        assert!(property_bool(grid.state([2, 64, 0]), "lit"));

        grid.add([0, 63, 0], use_block(source).unwrap());
        redstone.blocks_changed(&mut grid, &[[0, 63, 0]]);
        tick(&mut redstone, &mut grid, 2);
        assert!(!property_bool(grid.state([1, 64, 0]), "lit"));
        assert!(
            property_bool(grid.state([2, 64, 0]), "lit"),
            "the lamp keeps shining for its 4-tick delay"
        );
        tick(&mut redstone, &mut grid, 4);
        assert!(!property_bool(grid.state([2, 64, 0]), "lit"));
    }

    #[test]
    fn comparator_compares_subtracts_and_reports_analog_strength() {
        let mut grid = Grid::new();
        grid.add([0, 64, 0], make("target", &[("power", "10")]));
        grid.add(
            [1, 64, 0],
            make(
                "comparator",
                &[
                    ("facing", "west"),
                    ("mode", "compare"),
                    ("powered", "false"),
                ],
            ),
        );
        grid.add([2, 64, 0], wire());
        grid.add([3, 64, 0], lamp());
        let mut redstone = Redstone::default();

        redstone.blocks_changed(&mut grid, &[[1, 64, 0]]);
        tick(&mut redstone, &mut grid, 2);
        assert_eq!(property(grid.state([2, 64, 0]), "power"), Some("10"));
        assert!(property_bool(grid.state([3, 64, 0]), "lit"));

        let subtract = with_properties(grid.state([1, 64, 0]), &[("mode", "subtract")]).unwrap();
        grid.add([1, 64, 0], subtract);
        redstone.blocks_changed(&mut grid, &[[1, 64, 0]]);
        tick(&mut redstone, &mut grid, 2);
        assert_eq!(
            property(grid.state([2, 64, 0]), "power"),
            Some("10"),
            "subtracting a missing side input leaves the input"
        );

        // A powered repeater pointing into the side is a 15 side input.
        grid.add([1, 64, 2], make("target", &[("power", "15")]));
        grid.add(
            [1, 64, 1],
            make(
                "repeater",
                &[("facing", "south"), ("delay", "1"), ("powered", "true")],
            ),
        );
        let compare = with_properties(grid.state([1, 64, 0]), &[("mode", "compare")]).unwrap();
        grid.add([1, 64, 0], compare);
        redstone.blocks_changed(&mut grid, &[[1, 64, 1], [1, 64, 0]]);
        tick(&mut redstone, &mut grid, 2);
        assert_eq!(property(grid.state([2, 64, 0]), "power"), Some("0"));
        tick(&mut redstone, &mut grid, 4);
        assert!(!property_bool(grid.state([3, 64, 0]), "lit"));
    }

    #[test]
    fn comparator_output_subtracts_a_wire_side_input_and_reads_what_it_faces() {
        let mut grid = Grid::new();
        let comparator = |mode: &str| {
            make(
                "comparator",
                &[("facing", "west"), ("mode", mode), ("powered", "false")],
            )
        };
        grid.add([1, 64, 0], comparator("subtract"));
        grid.add([0, 64, 0], make("target", &[("power", "10")]));
        grid.add([1, 64, 1], make("redstone_wire", &[("power", "4")]));
        let analog = FxMap::default();
        let output = |grid: &Grid, mode: &str| {
            Probe::new(grid, &analog).comparator_output([1, 64, 0], comparator(mode))
        };
        assert_eq!(output(&grid, "subtract"), 6, "10 - 4");
        assert_eq!(output(&grid, "compare"), 10, "10 >= 4 keeps the input");
        grid.add([1, 64, 1], make("redstone_wire", &[("power", "12")]));
        assert_eq!(
            output(&grid, "compare"),
            0,
            "a side input above the input silences it"
        );
        // Behind a conductor the comparator reads the container two blocks away.
        grid.add([1, 64, 1], air());
        grid.add([0, 64, 0], make("stone", &[]));
        grid.add([-1, 64, 0], make("composter", &[("level", "5")]));
        assert_eq!(output(&grid, "compare"), 5);
        // A composter right behind it is read directly.
        grid.add([0, 64, 0], make("composter", &[("level", "3")]));
        assert_eq!(output(&grid, "compare"), 3);
    }

    #[test]
    fn lever_drives_door_gate_rail_note_block_and_tnt() {
        let mut grid = Grid::new();
        let lever_at = |grid: &mut Grid, x: i32| {
            let state = lever();
            grid.add([x, 64, 0], state);
            grid.add([x, 64, 0], use_block(state).unwrap());
        };
        lever_at(&mut grid, 0);
        grid.add(
            [1, 64, 0],
            make(
                "oak_door",
                &[
                    ("half", "lower"),
                    ("facing", "north"),
                    ("open", "false"),
                    ("powered", "false"),
                ],
            ),
        );
        grid.add(
            [1, 65, 0],
            make(
                "oak_door",
                &[
                    ("half", "upper"),
                    ("facing", "north"),
                    ("open", "false"),
                    ("powered", "false"),
                ],
            ),
        );
        lever_at(&mut grid, 2);
        grid.add(
            [3, 64, 0],
            make(
                "oak_fence_gate",
                &[("facing", "north"), ("open", "false"), ("powered", "false")],
            ),
        );
        lever_at(&mut grid, 4);
        grid.add([5, 64, 0], make("powered_rail", &[("powered", "false")]));
        lever_at(&mut grid, 6);
        grid.add([7, 64, 0], make("tnt", &[]));
        lever_at(&mut grid, 8);
        grid.add(
            [9, 64, 0],
            make("note_block", &[("note", "0"), ("powered", "false")]),
        );
        lever_at(&mut grid, 10);
        grid.add(
            [11, 64, 0],
            make(
                "oak_trapdoor",
                &[
                    ("facing", "north"),
                    ("half", "bottom"),
                    ("open", "false"),
                    ("powered", "false"),
                ],
            ),
        );
        let mut redstone = Redstone::default();
        redstone.blocks_changed(
            &mut grid,
            &[
                [0, 64, 0],
                [2, 64, 0],
                [4, 64, 0],
                [6, 64, 0],
                [8, 64, 0],
                [10, 64, 0],
            ],
        );
        tick(&mut redstone, &mut grid, 1);

        assert!(property_bool(grid.state([1, 64, 0]), "open"));
        assert!(property_bool(grid.state([1, 65, 0]), "open"));
        assert!(property_bool(grid.state([3, 64, 0]), "open"));
        assert!(property_bool(grid.state([5, 64, 0]), "powered"));
        assert_eq!(name(grid.state([7, 64, 0])), Some("air"));
        assert_eq!(
            redstone.take_primed(),
            vec![([7, 64, 0], ferrite_entity::tnt::FUSE)]
        );
        assert_eq!(
            property(grid.state([9, 64, 0]), "note"),
            Some("0"),
            "`NoteBlock.neighborChanged` plays the note without changing it"
        );
        assert!(property_bool(grid.state([9, 64, 0]), "powered"));
        assert!(property_bool(grid.state([11, 64, 0]), "open"));
        assert!(
            redstone
                .take_sounds()
                .iter()
                .any(|cue| cue.pos == [11, 64, 0] && cue.sound.ends_with(".open")),
            "the powered door is heard"
        );
        let notes = redstone.take_notes();
        assert_eq!(
            notes.len(),
            1,
            "only the rising signal plays the note block"
        );
        assert_eq!(notes[0].0, [9, 64, 0]);
        assert_eq!(property(notes[0].1, "note"), Some("0"));
        assert!(property_bool(notes[0].1, "powered"));
    }

    #[test]
    fn note_block_plays_only_when_the_signal_rises() {
        let mut grid = Grid::new();
        grid.add([0, 64, 0], lever());
        grid.add(
            [1, 64, 0],
            make("note_block", &[("note", "7"), ("powered", "false")]),
        );
        let mut redstone = Redstone::default();
        redstone.blocks_changed(&mut grid, &[[0, 64, 0]]);
        tick(&mut redstone, &mut grid, 1);
        assert!(
            redstone.take_notes().is_empty(),
            "an unpowered note block stays silent"
        );

        let on = use_block(grid.state([0, 64, 0])).unwrap();
        grid.add([0, 64, 0], on);
        redstone.blocks_changed(&mut grid, &[[0, 64, 0]]);
        tick(&mut redstone, &mut grid, 1);
        let notes = redstone.take_notes();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].0, [1, 64, 0]);
        assert_eq!(property(notes[0].1, "note"), Some("7"));
        assert!(property_bool(notes[0].1, "powered"));

        // A neighbour change while the signal stays on does not replay the note.
        redstone.blocks_changed(&mut grid, &[[1, 64, 0]]);
        tick(&mut redstone, &mut grid, 1);
        assert!(redstone.take_notes().is_empty());

        // Switching off is silent; switching on again plays once more.
        let off = use_block(grid.state([0, 64, 0])).unwrap();
        grid.add([0, 64, 0], off);
        redstone.blocks_changed(&mut grid, &[[0, 64, 0]]);
        tick(&mut redstone, &mut grid, 1);
        assert!(redstone.take_notes().is_empty());
        let on = use_block(grid.state([0, 64, 0])).unwrap();
        grid.add([0, 64, 0], on);
        redstone.blocks_changed(&mut grid, &[[0, 64, 0]]);
        tick(&mut redstone, &mut grid, 1);
        assert_eq!(redstone.take_notes().len(), 1);
    }

    #[test]
    fn note_block_pitch_follows_the_note_and_covered_instruments_are_silent() {
        assert_eq!(
            note_block_play(NoteBlockInstrument::Harp, 12, true),
            Some(("minecraft:block.note_block.harp", 1.0))
        );
        let (sound, pitch) = note_block_play(NoteBlockInstrument::Bell, 24, true).unwrap();
        assert_eq!(sound, "minecraft:block.note_block.bell");
        assert!((pitch - 2.0).abs() < 1e-6, "24 is two octaves up: {pitch}");
        assert_eq!(
            note_block_play(NoteBlockInstrument::Harp, 0, true).map(|(_, pitch)| pitch),
            Some(0.5),
            "note 0 is an octave down"
        );
        assert!(
            note_block_play(NoteBlockInstrument::Harp, 12, false).is_none(),
            "a base-block instrument under a cover is silent"
        );
        assert_eq!(
            note_block_play(NoteBlockInstrument::Zombie, 24, false),
            Some(("minecraft:block.note_block.imitate.zombie", 1.0)),
            "a mob head plays under a cover and is not tuned"
        );
        assert!(note_block_play(NoteBlockInstrument::CustomHead, 0, true).is_none());
        assert_eq!(
            cycle_note(make("note_block", &[("note", "24"), ("powered", "false")]))
                .and_then(|state| property(state, "note")),
            Some("0"),
            "the note wraps back to zero"
        );
    }

    #[test]
    fn a_custom_head_sounds_only_with_a_note_block_sound() {
        let mut head = ferrite_nbt::Compound::new();
        assert_eq!(skull_note_sound(&head), None, "a plain head is silent");
        head.insert(
            "note_block_sound".to_owned(),
            ferrite_nbt::Tag::String(String::new()),
        );
        assert_eq!(skull_note_sound(&head), None, "an empty sound is silent");
        head.insert(
            "note_block_sound".to_owned(),
            ferrite_nbt::Tag::String("minecraft:entity.cow.ambient".to_owned()),
        );
        assert_eq!(
            skull_note_sound(&head).as_deref(),
            Some("minecraft:entity.cow.ambient")
        );
    }

    #[test]
    fn a_note_block_takes_its_instrument_from_its_vertical_neighbours() {
        let note = make(
            "note_block",
            &[("note", "3"), ("powered", "false"), ("instrument", "harp")],
        );
        let air = make("air", &[]);
        let instrument = |above, below| {
            note_block_instrument(note, above, below)
                .and_then(|state| property(state, "instrument"))
        };
        assert_eq!(
            instrument(air, make("stone", &[])),
            Some("basedrum"),
            "stone below makes a basedrum"
        );
        assert_eq!(instrument(air, make("sand", &[])), Some("snare"));
        assert_eq!(
            instrument(make("zombie_head", &[]), make("stone", &[])),
            Some("zombie"),
            "a head above wins over the block below"
        );
        assert_eq!(
            instrument(make("stone", &[]), make("sand", &[])),
            Some("snare"),
            "a base-block instrument above leaves the decision to the block below"
        );
        assert_eq!(
            instrument(air, make("zombie_head", &[])),
            Some("harp"),
            "a base-block instrument below a head resolves to harp"
        );
        assert_eq!(
            instrument(air, make("note_block", &[])),
            Some("bass"),
            "a note block is wooden, so it sounds like bass"
        );
        assert_eq!(
            note_block_instrument(note, air, make("stone", &[]))
                .and_then(|state| property(state, "note")),
            Some("3"),
            "the instrument update keeps the note"
        );
        assert!(
            note_block_instrument(make("stone", &[]), air, air).is_none(),
            "only note blocks carry an instrument"
        );
    }

    #[test]
    fn observer_emits_a_two_tick_pulse_when_the_block_in_front_changes() {
        let mut grid = Grid::new();
        grid.add(
            [1, 64, 0],
            make("observer", &[("facing", "east"), ("powered", "false")]),
        );
        grid.add([2, 64, 0], make("stone", &[]));
        let mut redstone = Redstone::default();

        redstone.blocks_changed(&mut grid, &[[2, 64, 0]]);
        tick(&mut redstone, &mut grid, 1);
        assert!(!property_bool(grid.state([1, 64, 0]), "powered"));
        tick(&mut redstone, &mut grid, 1);
        assert!(property_bool(grid.state([1, 64, 0]), "powered"));
        tick(&mut redstone, &mut grid, 2);
        assert!(!property_bool(grid.state([1, 64, 0]), "powered"));
    }

    #[test]
    fn a_players_box_follows_the_pose() {
        let standing = Occupant::player_in_pose([0.5, 64.0, 0.5], false, false);
        assert_eq!((standing.half, standing.height), (0.3, 1.8));
        assert_eq!(standing, Occupant::player([0.5, 64.0, 0.5]));
        let sneaking = Occupant::player_in_pose([0.5, 64.0, 0.5], false, true);
        assert_eq!(sneaking.height, 1.5);
        let asleep = Occupant::player_in_pose([0.5, 64.0, 0.5], true, true);
        assert_eq!((asleep.half, asleep.height), (0.1, 0.2));
        // A sleeper's narrow box misses a plate its neighbour's full box would press.
        assert!(standing.touches([1, 64, 0]) || !asleep.touches([1, 64, 0]));
        assert!(!asleep.touches([2, 64, 0]));
    }

    #[test]
    fn pressure_plate_tracks_players_and_daylight_detector_tracks_brightness() {
        let mut grid = Grid::new();
        grid.add(
            [0, 64, 0],
            make("stone_pressure_plate", &[("powered", "false")]),
        );
        grid.add(
            [4, 64, 0],
            make(
                "daylight_detector",
                &[("power", "0"), ("inverted", "false")],
            ),
        );
        grid.add(
            [6, 64, 0],
            make("daylight_detector", &[("power", "0"), ("inverted", "true")]),
        );
        grid.brightness = 12;
        let mut redstone = Redstone::default();

        redstone.blocks_changed(&mut grid, &[[0, 64, 0], [4, 64, 0], [6, 64, 0]]);
        redstone.tick(&mut grid, &[[0.5, 64.0, 0.5]]);
        assert!(property_bool(grid.state([0, 64, 0]), "powered"));
        assert_eq!(property(grid.state([4, 64, 0]), "power"), Some("12"));
        assert_eq!(property(grid.state([6, 64, 0]), "power"), Some("3"));

        // A pressed plate looks again only 20 ticks after the last look (`getPressedTime`).
        for _ in 0..19 {
            redstone.tick(&mut grid, &[]);
            assert!(property_bool(grid.state([0, 64, 0]), "powered"));
        }
        redstone.tick(&mut grid, &[]);
        assert!(!property_bool(grid.state([0, 64, 0]), "powered"));
    }

    #[test]
    fn a_detector_rail_feels_only_carts_and_tells_a_comparator_how_full_they_are() {
        let rail = [0, 64, 0];
        let mut grid = Grid::new();
        grid.add(
            rail,
            make(
                "detector_rail",
                &[("powered", "false"), ("shape", "east_west")],
            ),
        );
        let mut redstone = Redstone::default();
        redstone.blocks_changed(&mut grid, &[rail]);
        let mob = Occupant {
            pos: [0.5, 64.0, 0.5],
            half: 0.49,
            height: 0.7,
            living: true,
            cart: None,
            id: None,
        };
        let cart = Occupant {
            living: false,
            cart: Some(7),
            ..mob
        };
        let powered = |grid: &Grid| property_bool(grid.state(rail), "powered");
        redstone.set_occupants(vec![mob]);
        redstone.tick(&mut grid, &[]);
        assert!(!powered(&grid), "a mob is no cart");
        redstone.set_occupants(vec![cart]);
        redstone.tick(&mut grid, &[]);
        assert!(powered(&grid));
        assert_eq!(redstone.analog.get(&rail), Some(&7));
        // It looks again only after 20 ticks.
        redstone.set_occupants(Vec::new());
        for _ in 0..19 {
            redstone.tick(&mut grid, &[]);
        }
        assert!(powered(&grid));
        redstone.tick(&mut grid, &[]);
        assert!(!powered(&grid));
        assert_eq!(redstone.analog.get(&rail), None);
    }

    #[test]
    fn plates_sense_items_by_material_and_weighted_plates_count_entities() {
        let item = Occupant {
            pos: [0.5, 64.0, 0.5],
            half: 0.125,
            height: 0.25,
            living: false,
            cart: None,
            id: None,
        };
        let mut grid = Grid::new();
        grid.add(
            [0, 64, 0],
            make("stone_pressure_plate", &[("powered", "false")]),
        );
        grid.add(
            [2, 64, 0],
            make("oak_pressure_plate", &[("powered", "false")]),
        );
        grid.add(
            [4, 64, 0],
            make("light_weighted_pressure_plate", &[("power", "0")]),
        );
        grid.add(
            [6, 64, 0],
            make("heavy_weighted_pressure_plate", &[("power", "0")]),
        );
        let mut redstone = Redstone::default();
        redstone.blocks_changed(&mut grid, &[[0, 64, 0], [2, 64, 0], [4, 64, 0], [6, 64, 0]]);
        let at = |x: f64| Occupant {
            pos: [x + 0.5, 64.0, 0.5],
            ..item
        };
        redstone.set_occupants(vec![at(0.0), at(2.0), at(4.0), at(4.0), at(6.0), at(6.0)]);
        redstone.tick(&mut grid, &[]);
        assert!(
            !property_bool(grid.state([0, 64, 0]), "powered"),
            "stone ignores items"
        );
        assert!(
            property_bool(grid.state([2, 64, 0]), "powered"),
            "wood senses items"
        );
        assert_eq!(
            property(grid.state([4, 64, 0]), "power"),
            Some("2"),
            "two items on gold: ceil(2 / 15 * 15)"
        );
        assert_eq!(
            property(grid.state([6, 64, 0]), "power"),
            Some("1"),
            "two items on iron: ceil(2 / 150 * 15)"
        );
    }

    #[test]
    fn wire_power_decays_one_per_block() {
        let mut grid = Grid::new();
        let source = lever();
        grid.add([0, 64, 0], source);
        for x in 1..=16 {
            grid.add([x, 64, 0], wire());
        }
        let mut redstone = Redstone::default();

        grid.add([0, 64, 0], use_block(source).unwrap());
        redstone.blocks_changed(&mut grid, &[[0, 64, 0]]);
        tick(&mut redstone, &mut grid, 2);
        for x in 1..=15 {
            assert_eq!(
                property(grid.state([x, 64, 0]), "power"),
                Some(POWER[16 - usize::try_from(x).unwrap()])
            );
        }
        assert_eq!(property(grid.state([16, 64, 0]), "power"), Some("0"));
    }

    #[test]
    fn strong_power_reaches_wire_and_lamp_through_stone() {
        let mut grid = Grid::new();
        let source = make(
            "lever",
            &[("face", "wall"), ("facing", "west"), ("powered", "false")],
        );
        grid.add([0, 64, 0], source);
        grid.add([1, 64, 0], make("stone", &[]));
        grid.add([1, 65, 0], wire());
        grid.add([2, 64, 0], lamp());
        let mut redstone = Redstone::default();

        grid.add([0, 64, 0], use_block(source).unwrap());
        redstone.blocks_changed(&mut grid, &[[0, 64, 0]]);
        tick(&mut redstone, &mut grid, 1);
        assert_eq!(property(grid.state([1, 65, 0]), "power"), Some("15"));
        assert!(property_bool(grid.state([2, 64, 0]), "lit"));
    }

    #[test]
    fn only_start_blocks_emit_a_test_pulse() {
        let mut grid = Grid::new();
        let mut redstone = Redstone::default();
        for mode in ["start", "fail", "accept", "log"] {
            let at = [0, 64, 0];
            grid.add(at, make("test_block", &[("mode", mode)]));
            redstone.test_pulse(&mut grid, at, true);
            assert_eq!(
                redstone.power_at(&grid, [1, 64, 0]),
                if mode == "start" { 15 } else { 0 }
            );
            redstone.test_pulse(&mut grid, at, false);
            assert_eq!(redstone.power_at(&grid, [1, 64, 0]), 0);
        }
    }

    #[test]
    fn redstone_block_powers_an_adjacent_wire() {
        let mut grid = Grid::new();
        grid.add([0, 64, 0], make("redstone_block", &[]));
        grid.add([1, 64, 0], wire());
        let mut redstone = Redstone::default();

        redstone.blocks_changed(&mut grid, &[[1, 64, 0]]);
        tick(&mut redstone, &mut grid, 1);
        assert_eq!(property(grid.state([1, 64, 0]), "power"), Some("15"));
    }

    #[test]
    fn buttons_release_after_their_press_lengths() {
        let mut grid = Grid::new();
        let stone = make(
            "stone_button",
            &[("face", "floor"), ("facing", "north"), ("powered", "false")],
        );
        let wood = make(
            "oak_button",
            &[("face", "floor"), ("facing", "north"), ("powered", "false")],
        );
        grid.add([0, 64, 0], use_block(stone).unwrap());
        grid.add([2, 64, 0], use_block(wood).unwrap());
        let mut redstone = Redstone::default();

        redstone.blocks_changed(&mut grid, &[[0, 64, 0], [2, 64, 0]]);
        tick(&mut redstone, &mut grid, 19);
        assert!(property_bool(grid.state([0, 64, 0]), "powered"));
        tick(&mut redstone, &mut grid, 1);
        assert!(!property_bool(grid.state([0, 64, 0]), "powered"));
        tick(&mut redstone, &mut grid, 9);
        assert!(property_bool(grid.state([2, 64, 0]), "powered"));
        tick(&mut redstone, &mut grid, 1);
        assert!(!property_bool(grid.state([2, 64, 0]), "powered"));
    }

    #[test]
    fn a_powered_repeater_is_a_side_input_to_a_comparator_not_a_lock() {
        let mut grid = Grid::new();
        grid.add([0, 64, 0], make("target", &[("power", "10")]));
        grid.add(
            [1, 64, 0],
            make(
                "comparator",
                &[
                    ("facing", "west"),
                    ("mode", "compare"),
                    ("powered", "false"),
                ],
            ),
        );
        grid.add([2, 64, 0], wire());
        let mut redstone = Redstone::default();

        redstone.blocks_changed(&mut grid, &[[1, 64, 0]]);
        tick(&mut redstone, &mut grid, 2);
        assert_eq!(property(grid.state([2, 64, 0]), "power"), Some("10"));

        // `ComparatorBlock` has no lock: a powered repeater pointing into its side is a 15
        // side input, so compare mode (side > input) outputs nothing.
        grid.add([1, 64, 2], make("target", &[("power", "15")]));
        grid.add(
            [1, 64, 1],
            make(
                "repeater",
                &[("facing", "south"), ("delay", "1"), ("powered", "true")],
            ),
        );
        redstone.blocks_changed(&mut grid, &[[1, 64, 1]]);
        tick(&mut redstone, &mut grid, 2);
        assert_eq!(property(grid.state([2, 64, 0]), "power"), Some("0"));

        // The input is still read while the side input is there: a stronger input wins.
        grid.add([0, 64, 0], make("target", &[("power", "15")]));
        redstone.blocks_changed(&mut grid, &[[0, 64, 0]]);
        tick(&mut redstone, &mut grid, 2);
        assert_eq!(property(grid.state([2, 64, 0]), "power"), Some("15"));

        grid.add([0, 64, 0], make("target", &[("power", "4")]));
        grid.add([1, 64, 1], air());
        redstone.blocks_changed(&mut grid, &[[0, 64, 0], [1, 64, 1]]);
        tick(&mut redstone, &mut grid, 2);
        assert_eq!(property(grid.state([2, 64, 0]), "power"), Some("4"));
    }

    #[test]
    fn repeater_holds_its_state_while_locked() {
        let mut grid = Grid::new();
        let source = lever();
        grid.add([0, 64, 0], source);
        grid.add(
            [1, 64, 0],
            make(
                "repeater",
                &[("facing", "west"), ("delay", "1"), ("powered", "false")],
            ),
        );
        let mut redstone = Redstone::default();

        let on = use_block(source).unwrap();
        grid.add([0, 64, 0], on);
        redstone.blocks_changed(&mut grid, &[[0, 64, 0]]);
        tick(&mut redstone, &mut grid, 2);
        assert!(property_bool(grid.state([1, 64, 0]), "powered"));

        grid.add([1, 64, 2], make("target", &[("power", "15")]));
        grid.add(
            [1, 64, 1],
            make(
                "repeater",
                &[("facing", "south"), ("delay", "1"), ("powered", "true")],
            ),
        );
        redstone.blocks_changed(&mut grid, &[[1, 64, 1]]);
        tick(&mut redstone, &mut grid, 2);
        assert_eq!(property(grid.state([1, 64, 0]), "locked"), Some("true"));

        let off = use_block(on).unwrap();
        grid.add([0, 64, 0], off);
        redstone.blocks_changed(&mut grid, &[[0, 64, 0]]);
        tick(&mut redstone, &mut grid, 4);
        assert!(property_bool(grid.state([1, 64, 0]), "powered"));

        grid.add([1, 64, 1], air());
        redstone.blocks_changed(&mut grid, &[[1, 64, 1]]);
        tick(&mut redstone, &mut grid, 4);
        assert!(!property_bool(grid.state([1, 64, 0]), "powered"));
    }

    #[test]
    fn wire_connects_up_to_a_raised_wire_and_side_to_components() {
        let mut grid = Grid::new();
        grid.add([0, 64, 0], wire());
        grid.add([1, 64, 0], make("stone", &[]));
        grid.add([1, 65, 0], wire());
        grid.add(
            [0, 64, 1],
            make(
                "lever",
                &[("face", "floor"), ("facing", "north"), ("powered", "false")],
            ),
        );
        let mut redstone = Redstone::default();

        redstone.blocks_changed(&mut grid, &[[0, 64, 0]]);
        tick(&mut redstone, &mut grid, 1);
        let state = grid.state([0, 64, 0]);
        assert_eq!(property(state, "east"), Some("up"));
        assert_eq!(property(state, "south"), Some("side"));
    }

    #[test]
    fn torch_burns_out_after_repeated_toggles_and_recovers() {
        let mut grid = Grid::new();
        grid.add([1, 63, 0], make("stone", &[]));
        grid.add([1, 64, 0], make("redstone_torch", &[("lit", "true")]));
        let mut source = make(
            "lever",
            &[("face", "wall"), ("facing", "west"), ("powered", "false")],
        );
        grid.add([0, 63, 0], source);
        let mut redstone = Redstone::default();

        // Seven turn-offs are fine; the eighth within 60 ticks burns the torch out.
        for _ in 0..7 {
            source = use_block(source).unwrap();
            grid.add([0, 63, 0], source);
            redstone.blocks_changed(&mut grid, &[[0, 63, 0]]);
            tick(&mut redstone, &mut grid, 2);
            assert!(!property_bool(grid.state([1, 64, 0]), "lit"));

            source = use_block(source).unwrap();
            grid.add([0, 63, 0], source);
            redstone.blocks_changed(&mut grid, &[[0, 63, 0]]);
            tick(&mut redstone, &mut grid, 2);
            assert!(property_bool(grid.state([1, 64, 0]), "lit"));
        }

        source = use_block(source).unwrap();
        grid.add([0, 63, 0], source);
        redstone.blocks_changed(&mut grid, &[[0, 63, 0]]);
        tick(&mut redstone, &mut grid, 2);
        source = use_block(source).unwrap();
        grid.add([0, 63, 0], source);
        redstone.blocks_changed(&mut grid, &[[0, 63, 0]]);
        tick(&mut redstone, &mut grid, 2);
        assert!(!property_bool(grid.state([1, 64, 0]), "lit"));

        tick(&mut redstone, &mut grid, 160);
        assert!(property_bool(grid.state([1, 64, 0]), "lit"));
    }

    fn on_lever(face: &str, facing: &str) -> u16 {
        make(
            "lever",
            &[("face", face), ("facing", facing), ("powered", "true")],
        )
    }

    #[test]
    fn repeater_stretches_a_pulse_shorter_than_its_delay() {
        let mut grid = Grid::new();
        let off = lever();
        grid.add([0, 64, 0], off);
        grid.add(
            [1, 64, 0],
            make(
                "repeater",
                &[("facing", "west"), ("delay", "1"), ("powered", "false")],
            ),
        );
        grid.add([2, 64, 0], lamp());
        let mut redstone = Redstone::default();

        // One tick of input: gone again before the repeater's two-tick delay is up.
        grid.add([0, 64, 0], use_block(off).unwrap());
        redstone.blocks_changed(&mut grid, &[[0, 64, 0]]);
        tick(&mut redstone, &mut grid, 1);
        grid.add([0, 64, 0], off);
        redstone.blocks_changed(&mut grid, &[[0, 64, 0]]);
        tick(&mut redstone, &mut grid, 1);
        assert!(
            property_bool(grid.state([1, 64, 0]), "powered"),
            "`DiodeBlock.tick` turns on even though the input is already gone"
        );
        assert!(property_bool(grid.state([2, 64, 0]), "lit"));
        tick(&mut redstone, &mut grid, 1);
        assert!(property_bool(grid.state([1, 64, 0]), "powered"));
        tick(&mut redstone, &mut grid, 1);
        assert!(
            !property_bool(grid.state([1, 64, 0]), "powered"),
            "and turns off after one more delay"
        );
    }

    #[test]
    fn repeater_and_observer_power_only_the_block_in_front_of_them() {
        let mut grid = Grid::new();
        // A repeater facing west takes input from the west and outputs east.
        grid.add(
            [1, 64, 0],
            make(
                "repeater",
                &[("facing", "west"), ("delay", "1"), ("powered", "true")],
            ),
        );
        grid.add([0, 64, 0], make("redstone_block", &[]));
        grid.add([2, 64, 0], lamp());
        grid.add([1, 64, 1], lamp());
        grid.add([1, 64, -1], lamp());
        // An observer facing east watches the east and outputs west.
        grid.add(
            [11, 64, 0],
            make("observer", &[("facing", "east"), ("powered", "true")]),
        );
        grid.add([10, 64, 0], lamp());
        grid.add([12, 64, 0], lamp());
        grid.add([11, 64, 1], lamp());
        let mut redstone = Redstone::default();
        redstone.blocks_changed(&mut grid, &[[1, 64, 0], [11, 64, 0]]);
        tick(&mut redstone, &mut grid, 1);
        assert!(
            property_bool(grid.state([2, 64, 0]), "lit"),
            "repeater front"
        );
        assert!(
            !property_bool(grid.state([1, 64, 1]), "lit"),
            "repeater side"
        );
        assert!(
            !property_bool(grid.state([1, 64, -1]), "lit"),
            "repeater side"
        );
        assert!(
            property_bool(grid.state([10, 64, 0]), "lit"),
            "observer back"
        );
        assert!(
            !property_bool(grid.state([12, 64, 0]), "lit"),
            "observer face"
        );
        assert!(
            !property_bool(grid.state([11, 64, 1]), "lit"),
            "observer side"
        );
    }

    #[test]
    fn a_torch_powers_the_block_above_it_but_not_the_one_it_stands_on() {
        let mut grid = Grid::new();
        grid.add([1, 63, 0], make("stone", &[]));
        grid.add([1, 64, 0], make("redstone_torch", &[("lit", "true")]));
        grid.add([1, 65, 0], make("stone", &[]));
        grid.add([2, 65, 0], lamp());
        grid.add([1, 63, 1], lamp());
        grid.add([1, 62, 0], lamp());
        let mut redstone = Redstone::default();
        redstone.blocks_changed(&mut grid, &[[1, 64, 0]]);
        tick(&mut redstone, &mut grid, 1);
        assert!(
            property_bool(grid.state([2, 65, 0]), "lit"),
            "`getDirectSignal(DOWN)` strongly powers the block above"
        );
        assert!(
            !property_bool(grid.state([1, 62, 0]), "lit"),
            "the support block is not powered by its own torch"
        );
        assert!(
            property_bool(grid.state([1, 64, 0]), "lit"),
            "so the torch does not turn itself off"
        );
    }

    #[test]
    fn wire_networks_follow_staircases_and_dots_do_not_power_sideways() {
        let mut grid = Grid::new();
        let source = lever();
        grid.add([-1, 64, 0], source);
        grid.add([0, 64, 0], wire());
        grid.add([1, 64, 0], make("stone", &[]));
        grid.add([1, 65, 0], wire());
        grid.add([2, 64, 0], wire());
        let mut redstone = Redstone::default();
        grid.add([-1, 64, 0], use_block(source).unwrap());
        redstone.blocks_changed(&mut grid, &[[-1, 64, 0]]);
        tick(&mut redstone, &mut grid, 2);
        assert_eq!(property(grid.state([0, 64, 0]), "power"), Some("15"));
        assert_eq!(
            property(grid.state([1, 65, 0]), "power"),
            Some("14"),
            "up over the conductor"
        );
        assert_eq!(
            property(grid.state([2, 64, 0]), "power"),
            Some("13"),
            "and down again"
        );
        assert_eq!(property(grid.state([0, 64, 0]), "east"), Some("up"));

        // A wire on a redstone block with nothing beside it is a dot: lamps next to it stay dark.
        let mut grid = Grid::new();
        grid.add([1, 63, 0], make("redstone_block", &[]));
        grid.add([1, 64, 0], wire());
        grid.add([2, 64, 0], lamp());
        grid.add([1, 63, 1], lamp());
        let mut redstone = Redstone::default();
        redstone.blocks_changed(&mut grid, &[[1, 64, 0]]);
        tick(&mut redstone, &mut grid, 6);
        let dot = grid.state([1, 64, 0]);
        assert_eq!(property(dot, "power"), Some("15"));
        assert_eq!(property(dot, "east"), Some("none"));
        assert!(!property_bool(grid.state([2, 64, 0]), "lit"));
    }

    #[test]
    fn wire_does_not_connect_to_plain_blocks_or_lamps() {
        let mut grid = Grid::new();
        grid.add([0, 64, 0], wire());
        grid.add([1, 64, 0], make("stone", &[]));
        grid.add([-1, 64, 0], lamp());
        grid.add(
            [0, 64, 1],
            make("repeater", &[("facing", "north"), ("delay", "1")]),
        );
        grid.add(
            [0, 64, -1],
            make("repeater", &[("facing", "east"), ("delay", "1")]),
        );
        let shape = wire_shape(&grid, [0, 64, 0], grid.state([0, 64, 0]));
        // East (stone) and west (lamp) stay unconnected; the repeater in line to the south
        // connects, and the lone line extends north although the repeater there points across.
        assert_eq!(shape, ["side", "none", "side", "none"]);
        grid.add([0, 64, -1], air());
        let shape = wire_shape(&grid, [0, 64, 0], grid.state([0, 64, 0]));
        assert_eq!(shape, ["side", "none", "side", "none"]);
        assert_eq!(
            connecting_side(&grid, [0, 64, 0], Direction::North, true),
            "none",
            "nothing north of it connects by itself"
        );
    }

    #[test]
    fn either_half_of_a_door_feels_a_signal() {
        let mut grid = Grid::new();
        let door = |half: &str| {
            make(
                "oak_door",
                &[
                    ("half", half),
                    ("facing", "north"),
                    ("open", "false"),
                    ("powered", "false"),
                ],
            )
        };
        grid.add([1, 64, 0], door("lower"));
        grid.add([1, 65, 0], door("upper"));
        grid.add([0, 65, 0], on_lever("wall", "west"));
        let mut redstone = Redstone::default();
        redstone.blocks_changed(&mut grid, &[[0, 65, 0]]);
        tick(&mut redstone, &mut grid, 1);
        assert!(property_bool(grid.state([1, 64, 0]), "open"));
        assert!(property_bool(grid.state([1, 65, 0]), "open"));
    }

    /// Scheduled redstone ticks are absolute in their region's clock. A merge from a region
    /// with a different clock must translate them by their remaining delay.
    #[test]
    fn merge_keeps_remaining_delay_across_different_region_clocks() {
        let mut left = Redstone {
            clock: 100,
            ..Redstone::default()
        };
        let mut right = Redstone {
            clock: 10,
            ..Redstone::default()
        };
        right.schedule([1, 64, 0], Kind::Diode, 3);
        left.merge(right);
        assert_eq!(left.scheduled[&([1, 64, 0], Kind::Diode)], 103);
    }

    #[test]
    fn split_and_merge_keep_scheduled_ticks_with_their_sections() {
        let mut redstone = Redstone::default();
        redstone.schedule([0, 64, 0], Kind::Diode, 4);
        redstone.schedule([32, 64, 0], Kind::Diode, 4);
        let mut moved = redstone.split(|x, _| x.div_euclid(16) < 1);
        moved.merge(Redstone::default());
        assert!(moved.scheduled.contains_key(&([0, 64, 0], Kind::Diode)));
        assert!(!moved.scheduled.contains_key(&([32, 64, 0], Kind::Diode)));
        assert!(redstone.scheduled.contains_key(&([32, 64, 0], Kind::Diode)));
        assert!(!redstone.scheduled.contains_key(&([0, 64, 0], Kind::Diode)));
    }

    fn torch_world() -> (Grid, Redstone) {
        let mut grid = Grid::new();
        grid.add([1, 63, 0], make("stone", &[]));
        grid.add([1, 64, 0], make("redstone_torch", &[("lit", "true")]));
        grid.add(
            [0, 63, 0],
            make(
                "lever",
                &[("face", "wall"), ("facing", "west"), ("powered", "true")],
            ),
        );
        (grid, Redstone::default())
    }

    /// `RedstoneTorchBlock.isToggledTooFrequently`: toggles older than 60 ticks (`clock -
    /// first > 60`) are forgotten, exactly 60 still count, and only turning off records one.
    #[test]
    fn torch_burnout_window_is_sixty_ticks_and_counts_turn_offs() {
        let (mut grid, mut redstone) = torch_world();
        redstone.clock = 100;
        redstone
            .toggles
            .insert([1, 64, 0], VecDeque::from(vec![40; 7]));
        redstone.update_torch(&mut grid, [1, 64, 0]);
        assert!(!property_bool(grid.state([1, 64, 0]), "lit"));
        assert!(
            redstone.scheduled.contains_key(&([1, 64, 0], Kind::Torch)),
            "the eighth toggle within the window schedules the 160 tick relight"
        );

        let (mut grid, mut redstone) = torch_world();
        redstone.clock = 100;
        redstone
            .toggles
            .insert([1, 64, 0], VecDeque::from(vec![39; 7]));
        redstone.update_torch(&mut grid, [1, 64, 0]);
        assert!(!property_bool(grid.state([1, 64, 0]), "lit"));
        assert!(
            !redstone.scheduled.contains_key(&([1, 64, 0], Kind::Torch)),
            "toggles 61 ticks old no longer count"
        );
        assert_eq!(redstone.toggles[&[1, 64, 0]].len(), 1);
    }

    fn rail(powered: bool, shape: &str) -> u16 {
        make(
            "powered_rail",
            &[
                ("powered", if powered { "true" } else { "false" }),
                ("shape", shape),
            ],
        )
    }

    /// `PoweredRailBlock.findPoweredRailSignal`: a powered rail powers rails along its axis,
    /// up to eight beyond the one that receives the signal, and no further.
    #[test]
    fn a_powered_rail_line_carries_power_eight_rails_along_the_track() {
        let mut grid = Grid::new();
        for x in 1..=10 {
            grid.add([x, 64, 0], rail(false, "east_west"));
        }
        grid.add(
            [0, 64, 0],
            make(
                "lever",
                &[("face", "floor"), ("facing", "north"), ("powered", "true")],
            ),
        );
        let mut redstone = Redstone::default();
        redstone.blocks_changed(&mut grid, &[[0, 64, 0]]);
        tick(&mut redstone, &mut grid, 6);
        for x in 1..=9 {
            assert!(
                property_bool(grid.state([x, 64, 0]), "powered"),
                "rail {x} is within reach"
            );
        }
        assert!(
            !property_bool(grid.state([10, 64, 0]), "powered"),
            "the tenth rail is one too far"
        );

        // Cutting the source unpowers the whole line again.
        grid.add(
            [0, 64, 0],
            make(
                "lever",
                &[("face", "floor"), ("facing", "north"), ("powered", "false")],
            ),
        );
        redstone.blocks_changed(&mut grid, &[[0, 64, 0]]);
        tick(&mut redstone, &mut grid, 12);
        for x in 1..=10 {
            assert!(
                !property_bool(grid.state([x, 64, 0]), "powered"),
                "rail {x}"
            );
        }
    }

    #[test]
    fn a_powered_rail_does_not_carry_power_across_a_perpendicular_track() {
        let mut grid = Grid::new();
        grid.add([1, 64, 0], rail(false, "east_west"));
        grid.add([2, 64, 0], rail(false, "north_south"));
        grid.add(
            [0, 64, 0],
            make(
                "lever",
                &[("face", "floor"), ("facing", "north"), ("powered", "true")],
            ),
        );
        let mut redstone = Redstone::default();
        redstone.blocks_changed(&mut grid, &[[0, 64, 0]]);
        tick(&mut redstone, &mut grid, 4);
        assert!(property_bool(grid.state([1, 64, 0]), "powered"));
        assert!(!property_bool(grid.state([2, 64, 0]), "powered"));
    }

    #[test]
    fn detector_rail_tripwire_hook_and_trapped_chest_emit_like_vanilla() {
        let detector = make(
            "detector_rail",
            &[("powered", "true"), ("shape", "east_west")],
        );
        let state = detector;
        assert_eq!(signal_toward(state, 0, Direction::West, true), 15);
        assert_eq!(direct_toward(state, 0, Direction::Up, true), 15);
        assert_eq!(direct_toward(state, 0, Direction::North, true), 0);
        let off = make(
            "detector_rail",
            &[("powered", "false"), ("shape", "east_west")],
        );
        assert_eq!(direct_toward(off, 0, Direction::Up, true), 0);

        let hook = make(
            "tripwire_hook",
            &[
                ("facing", "north"),
                ("powered", "true"),
                ("attached", "true"),
            ],
        );
        assert_eq!(signal_toward(hook, 0, Direction::East, true), 15);
        assert_eq!(direct_toward(hook, 0, Direction::North, true), 15);
        assert_eq!(direct_toward(hook, 0, Direction::South, true), 0);

        // A struck rod powers the block it stands on, whatever its stage.
        for rod in ["lightning_rod", "waxed_oxidized_lightning_rod"] {
            let rod = make(rod, &[("facing", "up"), ("powered", "true")]);
            assert_eq!(signal_toward(rod, 0, Direction::East, true), 15);
            assert_eq!(direct_toward(rod, 0, Direction::Up, true), 15);
            assert_eq!(direct_toward(rod, 0, Direction::Down, true), 0);
        }

        let chest = make("trapped_chest", &[("facing", "north"), ("type", "single")]);
        assert_eq!(signal_toward(chest, 0, Direction::Up, true), 0);
        assert_eq!(signal_toward(chest, 4, Direction::East, true), 4);
        assert_eq!(signal_toward(chest, 20, Direction::East, true), 15);
        assert_eq!(direct_toward(chest, 4, Direction::Up, true), 4);
        assert_eq!(direct_toward(chest, 4, Direction::East, true), 0);
    }

    /// A trapped chest powers the block beneath it strongly (`getDirectSignal` only towards
    /// up, the way a pressure plate does), so a lamp under that block lights while it is open.
    #[test]
    fn trapped_chest_viewers_power_a_lamp_below_through_direct_signal() {
        let mut grid = Grid::new();
        grid.add(
            [0, 66, 0],
            make("trapped_chest", &[("facing", "north"), ("type", "single")]),
        );
        grid.add([0, 65, 0], make("stone", &[]));
        grid.add([0, 64, 0], lamp());
        let mut redstone = Redstone::default();
        redstone.set_chest_viewers(&HashMap::from([([0, 66, 0], 1u8)]));
        tick(&mut redstone, &mut grid, 2);
        assert!(property_bool(grid.state([0, 64, 0]), "lit"));
        redstone.set_chest_viewers(&HashMap::new());
        tick(&mut redstone, &mut grid, 6);
        assert!(!property_bool(grid.state([0, 64, 0]), "lit"));
        assert!(!redstone.has_chests());
    }

    /// `ComparatorBlock.getItemFrame`: through a conductor the comparator reads the frame
    /// behind it, `rotation % 8 + 1` when it holds an item and 0 when empty.
    #[test]
    fn comparator_reads_an_item_frame_behind_a_conductor() {
        let mut grid = Grid::new();
        grid.add([1, 64, 0], make("stone", &[]));
        grid.add(
            [2, 64, 0],
            make(
                "comparator",
                &[
                    ("facing", "west"),
                    ("mode", "compare"),
                    ("powered", "false"),
                ],
            ),
        );
        grid.add([3, 64, 0], wire());
        let mut redstone = Redstone::default();
        redstone.set_item_frames(&[([0, 64, 0], Direction::West, 4)]);
        redstone.blocks_changed(&mut grid, &[[2, 64, 0]]);
        tick(&mut redstone, &mut grid, 4);
        assert_eq!(property(grid.state([3, 64, 0]), "power"), Some("4"));

        // The frame turned: its output changes and the comparator follows.
        redstone.set_item_frames(&[([0, 64, 0], Direction::West, 8)]);
        tick(&mut redstone, &mut grid, 4);
        assert_eq!(property(grid.state([3, 64, 0]), "power"), Some("8"));

        // A frame facing another way, or two on one face, is not what the comparator reads.
        redstone.set_item_frames(&[([0, 64, 0], Direction::East, 8)]);
        tick(&mut redstone, &mut grid, 4);
        assert_eq!(property(grid.state([3, 64, 0]), "power"), Some("0"));
        redstone.set_item_frames(&[
            ([0, 64, 0], Direction::West, 8),
            ([0, 64, 0], Direction::West, 3),
        ]);
        tick(&mut redstone, &mut grid, 4);
        assert_eq!(property(grid.state([3, 64, 0]), "power"), Some("0"));

        redstone.set_item_frames(&[]);
        assert!(!redstone.has_frames());
    }

    /// Vanilla orders ticks due together by priority and then insertion order.
    #[test]
    fn scheduled_ticks_with_equal_time_and_priority_run_in_insertion_order() {
        let mut redstone = Redstone::default();
        // Positions deliberately sort against the insertion order.
        let order = [[9, 64, 0], [3, 64, 0], [7, 64, 0], [1, 64, 0]];
        for pos in order {
            redstone.schedule(pos, Kind::Diode, 2);
        }
        redstone.clock = 2;
        let mut due: Vec<_> = redstone
            .scheduled
            .keys()
            .map(|&(pos, kind)| (redstone.sequence[&(pos, kind)], pos))
            .collect();
        due.sort();
        assert_eq!(due.iter().map(|(_, pos)| *pos).collect::<Vec<_>>(), order);

        // Splitting and merging keeps the relative order of the moved ticks.
        let mut moved = redstone.split(|x, _| x < 8);
        let mut target = Redstone::default();
        target.schedule([100, 64, 0], Kind::Diode, 2);
        target.merge(moved.split(|_, _| true));
        let sequence = |pos| target.sequence[&(pos, Kind::Diode)];
        assert!(sequence([100, 64, 0]) < sequence([3, 64, 0]));
        assert!(sequence([3, 64, 0]) < sequence([1, 64, 0]));
    }

    /// The tick queue yields due ticks in the order the old full scan + sort produced, through
    /// reschedules, a split and a merge.
    #[test]
    fn the_tick_queue_matches_a_full_scan_and_sort() {
        let reference = |r: &Redstone| {
            let mut due: Vec<QueuedTick> = r
                .scheduled
                .iter()
                .map(|(&(pos, kind), &time)| {
                    let priority = r.priorities.get(&(pos, kind)).copied().unwrap_or(NORMAL);
                    (time, priority, r.sequence[&(pos, kind)], pos, kind)
                })
                .collect();
            due.sort();
            due
        };
        let drain = |mut queue: BinaryHeap<Reverse<QueuedTick>>| {
            let mut out = Vec::new();
            while let Some(Reverse(tick)) = queue.pop() {
                out.push(tick);
            }
            out
        };
        let mut redstone = Redstone::default();
        let mut seed = 0x2545_f491_u64;
        for i in 0..400 {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let pos = [(seed >> 40) as i32 % 40, 64, (seed >> 20) as i32 % 40];
            let kind = [Kind::Diode, Kind::Torch, Kind::Button][(seed >> 10) as usize % 3];
            let priority = [EXTREMELY_HIGH, VERY_HIGH, HIGH, NORMAL][(seed >> 5) as usize % 4];
            redstone.clock = i / 7;
            redstone.schedule_with(pos, kind, seed % 12, priority);
        }
        assert_eq!(drain(redstone.queue.clone()), reference(&redstone));

        let moved = redstone.split(|x, _| x < 20);
        assert_eq!(drain(redstone.queue.clone()), reference(&redstone));
        assert_eq!(drain(moved.queue.clone()), reference(&moved));
        redstone.merge(moved);
        let expected = reference(&redstone);
        assert_eq!(drain(redstone.queue.clone()), expected);
    }

    /// A conductor on this side carrying strong power to a block the neighbouring region
    /// owns wakes that block, and an observer watching the changed block across the
    /// boundary pulses.
    #[test]
    fn boundary_circuits_wake_the_other_region() {
        let mut left = Edge::new(true);
        left.blocks.insert([15, 64, 0], make("stone", &[]));
        let mut redstone = Redstone::default();
        left.blocks.insert(
            [14, 64, 0],
            make("repeater", &[("facing", "west"), ("powered", "true")]),
        );
        left.blocks.insert([14, 63, 0], make("stone", &[]));
        left.blocks.insert([16, 64, 0], make("redstone_lamp", &[]));
        redstone.blocks_changed(&mut left, &[[14, 64, 0]]);
        assert!(
            left.wakes.contains(&([16, 64, 0], [14, 64, 0])),
            "the block behind the carrier conductor is woken: {:?}",
            left.wakes
        );

        let mut right = Edge::new(false);
        right.blocks.insert(
            [16, 64, 0],
            make("observer", &[("facing", "west"), ("powered", "false")]),
        );
        let mut redstone = Redstone::default();
        redstone.foreign_changed(&mut right, [16, 64, 0], [15, 64, 0]);
        assert!(
            redstone
                .scheduled
                .contains_key(&([16, 64, 0], Kind::Observer))
        );
        // An observer facing away is not looking at the change.
        let mut other = Redstone::default();
        right.blocks.insert(
            [16, 64, 0],
            make("observer", &[("facing", "east"), ("powered", "false")]),
        );
        other.foreign_changed(&mut right, [16, 64, 0], [15, 64, 0]);
        assert!(other.scheduled.is_empty());
    }

    /// A repeater at the edge must react to its input across the boundary: the owning
    /// region evaluates it from the foreign read, then its own change wakes the other side.
    #[test]
    fn a_repeater_next_to_the_boundary_reacts_and_wakes_back() {
        let mut right = Edge::new(false);
        right.blocks.insert([16, 63, 0], make("stone", &[]));
        right.blocks.insert(
            [16, 64, 0],
            make(
                "repeater",
                &[
                    ("facing", "west"),
                    ("delay", "1"),
                    ("powered", "false"),
                    ("locked", "false"),
                ],
            ),
        );
        right.blocks.insert(
            [15, 64, 0],
            make(
                "lever",
                &[("face", "floor"), ("facing", "north"), ("powered", "true")],
            ),
        );
        let mut redstone = Redstone::default();
        redstone.foreign_changed(&mut right, [16, 64, 0], [15, 64, 0]);
        for _ in 0..4 {
            redstone.tick(&mut right, &[]);
        }
        assert!(property_bool(right.state([16, 64, 0]), "powered"));
        assert!(
            right.wakes.iter().any(|(pos, _)| pos[0] == 15),
            "the repeater's own change wakes the region that owns x=15"
        );
    }
}
