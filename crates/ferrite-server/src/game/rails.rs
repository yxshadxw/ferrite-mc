//! How rails turn towards each other (`RailState`): a rail that is placed joins the ends of up to
//! two others, and those turn to it.

use ferrite_data::blocks;
use ferrite_math::Direction;

use super::blocks::{property, with_props};

type Pos = [i32; 3];

/// North, south, west and east, as in the lists below.
const SIDES: [Direction; 4] = [
    Direction::North,
    Direction::South,
    Direction::West,
    Direction::East,
];
const NORTH: usize = 0;
const SOUTH: usize = 1;
const WEST: usize = 2;
const EAST: usize = 3;

/// The curves with their two ends, in the order in which an unpowered junction takes the last one
/// that is possible and a powered one the first.
const CURVES: [(&str, usize, usize); 4] = [
    ("north_west", NORTH, WEST),
    ("north_east", NORTH, EAST),
    ("south_west", SOUTH, WEST),
    ("south_east", SOUTH, EAST),
];

pub(super) fn is_rail(state: u16) -> bool {
    blocks::state(state)
        .is_some_and(|(name, _)| ferrite_data::tags::contains("block", "rails", name))
}

/// The powered kinds do not curve.
fn is_straight(state: u16) -> bool {
    !blocks::state(state).is_some_and(|(name, _)| name == "minecraft:rail")
}

fn beside(pos: Pos, side: Direction) -> Pos {
    let (x, y, z) = side.step();
    [pos[0] + x, pos[1] + y, pos[2] + z]
}

fn above(pos: Pos) -> Pos {
    beside(pos, Direction::Up)
}

fn same_column(a: Pos, b: Pos) -> bool {
    a[0] == b[0] && a[2] == b[2]
}

/// The two cells a rail of this shape leads to.
fn ends(pos: Pos, shape: &str) -> Vec<Pos> {
    let [north, south, west, east] = SIDES.map(|side| beside(pos, side));
    let ends = match shape {
        "east_west" => [west, east],
        "ascending_east" => [west, above(east)],
        "ascending_west" => [above(west), east],
        "ascending_north" => [above(north), south],
        "ascending_south" => [north, above(south)],
        "south_east" => [east, south],
        "south_west" => [west, south],
        "north_west" => [west, north],
        "north_east" => [east, north],
        _ => [north, south],
    };
    ends.to_vec()
}

struct Rail {
    pos: Pos,
    state: u16,
    links: Vec<Pos>,
}

struct Track<R> {
    read: R,
    /// What was changed, the latest last.
    edits: Vec<(Pos, u16)>,
}

impl<R: Fn(Pos) -> Option<u16>> Track<R> {
    fn state(&self, pos: Pos) -> Option<u16> {
        let edited = self.edits.iter().rev().find(|(at, _)| *at == pos);
        edited.map(|&(_, state)| state).or_else(|| (self.read)(pos))
    }

    fn holds_rail(&self, pos: Pos) -> bool {
        self.state(pos).is_some_and(is_rail)
    }

    /// The rail at `pos`, or else one step above or below.
    fn rail(&self, pos: Pos) -> Option<Rail> {
        [pos, above(pos), beside(pos, Direction::Down)]
            .into_iter()
            .find_map(|pos| {
                let state = self.state(pos).filter(|&state| is_rail(state))?;
                let links = ends(pos, property(state, "shape").unwrap_or("north_south"));
                Some(Rail { pos, state, links })
            })
    }

    /// Leaves only the ends at which a rail leads back.
    fn joined(&self, mut rail: Rail) -> Rail {
        rail.links = (rail.links.iter())
            .filter_map(|&end| {
                let other = self.rail(end)?;
                leads_to(&other, rail.pos).then_some(other.pos)
            })
            .collect();
        rail
    }

    /// The rail at `end` if it leads to `pos` or has an end left for it.
    fn open_rail(&self, end: Pos, pos: Pos) -> Option<Rail> {
        let rail = self.joined(self.rail(end)?);
        (leads_to(&rail, pos) || rail.links.len() != 2).then_some(rail)
    }

    /// A straight track climbs to a rail one step up at one of its ends.
    fn climbing(&self, pos: Pos, shape: &'static str) -> &'static str {
        let up = |side| self.holds_rail(above(beside(pos, side)));
        match shape {
            "north_south" if up(Direction::South) => "ascending_south",
            "north_south" if up(Direction::North) => "ascending_north",
            "east_west" if up(Direction::West) => "ascending_west",
            "east_west" if up(Direction::East) => "ascending_east",
            _ => shape,
        }
    }

    fn turn(&mut self, pos: Pos, state: u16, shape: &str) {
        if let Some(next) = with_props(state, &[("shape", shape)])
            && self.state(pos) != Some(next)
        {
            self.edits.push((pos, next));
        }
    }

    /// `rail` turns so that it leads to `pos` too.
    fn lead(&mut self, mut rail: Rail, pos: Pos) {
        rail.links.push(pos);
        let open = SIDES.map(|side| {
            let end = beside(rail.pos, side);
            rail.links.iter().any(|&link| same_column(link, end))
        });
        let mut shape = None;
        if open[NORTH] || open[SOUTH] {
            shape = Some("north_south");
        }
        if open[WEST] || open[EAST] {
            shape = Some("east_west");
        }
        if !is_straight(rail.state)
            && let Some((curve, ..)) = curve_between(open)
        {
            shape = Some(curve);
        }
        let shape = self.climbing(rail.pos, shape.unwrap_or("north_south"));
        self.turn(rail.pos, rail.state, shape);
    }
}

fn leads_to(rail: &Rail, pos: Pos) -> bool {
    rail.links.iter().any(|&link| same_column(link, pos))
}

/// The curve whose two ends are the only open ones.
fn curve_between(open: [bool; 4]) -> Option<(&'static str, usize, usize)> {
    CURVES
        .into_iter()
        .find(|&(_, a, b)| (0..4).all(|side| open[side] == (side == a || side == b)))
}

/// `BaseRailBlock.updateDir`: the rail at `pos` turns towards those around it, and those to it.
/// The blocks to write, in that order. A rail that was just placed (`placed`) makes them turn even
/// if it stays as it is.
pub(super) fn connect(
    read: impl Fn(Pos) -> Option<u16>,
    pos: Pos,
    powered: bool,
    placed: bool,
) -> Vec<(Pos, u16)> {
    let mut track = Track {
        read,
        edits: Vec::new(),
    };
    let Some(state) = track.state(pos).filter(|&state| is_rail(state)) else {
        return Vec::new();
    };
    let open = SIDES.map(|side| track.open_rail(beside(pos, side), pos).is_some());
    let along = open[NORTH] || open[SOUTH];
    let across = open[WEST] || open[EAST];
    let mut shape = match (along, across) {
        (true, false) => Some("north_south"),
        (false, true) => Some("east_west"),
        _ => None,
    };
    if !is_straight(state) && along && across {
        let mut possible = CURVES
            .into_iter()
            .filter(|&(_, a, b)| open[a] && open[b])
            .map(|(curve, ..)| curve);
        shape = curve_between(open).map(|(curve, ..)| curve).or_else(|| {
            if powered {
                possible.next()
            } else {
                possible.next_back()
            }
        });
    }
    let own = property(state, "shape").unwrap_or("north_south");
    let shape = match shape {
        Some(shape) => track.climbing(pos, shape),
        None if along => track.climbing(pos, own),
        None => own,
    };
    let before = track.edits.len();
    track.turn(pos, state, shape);
    if placed || track.edits.len() != before {
        for end in ends(pos, shape) {
            if let Some(rail) = track.open_rail(end, pos) {
                track.lead(rail, pos);
            }
        }
    }
    track.edits
}

/// `RailBlock.updateState`: a junction of three switches when something that sends power changes
/// beside it.
pub(super) fn switches(read: impl Fn(Pos) -> Option<u16>, pos: Pos) -> bool {
    let rail = |at| read(at).is_some_and(is_rail);
    let sides = SIDES
        .into_iter()
        .map(|side| beside(pos, side))
        .filter(|&at| rail(at) || rail(above(at)) || rail(beside(at, Direction::Down)));
    sides.count() == 3
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn rail(kind: &str, shape: &str) -> u16 {
        let state = blocks::default_state(kind).unwrap();
        with_props(state, &[("shape", shape)]).unwrap()
    }

    #[derive(Default)]
    struct Ground(HashMap<Pos, u16>);

    impl Ground {
        /// Puts a rail down as a player who looks north does.
        fn lay(&mut self, pos: Pos, kind: &str) {
            self.0.insert(pos, rail(kind, "north_south"));
            self.turn(pos, false, true);
        }

        fn turn(&mut self, pos: Pos, powered: bool, placed: bool) {
            for (at, state) in connect(
                |at| Some(self.0.get(&at).copied().unwrap_or(0)),
                pos,
                powered,
                placed,
            ) {
                self.0.insert(at, state);
            }
        }

        fn shape(&self, pos: Pos) -> &'static str {
            property(self.0[&pos], "shape").unwrap()
        }
    }

    #[test]
    fn rails_curve_around_a_corner_and_powered_ones_do_not() {
        for (kind, corner) in [("rail", "south_west"), ("powered_rail", "north_south")] {
            let mut ground = Ground::default();
            ground.lay([0, 64, 0], "rail");
            ground.lay([1, 64, 0], kind);
            assert_eq!(ground.shape([0, 64, 0]), "east_west");
            assert_eq!(ground.shape([1, 64, 0]), "east_west");
            ground.lay([1, 64, 1], "rail");
            assert_eq!(
                ground.shape([1, 64, 0]),
                if kind == "rail" { corner } else { "east_west" }
            );
            assert_eq!(ground.shape([1, 64, 1]), "north_south");
        }
    }

    #[test]
    fn a_rail_climbs_to_one_a_step_up() {
        let mut ground = Ground::default();
        ground.lay([0, 65, 0], "rail");
        ground.lay([-1, 64, 0], "rail");
        assert_eq!(ground.shape([-1, 64, 0]), "ascending_east");
        assert_eq!(ground.shape([0, 65, 0]), "east_west");
    }

    #[test]
    fn a_junction_of_three_switches_with_power() {
        let mut ground = Ground::default();
        for at in [[1, 64, 0], [-1, 64, 0], [0, 64, 1]] {
            ground.lay(at, "rail");
        }
        ground.lay([0, 64, 0], "rail");
        let read = |at| Some(ground.0.get(&at).copied().unwrap_or(0));
        assert!(switches(read, [0, 64, 0]));
        assert_eq!(ground.shape([0, 64, 0]), "south_east");
        ground.turn([0, 64, 0], true, false);
        assert_eq!(ground.shape([0, 64, 0]), "south_west");
        ground.turn([0, 64, 0], false, false);
        assert_eq!(ground.shape([0, 64, 0]), "south_east");
    }
}
