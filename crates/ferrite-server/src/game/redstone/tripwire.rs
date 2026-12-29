//! Tripwire hooks and the string between them: `TripWireHookBlock` and `TripWireBlock`.

use super::{
    Direction, HORIZONTAL, Kind, Occupant, Redstone, RedstoneWorld, facing, name, offset,
    property_bool, with_properties,
};

/// `TripWireHookBlock.WIRE_DIST_MAX`: how far apart the hooks of a line may be.
const REACH: i32 = 42;

/// A sound of a line at one of its hooks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineSound {
    pub pos: [i32; 3],
    pub sound: &'static str,
    /// `None`: the random pitch of a line that comes loose.
    pub pitch: Option<f32>,
}

pub(super) fn is_wire(state: u16) -> bool {
    name(state) == Some("tripwire")
}

fn is_hook(state: u16) -> bool {
    name(state) == Some("tripwire_hook")
}

fn flags(state: u16) -> (bool, bool) {
    (
        property_bool(state, "attached"),
        property_bool(state, "powered"),
    )
}

fn with_flag(state: u16, key: &str, on: bool) -> u16 {
    with_properties(state, &[(key, if on { "true" } else { "false" })]).unwrap_or(state)
}

fn step(pos: [i32; 3], direction: Direction, distance: i32) -> [i32; 3] {
    let [x, y, z] = offset([0; 3], direction);
    [
        pos[0] + x * distance,
        pos[1] + y * distance,
        pos[2] + z * distance,
    ]
}

/// The hook that looks back at `pos` along the string in `direction`, with its distance.
fn hook_along(
    world: &impl RedstoneWorld,
    pos: [i32; 3],
    direction: Direction,
) -> Option<(i32, u16)> {
    for distance in 1..REACH {
        let state = world.block(step(pos, direction, distance))?;
        if is_hook(state) {
            return (facing(state) == Some(direction.opposite())).then_some((distance, state));
        }
        if !is_wire(state) {
            return None;
        }
    }
    None
}

/// Whether an entity stands in the string: `TripWireBlock.getShape`, half a block tall while
/// loose and a thin line above the ground once it hangs between two hooks.
fn touches(occupant: &Occupant, pos: [i32; 3], attached: bool) -> bool {
    let (low, high) = if attached {
        (0.0625, 0.15625)
    } else {
        (0.0, 0.5)
    };
    let [x, y, z] = pos.map(f64::from);
    occupant.pos[0] + occupant.half > x
        && occupant.pos[0] - occupant.half < x + 1.0
        && occupant.pos[2] + occupant.half > z
        && occupant.pos[2] - occupant.half < z + 1.0
        && occupant.pos[1] + occupant.height > y + low
        && occupant.pos[1] < y + high
}

/// What a hook's line is worked out for.
struct Line {
    pos: [i32; 3],
    direction: Direction,
    /// Whether the hook was attached and powered.
    was: (bool, bool),
    /// The hook itself is gone.
    destroyed: bool,
    /// The string that changed: how far along the line, and the state that counts for it.
    source: Option<(i32, u16)>,
}

impl Redstone {
    pub fn take_line_sounds(&mut self) -> Vec<LineSound> {
        std::mem::take(&mut self.line_sounds)
    }

    /// The string at `pos` was cut with shears: its line comes loose without a signal.
    pub fn cut_with_shears(&mut self, pos: [i32; 3]) {
        self.sheared.insert(pos);
    }

    /// A block changed: string or a hook that came or went.
    pub(super) fn line_changed(&mut self, world: &mut impl RedstoneWorld, pos: [i32; 3]) {
        let Some(state) = world.block(pos) else {
            return;
        };
        if is_hook(state) {
            // `TripWireHookBlock.setPlacedBy`: not for `/setblock`.
            if flags(state) == (false, false)
                && !self.set_by_command.contains_key(&pos)
                && let Some(direction) = facing(state)
            {
                self.settle_line(
                    world,
                    &Line {
                        pos,
                        direction,
                        was: (false, false),
                        destroyed: false,
                        source: None,
                    },
                );
            }
            return;
        }
        if is_wire(state) {
            // `TripWireBlock.onPlace`. String of a complete line was there before.
            if !property_bool(state, "attached") {
                self.plates.insert(pos);
                self.wire_changed(world, pos, state);
            }
            return;
        }
        // What stood here is gone. An attached hook that looks this way tells what it was.
        let ends = HORIZONTAL.map(|direction| {
            hook_along(world, pos, direction).filter(|(_, hook)| property_bool(*hook, "attached"))
        });
        for (index, direction) in HORIZONTAL.into_iter().enumerate() {
            let Some((distance, hook)) = ends[index] else {
                continue;
            };
            if ends[(index + 2) % 4].is_some() {
                // `TripWireBlock.affectNeighborsAfterRemoval`: string counts as stepped on when it
                // breaks, unless shears cut it.
                if matches!(direction, Direction::South | Direction::West) {
                    let Some(string) = ferrite_data::blocks::default_state("tripwire") else {
                        return;
                    };
                    let string = with_flag(string, "powered", true);
                    let string = with_flag(string, "disarmed", self.sheared.contains(&pos));
                    self.wire_changed_at(world, pos, direction, distance, hook, string);
                }
            } else if distance > 1 {
                // `TripWireHookBlock.onRemoved`.
                self.settle_line(
                    world,
                    &Line {
                        pos,
                        direction,
                        was: flags(hook),
                        destroyed: true,
                        source: None,
                    },
                );
            }
        }
    }

    /// `TripWireBlock.updateSource`.
    fn wire_changed(&mut self, world: &mut impl RedstoneWorld, pos: [i32; 3], state: u16) {
        for direction in [Direction::South, Direction::West] {
            if let Some((distance, hook)) = hook_along(world, pos, direction) {
                self.wire_changed_at(world, pos, direction, distance, hook, state);
            }
        }
    }

    fn wire_changed_at(
        &mut self,
        world: &mut impl RedstoneWorld,
        pos: [i32; 3],
        direction: Direction,
        distance: i32,
        hook: u16,
        state: u16,
    ) {
        self.settle_line(
            world,
            &Line {
                pos: step(pos, direction, distance),
                direction: direction.opposite(),
                was: flags(hook),
                destroyed: false,
                source: Some((distance, state)),
            },
        );
    }

    /// The scheduled look of a hook.
    pub(super) fn tick_hook(&mut self, world: &mut impl RedstoneWorld, pos: [i32; 3]) {
        if let Some(state) = world.block(pos).filter(|&state| is_hook(state))
            && let Some(direction) = facing(state)
        {
            self.settle_line(
                world,
                &Line {
                    pos,
                    direction,
                    was: flags(state),
                    destroyed: false,
                    source: None,
                },
            );
        }
    }

    /// `TripWireHookBlock.calculateState`.
    fn settle_line(&mut self, world: &mut impl RedstoneWorld, line: &Line) {
        let mut attached = !line.destroyed;
        let mut powered = false;
        let mut receiver = None;
        let mut strings = Vec::new();
        for distance in 1..REACH {
            let at = step(line.pos, line.direction, distance);
            let state = world.block(at).unwrap_or(0);
            if is_hook(state) {
                if facing(state) == Some(line.direction.opposite()) {
                    receiver = Some((distance, at));
                }
                break;
            }
            let source = line.source.filter(|(source, _)| *source == distance);
            if !is_wire(state) && source.is_none() {
                attached = false;
                continue;
            }
            let state = source.map_or(state, |(_, state)| state);
            let armed = !property_bool(state, "disarmed");
            powered |= armed && property_bool(state, "powered");
            strings.push((at, state));
            if source.is_some() {
                self.schedule(line.pos, Kind::Hook, 10);
                attached &= armed;
            }
        }
        attached &= receiver.is_some_and(|(distance, _)| distance > 1);
        powered &= attached;
        let hook = |direction: Direction| {
            let hook = ferrite_data::blocks::default_state("tripwire_hook")?;
            let hook = with_properties(
                hook,
                &[("facing", super::super::neighbors::direction_key(direction))],
            )?;
            Some(with_flag(
                with_flag(hook, "attached", attached),
                "powered",
                powered,
            ))
        };
        if let Some((_, at)) = receiver {
            if let Some(state) = hook(line.direction.opposite()) {
                self.write(world, at, state);
            }
            // The string of a hook that is gone keeps hanging, and nothing is heard.
            if line.destroyed {
                return;
            }
            self.line_sound(at, (attached, powered), line.was);
        }
        self.line_sound(line.pos, (attached, powered), line.was);
        if let Some(state) = hook(line.direction) {
            self.write(world, line.pos, state);
        }
        if line.was.0 != attached && receiver.is_some() {
            for (at, state) in strings {
                // String that broke is not put back.
                if world.block(at).is_some_and(is_wire) {
                    self.write(world, at, with_flag(state, "attached", attached));
                }
            }
        }
    }

    /// `TripWireHookBlock.emitState`.
    fn line_sound(&mut self, pos: [i32; 3], now: (bool, bool), was: (bool, bool)) {
        let (sound, pitch) = match (now, was) {
            ((_, true), (_, false)) => ("click_on", Some(0.6)),
            ((_, false), (_, true)) => ("click_off", Some(0.5)),
            ((true, _), (false, _)) => ("attach", Some(0.7)),
            ((false, _), (true, _)) => ("detach", None),
            _ => return,
        };
        let sound = match sound {
            "click_on" => "minecraft:block.tripwire.click_on",
            "click_off" => "minecraft:block.tripwire.click_off",
            "attach" => "minecraft:block.tripwire.attach",
            _ => "minecraft:block.tripwire.detach",
        };
        self.line_sounds.push(LineSound { pos, sound, pitch });
    }

    /// `TripWireBlock.checkPressed`: string is stepped on at once and looks again every 10 ticks.
    pub(super) fn tick_string(
        &mut self,
        world: &mut impl RedstoneWorld,
        pos: [i32; 3],
        state: u16,
        occupants: &[Occupant],
    ) {
        let (attached, was_pressed) = flags(state);
        if was_pressed
            && self
                .plate_due
                .get(&pos)
                .is_some_and(|due| *due > self.clock)
        {
            return;
        }
        let pressed = occupants
            .iter()
            .filter(|o| touches(o, pos, attached))
            .any(|o| was_pressed || o.id.is_none_or(|who| world.may_press(pos, who)));
        if pressed != was_pressed {
            let state = with_flag(state, "powered", pressed);
            self.write(world, pos, state);
            self.wire_changed(world, pos, state);
        }
        if pressed {
            self.plate_due.insert(pos, self.clock + 10);
        } else {
            self.plate_due.remove(&pos);
            self.plates.remove(&pos);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{Grid, make, tick};
    use super::*;

    /// Two hooks at x 0 and 4 with string between them, put down one after the other.
    fn line() -> (Redstone, Grid) {
        let mut grid = Grid::new();
        let mut redstone = Redstone::default();
        grid.add([-1, 64, 0], make("stone", &[]));
        grid.add([5, 64, 0], make("stone", &[]));
        for x in 1..4 {
            put(&mut redstone, &mut grid, x, make("tripwire", &[]));
        }
        put(
            &mut redstone,
            &mut grid,
            0,
            make("tripwire_hook", &[("facing", "east")]),
        );
        assert_eq!(hooks(&grid).0, (false, false));
        put(
            &mut redstone,
            &mut grid,
            4,
            make("tripwire_hook", &[("facing", "west")]),
        );
        (redstone, grid)
    }

    fn put(redstone: &mut Redstone, grid: &mut Grid, x: i32, state: u16) {
        grid.add([x, 64, 0], state);
        redstone.blocks_changed(grid, &[[x, 64, 0]]);
    }

    fn hooks(grid: &Grid) -> ((bool, bool), (bool, bool)) {
        (flags(grid.state([0, 64, 0])), flags(grid.state([4, 64, 0])))
    }

    fn sounds(redstone: &mut Redstone) -> Vec<&'static str> {
        let sounds = redstone.take_line_sounds().into_iter();
        sounds
            .map(|cue| cue.sound.strip_prefix("minecraft:block.tripwire.").unwrap())
            .collect()
    }

    const ATTACHED: ((bool, bool), (bool, bool)) = ((true, false), (true, false));
    const PRESSED: ((bool, bool), (bool, bool)) = ((true, true), (true, true));
    const LOOSE: ((bool, bool), (bool, bool)) = ((false, false), (false, false));

    #[test]
    fn a_complete_line_attaches_and_a_step_powers_both_hooks() {
        let (mut redstone, mut grid) = line();
        assert_eq!(hooks(&grid), ATTACHED);
        assert!((1..4).all(|x| property_bool(grid.state([x, 64, 0]), "attached")));
        assert_eq!(sounds(&mut redstone), ["attach", "attach"]);
        redstone.tick(&mut grid, &[[2.5, 64.0, 0.5]]);
        assert_eq!(hooks(&grid), PRESSED);
        assert_eq!(sounds(&mut redstone), ["click_on", "click_on"]);
        // Nobody left: the string looks again after 10 ticks.
        tick(&mut redstone, &mut grid, 9);
        assert_eq!(hooks(&grid), PRESSED);
        tick(&mut redstone, &mut grid, 2);
        assert_eq!(hooks(&grid), ATTACHED);
        assert_eq!(sounds(&mut redstone), ["click_off", "click_off"]);
    }

    #[test]
    fn broken_string_gives_a_pulse_and_sheared_string_none() {
        let air = ferrite_data::blocks::default_state("air").unwrap();
        for shears in [false, true] {
            let (mut redstone, mut grid) = line();
            tick(&mut redstone, &mut grid, 12);
            if shears {
                redstone.cut_with_shears([2, 64, 0]);
            }
            put(&mut redstone, &mut grid, 2, air);
            assert_eq!(hooks(&grid), if shears { LOOSE } else { PRESSED });
            tick(&mut redstone, &mut grid, 12);
            assert_eq!(hooks(&grid), LOOSE);
            assert_eq!(grid.state([2, 64, 0]), air);
            assert!(!property_bool(grid.state([1, 64, 0]), "attached"));
            assert!(!property_bool(grid.state([3, 64, 0]), "attached"));
        }
    }

    #[test]
    fn a_removed_hook_lets_the_other_one_go() {
        let (mut redstone, mut grid) = line();
        put(
            &mut redstone,
            &mut grid,
            4,
            ferrite_data::blocks::default_state("air").unwrap(),
        );
        assert_eq!(hooks(&grid).0, (false, false));
        assert_eq!(sounds(&mut redstone), ["attach", "attach"]);
    }
}
