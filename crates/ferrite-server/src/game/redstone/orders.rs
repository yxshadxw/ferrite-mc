//! Who hears of a change, and in which order, as the official server does it. Every rule here
//! was found by comparing the two servers with `tools/mechanics_oracle`.

use super::tests::{Grid, make, tick};
use super::*;

const AIR: u16 = 0;

/// What `/setblock` does, and the pass between two ticks that follows it.
fn command(redstone: &mut Redstone, grid: &mut Grid, pos: [i32; 3], state: u16) {
    let before = grid.state(pos);
    grid.add(pos, state);
    redstone.set_by_command(pos, Some(before));
    redstone.settle(grid, &[pos]);
}

fn observer(facing: &str) -> u16 {
    make("observer", &[("facing", facing), ("powered", "false")])
}

#[test]
fn an_observer_set_by_a_command_pulses_once() {
    let mut grid = Grid::new();
    let mut redstone = Redstone::default();
    let at = [0, 64, 0];
    command(&mut redstone, &mut grid, at, observer("north"));
    let mut seen = Vec::new();
    for _ in 0..8 {
        tick(&mut redstone, &mut grid, 1);
        seen.push(property_bool(grid.state(at), "powered"));
    }
    assert_eq!(seen, [false, true, true, false, false, false, false, false]);
}

#[test]
fn an_observer_sees_another_one_start_and_stop() {
    let mut grid = Grid::new();
    let mut redstone = Redstone::default();
    let watcher = [0, 64, 0];
    grid.add(watcher, observer("east"));
    command(&mut redstone, &mut grid, [1, 64, 0], observer("north"));
    let mut seen = Vec::new();
    for _ in 0..10 {
        tick(&mut redstone, &mut grid, 1);
        seen.push(u8::from(property_bool(grid.state(watcher), "powered")));
    }
    // It asks for its next tick while its own of this moment did not run yet, and so is off
    // when the other one stops.
    assert_eq!(seen, [0, 1, 1, 0, 0, 1, 1, 0, 0, 0]);
}

#[test]
fn a_lamp_set_beside_power_stays_dark_until_it_is_told() {
    let mut grid = Grid::new();
    let mut redstone = Redstone::default();
    let lamp = [1, 64, 0];
    grid.add([0, 64, 0], make("redstone_block", &[]));
    let dark = make("redstone_lamp", &[("lit", "false")]);
    command(&mut redstone, &mut grid, lamp, dark);
    tick(&mut redstone, &mut grid, 4);
    assert!(!property_bool(grid.state(lamp), "lit"));
    command(&mut redstone, &mut grid, [2, 64, 0], make("stone", &[]));
    tick(&mut redstone, &mut grid, 1);
    assert!(property_bool(grid.state(lamp), "lit"));
}

#[test]
fn a_piston_does_not_outlive_its_head() {
    let mut grid = Grid::new();
    let mut redstone = Redstone::default();
    let base = [0, 64, 0];
    grid.add(
        base,
        make("piston", &[("facing", "east"), ("extended", "true")]),
    );
    grid.add([1, 64, 0], make("piston_head", &[("facing", "east")]));
    command(&mut redstone, &mut grid, [1, 64, 0], AIR);
    assert_eq!(grid.state(base), AIR);
}

#[test]
fn a_floating_wire_falls_when_it_is_told() {
    let mut grid = Grid::new();
    let mut redstone = Redstone::default();
    let wire = [0, 64, 0];
    grid.add([0, 63, 0], AIR);
    grid.add(wire, make("redstone_wire", &[]));
    tick(&mut redstone, &mut grid, 2);
    assert!(is_wire(grid.state(wire)), "nothing told it");
    command(&mut redstone, &mut grid, [1, 64, 0], make("stone", &[]));
    assert_eq!(grid.state(wire), AIR);
    assert_eq!(redstone.take_fallen().len(), 1);
}

#[test]
fn a_dispenser_looks_only_when_it_is_told() {
    let mut grid = Grid::new();
    let mut redstone = Redstone::default();
    let at = [0, 64, 0];
    grid.add([1, 64, 0], make("redstone_block", &[]));
    command(&mut redstone, &mut grid, at, make("dispenser", &[]));
    assert!(redstone.take_told_dispensers().is_empty());
    command(&mut redstone, &mut grid, [0, 64, 1], make("stone", &[]));
    assert_eq!(redstone.take_told_dispensers(), [at]);
}

#[test]
fn a_torch_that_goes_is_missed_two_steps_away_first() {
    let at = [0, 64, 0];
    let torch = make("redstone_torch", &[]);
    let told = told_of_leaving(at, torch);
    assert_eq!(told.len(), 36);
    // `updateNeighborsAt` of the block below comes first, and tells it the west.
    assert_eq!(told[0], [-1, 63, 0]);
    // What took its place hears of it before all four cells on its own level.
    let place = |wanted: [i32; 3]| told.iter().position(|&cell| cell == wanted);
    assert!(place(at) < place([2, 64, 0]));
    // The cells right beside it hear of it only with the change itself.
    assert_eq!(place([1, 64, 0]), None);
    assert!(told_of_leaving(at, make("oak_sapling", &[])).is_empty());
}

#[test]
fn water_hears_of_what_switches_beside_it() {
    let mut grid = Grid::new();
    let mut redstone = Redstone::default();
    let water = make("water", &[("level", "3")]);
    // Behind an observer, and one step further.
    grid.add([0, 64, 0], observer("east"));
    grid.add([-1, 64, 0], water);
    grid.add([-2, 64, 0], water);
    // It has nothing to do with the third one.
    grid.add([0, 64, 1], water);
    command(&mut redstone, &mut grid, [1, 64, 0], make("stone", &[]));
    redstone.take_told_fluids();
    tick(&mut redstone, &mut grid, 2);
    assert!(property_bool(grid.state([0, 64, 0]), "powered"));
    let mut told = redstone.take_told_fluids();
    told.sort_unstable();
    told.dedup();
    assert_eq!(told, [[-2, 64, 0], [-1, 64, 0]]);
}

#[test]
fn a_repeater_set_beside_power_waits_for_its_own_tick() {
    let mut grid = Grid::new();
    let mut redstone = Redstone::default();
    let at = [1, 64, 0];
    grid.add([0, 64, 0], make("redstone_block", &[]));
    let repeater = make(
        "repeater",
        &[("facing", "west"), ("delay", "1"), ("powered", "false")],
    );
    command(&mut redstone, &mut grid, at, repeater);
    assert!(!property_bool(grid.state(at), "powered"));
    tick(&mut redstone, &mut grid, 20);
    // Nobody told it: `DiodeBlock.setPlacedBy` is for players.
    assert!(!property_bool(grid.state(at), "powered"));
}

#[test]
fn a_wire_set_over_a_wire_waits_to_be_told() {
    let mut grid = Grid::new();
    let mut redstone = Redstone::default();
    let at = [0, 64, 0];
    let wire = make("redstone_wire", &[]);
    command(&mut redstone, &mut grid, at, wire);
    command(
        &mut redstone,
        &mut grid,
        [0, 64, 1],
        make("redstone_block", &[]),
    );
    assert_eq!(power_of_wire(grid.state(at)), 15);
    tick(&mut redstone, &mut grid, 1);
    // A command works the sides out before it sets the wire.
    let dark = with_wire_shape(wire, 0, &grid, at).unwrap();
    command(&mut redstone, &mut grid, at, dark);
    assert_eq!(power_of_wire(grid.state(at)), 0);
    command(&mut redstone, &mut grid, [1, 64, 0], make("stone", &[]));
    assert_eq!(power_of_wire(grid.state(at)), 15);
}

#[test]
fn a_rail_in_the_air_stays_until_it_is_told() {
    let mut grid = Grid::new();
    let mut redstone = Redstone::default();
    let rail = [0, 64, 0];
    grid.add([0, 63, 0], AIR);
    grid.add(rail, make("rail", &[]));
    tick(&mut redstone, &mut grid, 2);
    assert_ne!(grid.state(rail), AIR, "nothing told it");
    command(&mut redstone, &mut grid, [1, 64, 0], make("stone", &[]));
    assert_eq!(grid.state(rail), AIR);
}

#[test]
fn an_observer_sees_a_shape_that_changed_beside_it() {
    let mut grid = Grid::new();
    let mut redstone = Redstone::default();
    let at = [0, 64, 0];
    grid.add(at, observer("east"));
    redstone.shapes_changed(&grid, &[[1, 64, 0]]);
    tick(&mut redstone, &mut grid, 2);
    assert!(property_bool(grid.state(at), "powered"));
}

#[test]
fn a_wire_never_sees_another_one_that_could_not_stay() {
    let mut grid = Grid::new();
    let mut redstone = Redstone::default();
    let at = [0, 64, 0];
    let dot = make(
        "redstone_wire",
        &[
            ("north", "none"),
            ("south", "none"),
            ("east", "none"),
            ("west", "none"),
        ],
    );
    grid.add(at, dot);
    let beside = [1, 64, 0];
    grid.add(beside, AIR);
    redstone.set_by_command(beside, Some(AIR));
    redstone.was_there(beside, make("redstone_wire", &[]));
    redstone.settle(&mut grid, &[beside]);
    assert_eq!(grid.state(at), dot);
}
