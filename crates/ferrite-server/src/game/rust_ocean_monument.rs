//! The ocean monument, written from the behaviour of the 26.3 server (`OceanMonumentPieces`); it
//! contains no Mojang code or assets.
//!
//! The rooms come from the structure's own random when the structure starts; the sponges and the
//! pillars of its rooms use the random of the chunk being decorated, so every piece that touches
//! the chunk has to run in order.

use std::sync::OnceLock;

use ferrite_nbt::Compound;

use super::fortress::{Dir, Legacy};
use super::ore_features::WorldgenRandom;
use super::scattered::{random_direction, replaceable_by_structures, world};
use super::template_place::{Site, mob};
use crate::game::structure_template::parse_state;

const SEA_LEVEL: i32 = 63;

const DOWN: usize = 0;
const UP: usize = 1;
const NORTH: usize = 2;
const SOUTH: usize = 3;
const WEST: usize = 4;
const EAST: usize = 5;

/// Step of each direction, in the order of `Direction`.
const STEPS: [[i32; 3]; 6] = [
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
    [-1, 0, 0],
    [1, 0, 0],
];

/// The blocks of a monument, indexes into [`state`]'s table.
#[derive(Clone, Copy)]
struct Material(usize);

const BRICKS: Material = Material(0);
const PLAIN: Material = Material(1);
const DARK: Material = Material(2);
const LANTERN: Material = Material(3);
const GOLD_BLOCK: Material = Material(4);
const WET_SPONGE: Material = Material(5);
const WATER: Material = Material(6);
const AIR: Material = Material(7);

fn state(material: Material) -> u16 {
    static STATES: OnceLock<[u16; 8]> = OnceLock::new();
    STATES.get_or_init(|| {
        [
            "prismarine_bricks",
            "prismarine",
            "dark_prismarine",
            "sea_lantern",
            "gold_block",
            "wet_sponge",
            "water",
            "air",
        ]
        .map(|name| parse_state(&format!("minecraft:{name}")).expect("a vanilla block"))
    })[material.0]
}

/// One cell of the 5×5×3 grid of rooms; the wings and the roof have cells of their own.
struct Room {
    index: i32,
    linked: [Option<usize>; 6],
    open: [bool; 6],
    claimed: bool,
    source: bool,
    scanned: i32,
}

struct Rooms(Vec<Room>);

impl Rooms {
    fn add(&mut self, index: i32) -> usize {
        self.0.push(Room {
            index,
            linked: [None; 6],
            open: [false; 6],
            claimed: false,
            source: false,
            scanned: 0,
        });
        self.0.len() - 1
    }

    fn connect(&mut self, from: usize, side: usize, to: usize) {
        self.0[from].linked[side] = Some(to);
        self.0[to].linked[side ^ 1] = Some(from);
    }

    fn open(&self, room: usize, side: usize) -> bool {
        self.0[room].open[side]
    }

    fn linked(&self, room: usize, side: usize) -> bool {
        self.0[room].linked[side].is_some()
    }

    /// The room next to `room`, which the caller knows to exist.
    fn link(&self, room: usize, side: usize) -> usize {
        self.0[room].linked[side].expect("a room next to this one")
    }

    /// Whether `room` opens to a neighbour no piece has taken yet.
    fn leads_to_free(&self, room: usize, side: usize) -> bool {
        self.open(room, side) && !self.0[self.link(room, side)].claimed
    }

    fn open_links(&mut self, room: usize) {
        let room = &mut self.0[room];
        room.open = room.linked.map(|other| other.is_some());
    }

    /// `RoomDefinition.findSource`: whether open doors lead from `room` to the entrance.
    fn reaches_source(&mut self, room: usize, scan: i32) -> bool {
        if self.0[room].source {
            return true;
        }
        self.0[room].scanned = scan;
        for side in 0..6 {
            if let Some(other) = self.0[room].linked[side]
                && self.open(room, side)
                && self.0[other].scanned != scan
                && self.reaches_source(other, scan)
            {
                return true;
            }
        }
        false
    }

    /// `MonumentBuilding.generateRoomGraph`: the rooms in the order they are built, the entrance
    /// and the core.
    fn generate(random: &mut Legacy) -> (Self, Vec<usize>, usize, usize) {
        let mut rooms = Self(Vec::with_capacity(51));
        let mut grid = [None; 75];
        let cell = |x: i32, y: i32, z: i32| (y * 25 + z * 5 + x) as usize;
        for (columns, y, depth) in [(0..5, 0, 4), (0..5, 1, 4), (1..4, 2, 2)] {
            for x in columns {
                for z in 0..depth {
                    let at = cell(x, y, z);
                    grid[at] = Some(rooms.add(at as i32));
                }
            }
        }
        for x in 0..5 {
            for z in 0..5 {
                for y in 0..3 {
                    let Some(from) = grid[cell(x, y, z)] else {
                        continue;
                    };
                    for (side, [dx, dy, dz]) in STEPS.into_iter().enumerate() {
                        let (nx, ny, nz) = (x + dx, y + dy, z + dz);
                        if !(0..5).contains(&nx) || !(0..5).contains(&nz) || !(0..3).contains(&ny) {
                            continue;
                        }
                        if let Some(to) = grid[cell(nx, ny, nz)] {
                            // The grid's z axis points north.
                            rooms.connect(from, if dz == 0 { side } else { side ^ 1 }, to);
                        }
                    }
                }
            }
        }
        let at = |x, y, z| grid[cell(x, y, z)].expect("a room of the grid");
        let [roof, left_wing, right_wing] = [1003, 1001, 1002].map(|index| rooms.add(index));
        rooms.connect(at(2, 2, 0), UP, roof);
        rooms.connect(at(0, 1, 0), SOUTH, left_wing);
        rooms.connect(at(4, 1, 0), SOUTH, right_wing);
        for special in [roof, left_wing, right_wing] {
            rooms.0[special].claimed = true;
        }
        let source = at(2, 0, 0);
        rooms.0[source].source = true;
        let core = at(random.next_int(4), 0, 2);
        let east = rooms.link(core, EAST);
        for room in [core, east, rooms.link(core, NORTH), rooms.link(east, NORTH)] {
            let above = rooms.link(room, UP);
            rooms.0[room].claimed = true;
            rooms.0[above].claimed = true;
        }
        let mut order: Vec<usize> = grid.into_iter().flatten().collect();
        for &room in &order {
            rooms.open_links(room);
        }
        rooms.open_links(roof);
        for left in (2..=order.len()).rev() {
            order.swap(left - 1, random.next_int(left as i32) as usize);
        }
        // Close up to two doors of every room as long as both sides still reach the entrance.
        let mut scan = 1;
        for &room in &order {
            let mut closed = 0;
            for _ in 0..5 {
                if closed == 2 {
                    break;
                }
                let side = random.next_int(6) as usize;
                if !rooms.open(room, side) {
                    continue;
                }
                let other = rooms.link(room, side);
                rooms.0[room].open[side] = false;
                rooms.0[other].open[side ^ 1] = false;
                scan += 2;
                if rooms.reaches_source(room, scan - 2) && rooms.reaches_source(other, scan - 1) {
                    closed += 1;
                } else {
                    rooms.0[room].open[side] = true;
                    rooms.0[other].open[side ^ 1] = true;
                }
            }
        }
        order.extend([roof, left_wing, right_wing]);
        (rooms, order, source, core)
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Entry,
    Core,
    DoubleX,
    DoubleXY,
    DoubleY,
    DoubleYZ,
    DoubleZ,
    Simple(i32),
    SimpleTop,
}

/// What a piece builds: a room, a wing with one of two designs, or the penthouse.
enum Part {
    Room(Kind, usize),
    Wing(i32),
    Penthouse,
}

/// The pieces of the monument of one chunk.
struct Monument {
    bounds: [i32; 6],
    dir: Dir,
    rooms: Rooms,
    pieces: Vec<([i32; 6], Part)>,
}

impl Monument {
    fn new(world_seed: u64, chunk_x: i32, chunk_z: i32) -> Self {
        let mut random = Legacy::large_feature_seed(world_seed as i64, chunk_x, chunk_z);
        let dir = random_direction(&mut random);
        let (x, z) = (chunk_x * 16 - 29, chunk_z * 16 - 29);
        let bounds = [x, 39, z, x + 57, 61, z + 57];
        let (mut rooms, order, source, core) = Rooms::generate(&mut random);
        rooms.0[source].claimed = true;
        let mut parts = vec![(Kind::Entry, source), (Kind::Core, core)];
        for room in order {
            if rooms.0[room].claimed {
                continue;
            }
            parts.push((rooms.fit(room, &mut random), room));
        }
        let [ox, oy, oz] = world(bounds, dir, [9, 0, 22]);
        let mut pieces: Vec<_> = parts
            .into_iter()
            .map(|(kind, room)| {
                let b = room_bounds(kind, rooms.0[room].index, dir);
                (
                    [
                        b[0] + ox,
                        b[1] + oy,
                        b[2] + oz,
                        b[3] + ox,
                        b[4] + oy,
                        b[5] + oz,
                    ],
                    Part::Room(kind, room),
                )
            })
            .collect();
        let corners = |from: [i32; 3], to: [i32; 3]| {
            let a = world(bounds, dir, from);
            let b = world(bounds, dir, to);
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].min(b[2]),
                a[0].max(b[0]),
                a[1].max(b[1]),
                a[2].max(b[2]),
            ]
        };
        let design = random.next(32);
        for (offset, from, to) in [(0, [1, 1, 1], [23, 8, 21]), (1, [34, 1, 1], [56, 8, 21])] {
            pieces.push((
                corners(from, to),
                Part::Wing(design.wrapping_add(offset) & 1),
            ));
        }
        pieces.push((corners([22, 13, 22], [35, 17, 35]), Part::Penthouse));
        Self {
            bounds,
            dir,
            rooms,
            pieces,
        }
    }
}

impl Rooms {
    /// The first `MonumentRoomFitter` that fits, with the rooms it takes marked as claimed.
    fn fit(&mut self, room: usize, random: &mut Legacy) -> Kind {
        let fits_above = |rooms: &Self, side| {
            rooms.leads_to_free(room, side)
                && rooms.leads_to_free(room, UP)
                && rooms.leads_to_free(rooms.link(room, side), UP)
        };
        let (kind, side, above) = if fits_above(self, EAST) {
            (Kind::DoubleXY, Some(EAST), true)
        } else if fits_above(self, NORTH) {
            (Kind::DoubleYZ, Some(NORTH), true)
        } else if self.leads_to_free(room, NORTH) {
            (Kind::DoubleZ, Some(NORTH), false)
        } else if self.leads_to_free(room, EAST) {
            (Kind::DoubleX, Some(EAST), false)
        } else if self.leads_to_free(room, UP) {
            (Kind::DoubleY, None, true)
        } else if [WEST, EAST, NORTH, SOUTH, UP]
            .iter()
            .all(|&side| !self.open(room, side))
        {
            (Kind::SimpleTop, None, false)
        } else {
            (Kind::Simple(random.next_int(3)), None, false)
        };
        for part in [Some(room), side.map(|side| self.link(room, side))]
            .into_iter()
            .flatten()
        {
            self.0[part].claimed = true;
            if above {
                let upper = self.link(part, UP);
                self.0[upper].claimed = true;
            }
        }
        kind
    }
}

/// `OceanMonumentPiece.makeBoundingBox`, relative to the first room.
fn room_bounds(kind: Kind, index: i32, dir: Dir) -> [i32; 6] {
    let (width, height, depth) = match kind {
        Kind::Core => (2, 2, 2),
        Kind::DoubleX => (2, 1, 1),
        Kind::DoubleXY => (2, 2, 1),
        Kind::DoubleY => (1, 2, 1),
        Kind::DoubleYZ => (1, 2, 2),
        Kind::DoubleZ => (1, 1, 2),
        Kind::Entry | Kind::Simple(_) | Kind::SimpleTop => (1, 1, 1),
    };
    let (along_x, y, along_z) = (index % 5 * 8, index / 25 * 4, index / 5 % 5);
    let (forward, backward) = (along_z * 8, -(along_z + depth) * 8 + 1);
    let (x, z, size_x, size_z) = match dir {
        Dir::North => (along_x, backward, width, depth),
        Dir::South => (along_x, forward, width, depth),
        Dir::West => (backward, along_x, depth, width),
        Dir::East => (forward, along_x, depth, width),
    };
    [
        x,
        y,
        z,
        x + size_x * 8 - 1,
        y + height * 4 - 1,
        z + size_z * 8 - 1,
    ]
}

struct Placer<'a, 'b> {
    site: &'a mut Site<'b>,
    random: &'a mut WorldgenRandom,
    bounds: [i32; 6],
    dir: Dir,
    spawned: Vec<Compound>,
}

impl Placer<'_, '_> {
    /// Index of a position in the piece's coordinates, `None` outside the chunk.
    fn index(&self, x: i32, y: i32, z: i32) -> Option<usize> {
        let [x, y, z] = world(self.bounds, self.dir, [x, y, z]);
        let layer = usize::try_from(y - self.site.min_y).ok()?;
        let index = layer * 256 + ((z & 15) * 16 + (x & 15)) as usize;
        ((x >> 4, z >> 4) == self.site.chunk && index < self.site.blocks.len()).then_some(index)
    }

    /// The part of a box, given in the piece's coordinates, that lies in the chunk.
    fn clip(&self, b: [i32; 6]) -> [i32; 6] {
        let from = world(self.bounds, self.dir, [b[0], b[1], b[2]]);
        let to = world(self.bounds, self.dir, [b[3], b[4], b[5]]);
        let (x, z) = (self.site.chunk.0 * 16, self.site.chunk.1 * 16);
        [
            from[0].min(to[0]).max(x),
            from[1],
            from[2].min(to[2]).max(z),
            from[0].max(to[0]).min(x + 15),
            to[1],
            from[2].max(to[2]).min(z + 15),
        ]
    }

    /// Rewrites every block of a box; `pick` gets the block's world height and state.
    fn rewrite(&mut self, b: [i32; 6], pick: impl Fn(i32, u16) -> u16) {
        let b = self.clip(b);
        for y in b[1]..=b[4] {
            for z in b[2]..=b[5] {
                for x in b[0]..=b[3] {
                    let layer = (y - self.site.min_y) as usize;
                    let index = layer * 256 + ((z & 15) * 16 + (x & 15)) as usize;
                    if let Some(block) = self.site.blocks.get_mut(index) {
                        *block = pick(y, *block);
                    }
                }
            }
        }
    }

    fn put(&mut self, material: Material, x: i32, y: i32, z: i32) {
        self.cube([x, y, z, x, y, z], material);
    }

    fn cube(&mut self, b: [i32; 6], material: Material) {
        let state = state(material);
        self.rewrite(b, |_, _| state);
    }

    fn cubes(&mut self, boxes: &[([i32; 6], Material)]) {
        for &(b, material) in boxes {
            self.cube(b, material);
        }
    }

    /// `generateWaterBox`: water below the sea level, air above it; ice stays.
    fn water(&mut self, b: [i32; 6]) {
        let (water, air) = (state(WATER), state(AIR));
        self.rewrite(b, |y, old| {
            let name = super::structure_blocks::block_name(old);
            if matches!(name, "water" | "ice" | "packed_ice" | "blue_ice") {
                old
            } else if y >= SEA_LEVEL {
                air
            } else {
                water
            }
        });
    }

    /// `generateBoxOnFillOnly`: prismarine where the water is.
    fn fill(&mut self, b: [i32; 6]) {
        let (water, plain) = (state(WATER), state(PLAIN));
        self.rewrite(b, |_, old| if old == water { plain } else { old });
    }

    /// `generateDefaultFloor`, with a hole if a door leads down.
    fn floor(&mut self, x: i32, z: i32, open: bool) {
        if !open {
            self.cube([x, 0, z, x + 7, 0, z + 7], PLAIN);
            return;
        }
        self.cubes(&[
            ([x, 0, z, x + 2, 0, z + 7], PLAIN),
            ([x + 5, 0, z, x + 7, 0, z + 7], PLAIN),
            ([x + 3, 0, z, x + 4, 0, z + 2], PLAIN),
            ([x + 3, 0, z + 5, x + 4, 0, z + 7], PLAIN),
            ([x + 3, 0, z + 2, x + 4, 0, z + 2], BRICKS),
            ([x + 3, 0, z + 5, x + 4, 0, z + 5], BRICKS),
            ([x + 2, 0, z + 3, x + 2, 0, z + 4], BRICKS),
            ([x + 5, 0, z + 3, x + 5, 0, z + 4], BRICKS),
        ]);
    }

    /// `StructurePiece.fillColumnDown`.
    fn column_down(&mut self, material: Material, x: i32, y: i32, z: i32) {
        let state = state(material);
        let mut y = y;
        while let Some(index) = self.index(x, y, z) {
            let height = y + self.bounds[1];
            if height <= self.site.min_y + 1 || !replaceable_by_structures(self.site.blocks[index])
            {
                return;
            }
            self.site.blocks[index] = state;
            y -= 1;
        }
    }

    /// `chunkIntersects`: whether the chunk touches this area of the piece.
    fn reaches(&self, x0: i32, z0: i32, x1: i32, z1: i32) -> bool {
        let b = self.clip([x0, 0, z0, x1, 0, z1]);
        b[0] <= b[3] && b[2] <= b[5]
    }

    /// `spawnElder`.
    fn elder(&mut self, x: i32, y: i32, z: i32) {
        if self.index(x, y, z).is_none() {
            return;
        }
        let pos = world(self.bounds, self.dir, [x, y, z]);
        self.spawned.push(mob("minecraft:elder_guardian", pos));
    }
}

/// `MonumentBuilding.postProcess` for one chunk of the monument that starts in
/// `(start_x, start_z)`; returns the elder guardians that spawn in the chunk.
pub(super) fn place(
    site: &mut Site<'_>,
    random: &mut WorldgenRandom,
    world_seed: u64,
    start_x: i32,
    start_z: i32,
) -> Vec<Compound> {
    let monument = Monument::new(world_seed, start_x, start_z);
    let (x, z) = (site.chunk.0 * 16, site.chunk.1 * 16);
    let outside = |bounds: &[i32; 6]| {
        bounds[3] < x || bounds[0] > x + 15 || bounds[5] < z || bounds[2] > z + 15
    };
    // The water around the monument reaches further, but only in the chunks of the monument.
    if outside(&monument.bounds) {
        return Vec::new();
    }
    let mut placer = Placer {
        site,
        random,
        bounds: monument.bounds,
        dir: monument.dir,
        spawned: Vec::new(),
    };
    let p = &mut placer;
    p.water([0, 0, 0, 58, 64 - monument.bounds[1], 58]);
    wing_walls(p, false, 0);
    wing_walls(p, true, 33);
    entrance_arches(p);
    entrance_wall(p);
    roof(p);
    lower_wall(p);
    middle_wall(p);
    upper_wall(p);
    for column in 0..7 {
        for row in 0..7 {
            // Feet along three sides; the entrance side only has the ones at its corners.
            if !(matches!(column, 0 | 6) || row == 6 || row == 0 && column != 3) {
                continue;
            }
            for x in column * 9..column * 9 + 4 {
                for z in row * 9..row * 9 + 4 {
                    p.put(BRICKS, x, 0, z);
                    p.column_down(BRICKS, x, -1, z);
                }
            }
        }
    }
    for i in 0..5 {
        p.water([-1 - i, i * 2, -1 - i, -1 - i, 23, 58 + i]);
        p.water([58 + i, i * 2, -1 - i, 58 + i, 23, 58 + i]);
        p.water([-i, i * 2, -1 - i, 57 + i, 23, -1 - i]);
        p.water([-i, i * 2, 58 + i, 57 + i, 23, 58 + i]);
    }
    let rooms = &monument.rooms;
    for (bounds, part) in &monument.pieces {
        if outside(bounds) {
            continue;
        }
        p.bounds = *bounds;
        match *part {
            Part::Room(Kind::Entry, room) => entry_room(p, rooms, room),
            Part::Room(Kind::Core, _) => core_room(p),
            Part::Room(Kind::DoubleX, room) => double_x_room(p, rooms, room),
            Part::Room(Kind::DoubleXY, room) => double_xy_room(p, rooms, room),
            Part::Room(Kind::DoubleY, room) => double_y_room(p, rooms, room),
            Part::Room(Kind::DoubleYZ, room) => double_yz_room(p, rooms, room),
            Part::Room(Kind::DoubleZ, room) => double_z_room(p, rooms, room),
            Part::Room(Kind::Simple(design), room) => simple_room(p, rooms, room, design),
            Part::Room(Kind::SimpleTop, room) => simple_top_room(p, rooms, room),
            Part::Wing(design) => wing_room(p, design),
            Part::Penthouse => penthouse(p),
        }
    }
    placer.spawned
}

/// `generateWing`.
fn wing_walls(p: &mut Placer<'_, '_>, flipped: bool, left: i32) {
    if p.reaches(left, 0, left + 23, 20) {
        p.cube([left, 0, 0, left + 24, 0, 20], PLAIN);
        p.water([left, 1, 0, left + 24, 10, 20]);
        for v7 in 0..4 {
            p.cubes(&[
                ([left + v7, v7 + 1, v7, left + v7, v7 + 1, 20], BRICKS),
                (
                    [left + v7 + 7, v7 + 5, v7 + 7, left + v7 + 7, v7 + 5, 20],
                    BRICKS,
                ),
                (
                    [left + 17 - v7, v7 + 5, v7 + 7, left + 17 - v7, v7 + 5, 20],
                    BRICKS,
                ),
                (
                    [left + 24 - v7, v7 + 1, v7, left + 24 - v7, v7 + 1, 20],
                    BRICKS,
                ),
                (
                    [left + v7 + 1, v7 + 1, v7, left + 23 - v7, v7 + 1, v7],
                    BRICKS,
                ),
                (
                    [
                        left + v7 + 8,
                        v7 + 5,
                        v7 + 7,
                        left + 16 - v7,
                        v7 + 5,
                        v7 + 7,
                    ],
                    BRICKS,
                ),
            ]);
        }
        p.cubes(&[
            ([left + 4, 4, 4, left + 6, 4, 20], PLAIN),
            ([left + 7, 4, 4, left + 17, 4, 6], PLAIN),
            ([left + 18, 4, 4, left + 20, 4, 20], PLAIN),
            ([left + 11, 8, 11, left + 13, 8, 20], PLAIN),
        ]);
        p.put(BRICKS, left + 12, 9, 12);
        p.put(BRICKS, left + 12, 9, 15);
        p.put(BRICKS, left + 12, 9, 18);
        let (v7, v8) = if flipped {
            (left + 19, left + 5)
        } else {
            (left + 5, left + 19)
        };
        for v9 in (5..=20).rev().step_by(3) {
            p.put(BRICKS, v7, 5, v9);
        }
        for v9 in (7..=19).rev().step_by(3) {
            p.put(BRICKS, v8, 5, v9);
        }
        for v9 in 0..4 {
            let v10 = if flipped {
                left + 7 + v9 * 3
            } else {
                left + 17 - v9 * 3
            };
            p.put(BRICKS, v10, 5, 5);
        }
        p.put(BRICKS, v8, 5, 5);
        p.cubes(&[
            ([left + 11, 1, 12, left + 13, 7, 12], PLAIN),
            ([left + 12, 1, 11, left + 12, 7, 13], PLAIN),
        ]);
    }
}

/// `generateEntranceArchs`.
fn entrance_arches(p: &mut Placer<'_, '_>) {
    if p.reaches(22, 5, 35, 17) {
        p.water([25, 0, 0, 32, 8, 20]);
        for i in 0..4 {
            p.cubes(&[
                ([24, 2, 5 + i * 4, 24, 4, 5 + i * 4], BRICKS),
                ([22, 4, 5 + i * 4, 23, 4, 5 + i * 4], BRICKS),
            ]);
            p.put(BRICKS, 25, 5, 5 + (i * 4));
            p.put(BRICKS, 26, 6, 5 + (i * 4));
            p.put(LANTERN, 26, 5, 5 + (i * 4));
            p.cubes(&[
                ([33, 2, 5 + i * 4, 33, 4, 5 + i * 4], BRICKS),
                ([34, 4, 5 + i * 4, 35, 4, 5 + i * 4], BRICKS),
            ]);
            p.put(BRICKS, 32, 5, 5 + (i * 4));
            p.put(BRICKS, 31, 6, 5 + (i * 4));
            p.put(LANTERN, 31, 5, 5 + (i * 4));
            p.cube([27, 6, 5 + i * 4, 30, 6, 5 + i * 4], PLAIN);
        }
    }
}

/// `generateEntranceWall`.
fn entrance_wall(p: &mut Placer<'_, '_>) {
    if p.reaches(15, 20, 42, 21) {
        p.cube([15, 0, 21, 42, 0, 21], PLAIN);
        p.water([26, 1, 21, 31, 3, 21]);
        p.cubes(&[
            ([21, 12, 21, 36, 12, 21], PLAIN),
            ([17, 11, 21, 40, 11, 21], PLAIN),
            ([16, 10, 21, 41, 10, 21], PLAIN),
            ([15, 7, 21, 42, 9, 21], PLAIN),
            ([16, 6, 21, 41, 6, 21], PLAIN),
            ([17, 5, 21, 40, 5, 21], PLAIN),
            ([21, 4, 21, 36, 4, 21], PLAIN),
            ([22, 3, 21, 26, 3, 21], PLAIN),
            ([31, 3, 21, 35, 3, 21], PLAIN),
            ([23, 2, 21, 25, 2, 21], PLAIN),
            ([32, 2, 21, 34, 2, 21], PLAIN),
            ([28, 4, 20, 29, 4, 21], BRICKS),
        ]);
        p.put(BRICKS, 27, 3, 21);
        p.put(BRICKS, 30, 3, 21);
        p.put(BRICKS, 26, 2, 21);
        p.put(BRICKS, 31, 2, 21);
        p.put(BRICKS, 25, 1, 21);
        p.put(BRICKS, 32, 1, 21);
        for i in 0..7 {
            p.put(DARK, 28 - i, 6 + i, 21);
            p.put(DARK, 29 + i, 6 + i, 21);
        }
        for i in 0..4 {
            p.put(DARK, 28 - i, 9 + i, 21);
            p.put(DARK, 29 + i, 9 + i, 21);
        }
        p.put(DARK, 28, 12, 21);
        p.put(DARK, 29, 12, 21);
        for i in 0..3 {
            p.put(DARK, 22 - i * 2, 8, 21);
            p.put(DARK, 22 - i * 2, 9, 21);
            p.put(DARK, 35 + i * 2, 8, 21);
            p.put(DARK, 35 + i * 2, 9, 21);
        }
        p.water([15, 13, 21, 42, 15, 21]);
        p.water([15, 1, 21, 15, 6, 21]);
        p.water([16, 1, 21, 16, 5, 21]);
        p.water([17, 1, 21, 20, 4, 21]);
        p.water([21, 1, 21, 21, 3, 21]);
        p.water([22, 1, 21, 22, 2, 21]);
        p.water([23, 1, 21, 24, 1, 21]);
        p.water([42, 1, 21, 42, 6, 21]);
        p.water([41, 1, 21, 41, 5, 21]);
        p.water([37, 1, 21, 40, 4, 21]);
        p.water([36, 1, 21, 36, 3, 21]);
        p.water([33, 1, 21, 34, 1, 21]);
        p.water([35, 1, 21, 35, 2, 21]);
    }
}

/// `generateRoofPiece`.
fn roof(p: &mut Placer<'_, '_>) {
    if p.reaches(21, 21, 36, 36) {
        p.cube([21, 0, 22, 36, 0, 36], PLAIN);
        p.water([21, 1, 22, 36, 23, 36]);
        for i in 0..4 {
            p.cubes(&[
                ([21 + i, 13 + i, 21 + i, 36 - i, 13 + i, 21 + i], BRICKS),
                ([21 + i, 13 + i, 36 - i, 36 - i, 13 + i, 36 - i], BRICKS),
                ([21 + i, 13 + i, 22 + i, 21 + i, 13 + i, 35 - i], BRICKS),
                ([36 - i, 13 + i, 22 + i, 36 - i, 13 + i, 35 - i], BRICKS),
            ]);
        }
        p.cubes(&[
            ([25, 16, 25, 32, 16, 32], PLAIN),
            ([25, 17, 25, 25, 19, 25], BRICKS),
            ([32, 17, 25, 32, 19, 25], BRICKS),
            ([25, 17, 32, 25, 19, 32], BRICKS),
            ([32, 17, 32, 32, 19, 32], BRICKS),
        ]);
        p.put(BRICKS, 26, 20, 26);
        p.put(BRICKS, 27, 21, 27);
        p.put(LANTERN, 27, 20, 27);
        p.put(BRICKS, 26, 20, 31);
        p.put(BRICKS, 27, 21, 30);
        p.put(LANTERN, 27, 20, 30);
        p.put(BRICKS, 31, 20, 31);
        p.put(BRICKS, 30, 21, 30);
        p.put(LANTERN, 30, 20, 30);
        p.put(BRICKS, 31, 20, 26);
        p.put(BRICKS, 30, 21, 27);
        p.put(LANTERN, 30, 20, 27);
        p.cubes(&[
            ([28, 21, 27, 29, 21, 27], PLAIN),
            ([27, 21, 28, 27, 21, 29], PLAIN),
            ([28, 21, 30, 29, 21, 30], PLAIN),
            ([30, 21, 28, 30, 21, 29], PLAIN),
        ]);
    }
}

/// `generateLowerWall`.
fn lower_wall(p: &mut Placer<'_, '_>) {
    if p.reaches(0, 21, 6, 58) {
        p.cube([0, 0, 21, 6, 0, 57], PLAIN);
        p.water([0, 1, 21, 6, 7, 57]);
        p.cube([4, 4, 21, 6, 4, 53], PLAIN);
        for i in 0..4 {
            p.cube([i, i + 1, 21, i, i + 1, 57 - i], BRICKS);
        }
        for i in (23..53).step_by(3) {
            p.put(BRICKS, 5, 5, i);
        }
        p.put(BRICKS, 5, 5, 52);
        for i in 0..4 {
            p.cube([i, i + 1, 21, i, i + 1, 57 - i], BRICKS);
        }
        p.cubes(&[([4, 1, 52, 6, 3, 52], PLAIN), ([5, 1, 51, 5, 3, 53], PLAIN)]);
    }
    if p.reaches(51, 21, 58, 58) {
        p.cube([51, 0, 21, 57, 0, 57], PLAIN);
        p.water([51, 1, 21, 57, 7, 57]);
        p.cube([51, 4, 21, 53, 4, 53], PLAIN);
        for i in 0..4 {
            p.cube([57 - i, i + 1, 21, 57 - i, i + 1, 57 - i], BRICKS);
        }
        for i in (23..53).step_by(3) {
            p.put(BRICKS, 52, 5, i);
        }
        p.put(BRICKS, 52, 5, 52);
        p.cubes(&[
            ([51, 1, 52, 53, 3, 52], PLAIN),
            ([52, 1, 51, 52, 3, 53], PLAIN),
        ]);
    }
    if p.reaches(0, 51, 57, 57) {
        p.cube([7, 0, 51, 50, 0, 57], PLAIN);
        p.water([7, 1, 51, 50, 10, 57]);
        for i in 0..4 {
            p.cube([i + 1, i + 1, 57 - i, 56 - i, i + 1, 57 - i], BRICKS);
        }
    }
}

/// `generateMiddleWall`.
fn middle_wall(p: &mut Placer<'_, '_>) {
    if p.reaches(7, 21, 13, 50) {
        p.cube([7, 0, 21, 13, 0, 50], PLAIN);
        p.water([7, 1, 21, 13, 10, 50]);
        p.cube([11, 8, 21, 13, 8, 53], PLAIN);
        for i in 0..4 {
            p.cube([i + 7, i + 5, 21, i + 7, i + 5, 54], BRICKS);
        }
        for i in (21..=45).step_by(3) {
            p.put(BRICKS, 12, 9, i);
        }
    }
    if p.reaches(44, 21, 50, 54) {
        p.cube([44, 0, 21, 50, 0, 50], PLAIN);
        p.water([44, 1, 21, 50, 10, 50]);
        p.cube([44, 8, 21, 46, 8, 53], PLAIN);
        for i in 0..4 {
            p.cube([50 - i, i + 5, 21, 50 - i, i + 5, 54], BRICKS);
        }
        for i in (21..=45).step_by(3) {
            p.put(BRICKS, 45, 9, i);
        }
    }
    if p.reaches(8, 44, 49, 54) {
        p.cube([14, 0, 44, 43, 0, 50], PLAIN);
        p.water([14, 1, 44, 43, 10, 50]);
        for i in (12..=45).step_by(3) {
            p.put(BRICKS, i, 9, 45);
            p.put(BRICKS, i, 9, 52);
            if matches!(i, 12 | 18 | 24 | 33 | 39 | 45) {
                p.put(BRICKS, i, 9, 47);
                p.put(BRICKS, i, 9, 50);
                p.put(BRICKS, i, 10, 45);
                p.put(BRICKS, i, 10, 46);
                p.put(BRICKS, i, 10, 51);
                p.put(BRICKS, i, 10, 52);
                p.put(BRICKS, i, 11, 47);
                p.put(BRICKS, i, 11, 50);
                p.put(BRICKS, i, 12, 48);
                p.put(BRICKS, i, 12, 49);
            }
        }
        for i in 0..3 {
            p.cube([8 + i, 5 + i, 54, 49 - i, 5 + i, 54], PLAIN);
        }
        p.cubes(&[
            ([11, 8, 54, 46, 8, 54], BRICKS),
            ([14, 8, 44, 43, 8, 53], PLAIN),
        ]);
    }
}

/// `generateUpperWall`.
fn upper_wall(p: &mut Placer<'_, '_>) {
    if p.reaches(14, 21, 20, 43) {
        p.cube([14, 0, 21, 20, 0, 43], PLAIN);
        p.water([14, 1, 22, 20, 14, 43]);
        p.cubes(&[
            ([18, 12, 22, 20, 12, 39], PLAIN),
            ([18, 12, 21, 20, 12, 21], BRICKS),
        ]);
        for i in 0..4 {
            p.cube([i + 14, i + 9, 21, i + 14, i + 9, 43 - i], BRICKS);
        }
        for i in (23..=39).step_by(3) {
            p.put(BRICKS, 19, 13, i);
        }
    }
    if p.reaches(37, 21, 43, 43) {
        p.cube([37, 0, 21, 43, 0, 43], PLAIN);
        p.water([37, 1, 22, 43, 14, 43]);
        p.cubes(&[
            ([37, 12, 22, 39, 12, 39], PLAIN),
            ([37, 12, 21, 39, 12, 21], BRICKS),
        ]);
        for i in 0..4 {
            p.cube([43 - i, i + 9, 21, 43 - i, i + 9, 43 - i], BRICKS);
        }
        for i in (23..=39).step_by(3) {
            p.put(BRICKS, 38, 13, i);
        }
    }
    if p.reaches(15, 37, 42, 43) {
        p.cube([21, 0, 37, 36, 0, 43], PLAIN);
        p.water([21, 1, 37, 36, 14, 43]);
        p.cube([21, 12, 37, 36, 12, 39], PLAIN);
        for i in 0..4 {
            p.cube([15 + i, i + 9, 43 - i, 42 - i, i + 9, 43 - i], BRICKS);
        }
        for i in (21..=36).step_by(3) {
            p.put(BRICKS, i, 13, 38);
        }
    }
}

/// `OceanMonumentEntryRoom`.
fn entry_room(p: &mut Placer<'_, '_>, rooms: &Rooms, own: usize) {
    p.cubes(&[
        ([0, 3, 0, 2, 3, 7], BRICKS),
        ([5, 3, 0, 7, 3, 7], BRICKS),
        ([0, 2, 0, 1, 2, 7], BRICKS),
        ([6, 2, 0, 7, 2, 7], BRICKS),
        ([0, 1, 0, 0, 1, 7], BRICKS),
        ([7, 1, 0, 7, 1, 7], BRICKS),
        ([0, 1, 7, 7, 3, 7], BRICKS),
        ([1, 1, 0, 2, 3, 0], BRICKS),
        ([5, 1, 0, 6, 3, 0], BRICKS),
    ]);
    if rooms.open(own, NORTH) {
        p.water([3, 1, 7, 4, 2, 7]);
    }
    if rooms.open(own, WEST) {
        p.water([0, 1, 3, 1, 2, 4]);
    }
    if rooms.open(own, EAST) {
        p.water([6, 1, 3, 7, 2, 4]);
    }
}

/// `OceanMonumentCoreRoom`.
fn core_room(p: &mut Placer<'_, '_>) {
    p.fill([1, 8, 0, 14, 8, 14]);
    p.cubes(&[
        ([0, 7, 0, 0, 7, 15], BRICKS),
        ([15, 7, 0, 15, 7, 15], BRICKS),
        ([1, 7, 0, 15, 7, 0], BRICKS),
        ([1, 7, 15, 14, 7, 15], BRICKS),
    ]);
    for v8 in 1..=6 {
        let v9 = if matches!(v8, 2 | 6) { PLAIN } else { BRICKS };
        for v10 in (0..=15).step_by(15) {
            p.cubes(&[
                ([v10, v8, 0, v10, v8, 1], v9),
                ([v10, v8, 6, v10, v8, 9], v9),
                ([v10, v8, 14, v10, v8, 15], v9),
            ]);
        }
        p.cubes(&[
            ([1, v8, 0, 1, v8, 0], v9),
            ([6, v8, 0, 9, v8, 0], v9),
            ([14, v8, 0, 14, v8, 0], v9),
            ([1, v8, 15, 14, v8, 15], v9),
        ]);
    }
    p.cubes(&[([6, 3, 6, 9, 6, 9], DARK), ([7, 4, 7, 8, 5, 8], GOLD_BLOCK)]);
    for v8 in (3..=6).step_by(3) {
        for v9 in (6..=9).step_by(3) {
            p.put(LANTERN, v9, v8, 6);
            p.put(LANTERN, v9, v8, 9);
        }
    }
    p.cubes(&[
        ([5, 1, 6, 5, 2, 6], BRICKS),
        ([5, 1, 9, 5, 2, 9], BRICKS),
        ([10, 1, 6, 10, 2, 6], BRICKS),
        ([10, 1, 9, 10, 2, 9], BRICKS),
        ([6, 1, 5, 6, 2, 5], BRICKS),
        ([9, 1, 5, 9, 2, 5], BRICKS),
        ([6, 1, 10, 6, 2, 10], BRICKS),
        ([9, 1, 10, 9, 2, 10], BRICKS),
        ([5, 2, 5, 5, 6, 5], BRICKS),
        ([5, 2, 10, 5, 6, 10], BRICKS),
        ([10, 2, 5, 10, 6, 5], BRICKS),
        ([10, 2, 10, 10, 6, 10], BRICKS),
        ([5, 7, 1, 5, 7, 6], BRICKS),
        ([10, 7, 1, 10, 7, 6], BRICKS),
        ([5, 7, 9, 5, 7, 14], BRICKS),
        ([10, 7, 9, 10, 7, 14], BRICKS),
        ([1, 7, 5, 6, 7, 5], BRICKS),
        ([1, 7, 10, 6, 7, 10], BRICKS),
        ([9, 7, 5, 14, 7, 5], BRICKS),
        ([9, 7, 10, 14, 7, 10], BRICKS),
        ([2, 1, 2, 2, 1, 3], BRICKS),
        ([3, 1, 2, 3, 1, 2], BRICKS),
        ([13, 1, 2, 13, 1, 3], BRICKS),
        ([12, 1, 2, 12, 1, 2], BRICKS),
        ([2, 1, 12, 2, 1, 13], BRICKS),
        ([3, 1, 13, 3, 1, 13], BRICKS),
        ([13, 1, 12, 13, 1, 13], BRICKS),
        ([12, 1, 13, 12, 1, 13], BRICKS),
    ]);
}

/// `OceanMonumentDoubleXRoom`.
fn double_x_room(p: &mut Placer<'_, '_>, rooms: &Rooms, own: usize) {
    let east = rooms.link(own, EAST);
    if rooms.0[own].index >= 25 {
        p.floor(8, 0, rooms.open(east, DOWN));
        p.floor(0, 0, rooms.open(own, DOWN));
    }
    if !rooms.linked(own, UP) {
        p.fill([1, 4, 1, 7, 4, 6]);
    }
    if !rooms.linked(east, UP) {
        p.fill([8, 4, 1, 14, 4, 6]);
    }
    p.cubes(&[
        ([0, 3, 0, 0, 3, 7], BRICKS),
        ([15, 3, 0, 15, 3, 7], BRICKS),
        ([1, 3, 0, 15, 3, 0], BRICKS),
        ([1, 3, 7, 14, 3, 7], BRICKS),
        ([0, 2, 0, 0, 2, 7], PLAIN),
        ([15, 2, 0, 15, 2, 7], PLAIN),
        ([1, 2, 0, 15, 2, 0], PLAIN),
        ([1, 2, 7, 14, 2, 7], PLAIN),
        ([0, 1, 0, 0, 1, 7], BRICKS),
        ([15, 1, 0, 15, 1, 7], BRICKS),
        ([1, 1, 0, 15, 1, 0], BRICKS),
        ([1, 1, 7, 14, 1, 7], BRICKS),
        ([5, 1, 0, 10, 1, 4], BRICKS),
        ([6, 2, 0, 9, 2, 3], PLAIN),
        ([5, 3, 0, 10, 3, 4], BRICKS),
    ]);
    p.put(LANTERN, 6, 2, 3);
    p.put(LANTERN, 9, 2, 3);
    if rooms.open(own, SOUTH) {
        p.water([3, 1, 0, 4, 2, 0]);
    }
    if rooms.open(own, NORTH) {
        p.water([3, 1, 7, 4, 2, 7]);
    }
    if rooms.open(own, WEST) {
        p.water([0, 1, 3, 0, 2, 4]);
    }
    if rooms.open(east, SOUTH) {
        p.water([11, 1, 0, 12, 2, 0]);
    }
    if rooms.open(east, NORTH) {
        p.water([11, 1, 7, 12, 2, 7]);
    }
    if rooms.open(east, EAST) {
        p.water([15, 1, 3, 15, 2, 4]);
    }
}

/// `OceanMonumentDoubleXYRoom`.
fn double_xy_room(p: &mut Placer<'_, '_>, rooms: &Rooms, own: usize) {
    let east = rooms.link(own, EAST);
    let up = rooms.link(own, UP);
    let east_up = rooms.link(east, UP);
    if rooms.0[own].index >= 25 {
        p.floor(8, 0, rooms.open(east, DOWN));
        p.floor(0, 0, rooms.open(own, DOWN));
    }
    if !rooms.linked(up, UP) {
        p.fill([1, 8, 1, 7, 8, 6]);
    }
    if !rooms.linked(east_up, UP) {
        p.fill([8, 8, 1, 14, 8, 6]);
    }
    for v12 in 1..=7 {
        let v13 = if matches!(v12, 2 | 6) { PLAIN } else { BRICKS };
        p.cubes(&[
            ([0, v12, 0, 0, v12, 7], v13),
            ([15, v12, 0, 15, v12, 7], v13),
            ([1, v12, 0, 15, v12, 0], v13),
            ([1, v12, 7, 14, v12, 7], v13),
        ]);
    }
    p.cubes(&[
        ([2, 1, 3, 2, 7, 4], BRICKS),
        ([3, 1, 2, 4, 7, 2], BRICKS),
        ([3, 1, 5, 4, 7, 5], BRICKS),
        ([13, 1, 3, 13, 7, 4], BRICKS),
        ([11, 1, 2, 12, 7, 2], BRICKS),
        ([11, 1, 5, 12, 7, 5], BRICKS),
        ([5, 1, 3, 5, 3, 4], BRICKS),
        ([10, 1, 3, 10, 3, 4], BRICKS),
        ([5, 7, 2, 10, 7, 5], BRICKS),
        ([5, 5, 2, 5, 7, 2], BRICKS),
        ([10, 5, 2, 10, 7, 2], BRICKS),
        ([5, 5, 5, 5, 7, 5], BRICKS),
        ([10, 5, 5, 10, 7, 5], BRICKS),
    ]);
    p.put(BRICKS, 6, 6, 2);
    p.put(BRICKS, 9, 6, 2);
    p.put(BRICKS, 6, 6, 5);
    p.put(BRICKS, 9, 6, 5);
    p.cubes(&[([5, 4, 3, 6, 4, 4], BRICKS), ([9, 4, 3, 10, 4, 4], BRICKS)]);
    p.put(LANTERN, 5, 4, 2);
    p.put(LANTERN, 5, 4, 5);
    p.put(LANTERN, 10, 4, 2);
    p.put(LANTERN, 10, 4, 5);
    if rooms.open(own, SOUTH) {
        p.water([3, 1, 0, 4, 2, 0]);
    }
    if rooms.open(own, NORTH) {
        p.water([3, 1, 7, 4, 2, 7]);
    }
    if rooms.open(own, WEST) {
        p.water([0, 1, 3, 0, 2, 4]);
    }
    if rooms.open(east, SOUTH) {
        p.water([11, 1, 0, 12, 2, 0]);
    }
    if rooms.open(east, NORTH) {
        p.water([11, 1, 7, 12, 2, 7]);
    }
    if rooms.open(east, EAST) {
        p.water([15, 1, 3, 15, 2, 4]);
    }
    if rooms.open(up, SOUTH) {
        p.water([3, 5, 0, 4, 6, 0]);
    }
    if rooms.open(up, NORTH) {
        p.water([3, 5, 7, 4, 6, 7]);
    }
    if rooms.open(up, WEST) {
        p.water([0, 5, 3, 0, 6, 4]);
    }
    if rooms.open(east_up, SOUTH) {
        p.water([11, 5, 0, 12, 6, 0]);
    }
    if rooms.open(east_up, NORTH) {
        p.water([11, 5, 7, 12, 6, 7]);
    }
    if rooms.open(east_up, EAST) {
        p.water([15, 5, 3, 15, 6, 4]);
    }
}

/// `OceanMonumentDoubleYRoom`.
fn double_y_room(p: &mut Placer<'_, '_>, rooms: &Rooms, own: usize) {
    if rooms.0[own].index >= 25 {
        p.floor(0, 0, rooms.open(own, DOWN));
    }
    let v8 = rooms.link(own, UP);
    if !rooms.linked(v8, UP) {
        p.fill([1, 8, 1, 6, 8, 6]);
    }
    p.cubes(&[
        ([0, 4, 0, 0, 4, 7], BRICKS),
        ([7, 4, 0, 7, 4, 7], BRICKS),
        ([1, 4, 0, 6, 4, 0], BRICKS),
        ([1, 4, 7, 6, 4, 7], BRICKS),
        ([2, 4, 1, 2, 4, 2], BRICKS),
        ([1, 4, 2, 1, 4, 2], BRICKS),
        ([5, 4, 1, 5, 4, 2], BRICKS),
        ([6, 4, 2, 6, 4, 2], BRICKS),
        ([2, 4, 5, 2, 4, 6], BRICKS),
        ([1, 4, 5, 1, 4, 5], BRICKS),
        ([5, 4, 5, 5, 4, 6], BRICKS),
        ([6, 4, 5, 6, 4, 5], BRICKS),
    ]);
    for (v9, v10) in [(own, 1), (v8, 5)] {
        if rooms.open(v9, SOUTH) {
            p.cubes(&[
                ([2, v10, 0, 2, v10 + 2, 0], BRICKS),
                ([5, v10, 0, 5, v10 + 2, 0], BRICKS),
                ([3, v10 + 2, 0, 4, v10 + 2, 0], BRICKS),
            ]);
        } else {
            p.cubes(&[
                ([0, v10, 0, 7, v10 + 2, 0], BRICKS),
                ([0, v10 + 1, 0, 7, v10 + 1, 0], PLAIN),
            ]);
        }
        if rooms.open(v9, NORTH) {
            p.cubes(&[
                ([2, v10, 7, 2, v10 + 2, 7], BRICKS),
                ([5, v10, 7, 5, v10 + 2, 7], BRICKS),
                ([3, v10 + 2, 7, 4, v10 + 2, 7], BRICKS),
            ]);
        } else {
            p.cubes(&[
                ([0, v10, 7, 7, v10 + 2, 7], BRICKS),
                ([0, v10 + 1, 7, 7, v10 + 1, 7], PLAIN),
            ]);
        }
        if rooms.open(v9, WEST) {
            p.cubes(&[
                ([0, v10, 2, 0, v10 + 2, 2], BRICKS),
                ([0, v10, 5, 0, v10 + 2, 5], BRICKS),
                ([0, v10 + 2, 3, 0, v10 + 2, 4], BRICKS),
            ]);
        } else {
            p.cubes(&[
                ([0, v10, 0, 0, v10 + 2, 7], BRICKS),
                ([0, v10 + 1, 0, 0, v10 + 1, 7], PLAIN),
            ]);
        }
        if rooms.open(v9, EAST) {
            p.cubes(&[
                ([7, v10, 2, 7, v10 + 2, 2], BRICKS),
                ([7, v10, 5, 7, v10 + 2, 5], BRICKS),
                ([7, v10 + 2, 3, 7, v10 + 2, 4], BRICKS),
            ]);
        } else {
            p.cubes(&[
                ([7, v10, 0, 7, v10 + 2, 7], BRICKS),
                ([7, v10 + 1, 0, 7, v10 + 1, 7], PLAIN),
            ]);
        }
    }
}

/// `OceanMonumentDoubleYZRoom`.
fn double_yz_room(p: &mut Placer<'_, '_>, rooms: &Rooms, own: usize) {
    let north = rooms.link(own, NORTH);
    let north_up = rooms.link(north, UP);
    let up = rooms.link(own, UP);
    if rooms.0[own].index >= 25 {
        p.floor(0, 8, rooms.open(north, DOWN));
        p.floor(0, 0, rooms.open(own, DOWN));
    }
    if !rooms.linked(up, UP) {
        p.fill([1, 8, 1, 6, 8, 7]);
    }
    if !rooms.linked(north_up, UP) {
        p.fill([1, 8, 8, 6, 8, 14]);
    }
    for v12 in 1..=7 {
        let v13 = if matches!(v12, 2 | 6) { PLAIN } else { BRICKS };
        p.cubes(&[
            ([0, v12, 0, 0, v12, 15], v13),
            ([7, v12, 0, 7, v12, 15], v13),
            ([1, v12, 0, 6, v12, 0], v13),
            ([1, v12, 15, 6, v12, 15], v13),
        ]);
    }
    for v12 in 1..=7 {
        let v13 = if matches!(v12, 2 | 6) { LANTERN } else { DARK };
        p.cube([3, v12, 7, 4, v12, 8], v13);
    }
    if rooms.open(own, SOUTH) {
        p.water([3, 1, 0, 4, 2, 0]);
    }
    if rooms.open(own, EAST) {
        p.water([7, 1, 3, 7, 2, 4]);
    }
    if rooms.open(own, WEST) {
        p.water([0, 1, 3, 0, 2, 4]);
    }
    if rooms.open(north, NORTH) {
        p.water([3, 1, 15, 4, 2, 15]);
    }
    if rooms.open(north, WEST) {
        p.water([0, 1, 11, 0, 2, 12]);
    }
    if rooms.open(north, EAST) {
        p.water([7, 1, 11, 7, 2, 12]);
    }
    if rooms.open(up, SOUTH) {
        p.water([3, 5, 0, 4, 6, 0]);
    }
    if rooms.open(up, EAST) {
        p.water([7, 5, 3, 7, 6, 4]);
        p.cubes(&[
            ([5, 4, 2, 6, 4, 5], BRICKS),
            ([6, 1, 2, 6, 3, 2], BRICKS),
            ([6, 1, 5, 6, 3, 5], BRICKS),
        ]);
    }
    if rooms.open(up, WEST) {
        p.water([0, 5, 3, 0, 6, 4]);
        p.cubes(&[
            ([1, 4, 2, 2, 4, 5], BRICKS),
            ([1, 1, 2, 1, 3, 2], BRICKS),
            ([1, 1, 5, 1, 3, 5], BRICKS),
        ]);
    }
    if rooms.open(north_up, NORTH) {
        p.water([3, 5, 15, 4, 6, 15]);
    }
    if rooms.open(north_up, WEST) {
        p.water([0, 5, 11, 0, 6, 12]);
        p.cubes(&[
            ([1, 4, 10, 2, 4, 13], BRICKS),
            ([1, 1, 10, 1, 3, 10], BRICKS),
            ([1, 1, 13, 1, 3, 13], BRICKS),
        ]);
    }
    if rooms.open(north_up, EAST) {
        p.water([7, 5, 11, 7, 6, 12]);
        p.cubes(&[
            ([5, 4, 10, 6, 4, 13], BRICKS),
            ([6, 1, 10, 6, 3, 10], BRICKS),
            ([6, 1, 13, 6, 3, 13], BRICKS),
        ]);
    }
}

/// `OceanMonumentDoubleZRoom`.
fn double_z_room(p: &mut Placer<'_, '_>, rooms: &Rooms, own: usize) {
    let north = rooms.link(own, NORTH);
    if rooms.0[own].index >= 25 {
        p.floor(0, 8, rooms.open(north, DOWN));
        p.floor(0, 0, rooms.open(own, DOWN));
    }
    if !rooms.linked(own, UP) {
        p.fill([1, 4, 1, 6, 4, 7]);
    }
    if !rooms.linked(north, UP) {
        p.fill([1, 4, 8, 6, 4, 14]);
    }
    p.cubes(&[
        ([0, 3, 0, 0, 3, 15], BRICKS),
        ([7, 3, 0, 7, 3, 15], BRICKS),
        ([1, 3, 0, 7, 3, 0], BRICKS),
        ([1, 3, 15, 6, 3, 15], BRICKS),
        ([0, 2, 0, 0, 2, 15], PLAIN),
        ([7, 2, 0, 7, 2, 15], PLAIN),
        ([1, 2, 0, 7, 2, 0], PLAIN),
        ([1, 2, 15, 6, 2, 15], PLAIN),
        ([0, 1, 0, 0, 1, 15], BRICKS),
        ([7, 1, 0, 7, 1, 15], BRICKS),
        ([1, 1, 0, 7, 1, 0], BRICKS),
        ([1, 1, 15, 6, 1, 15], BRICKS),
        ([1, 1, 1, 1, 1, 2], BRICKS),
        ([6, 1, 1, 6, 1, 2], BRICKS),
        ([1, 3, 1, 1, 3, 2], BRICKS),
        ([6, 3, 1, 6, 3, 2], BRICKS),
        ([1, 1, 13, 1, 1, 14], BRICKS),
        ([6, 1, 13, 6, 1, 14], BRICKS),
        ([1, 3, 13, 1, 3, 14], BRICKS),
        ([6, 3, 13, 6, 3, 14], BRICKS),
        ([2, 1, 6, 2, 3, 6], BRICKS),
        ([5, 1, 6, 5, 3, 6], BRICKS),
        ([2, 1, 9, 2, 3, 9], BRICKS),
        ([5, 1, 9, 5, 3, 9], BRICKS),
        ([3, 2, 6, 4, 2, 6], BRICKS),
        ([3, 2, 9, 4, 2, 9], BRICKS),
        ([2, 2, 7, 2, 2, 8], BRICKS),
        ([5, 2, 7, 5, 2, 8], BRICKS),
    ]);
    p.put(LANTERN, 2, 2, 5);
    p.put(LANTERN, 5, 2, 5);
    p.put(LANTERN, 2, 2, 10);
    p.put(LANTERN, 5, 2, 10);
    p.put(BRICKS, 2, 3, 5);
    p.put(BRICKS, 5, 3, 5);
    p.put(BRICKS, 2, 3, 10);
    p.put(BRICKS, 5, 3, 10);
    if rooms.open(own, SOUTH) {
        p.water([3, 1, 0, 4, 2, 0]);
    }
    if rooms.open(own, EAST) {
        p.water([7, 1, 3, 7, 2, 4]);
    }
    if rooms.open(own, WEST) {
        p.water([0, 1, 3, 0, 2, 4]);
    }
    if rooms.open(north, NORTH) {
        p.water([3, 1, 15, 4, 2, 15]);
    }
    if rooms.open(north, WEST) {
        p.water([0, 1, 11, 0, 2, 12]);
    }
    if rooms.open(north, EAST) {
        p.water([7, 1, 11, 7, 2, 12]);
    }
}

/// `OceanMonumentSimpleRoom`.
fn simple_room(p: &mut Placer<'_, '_>, rooms: &Rooms, own: usize, design: i32) {
    if rooms.0[own].index >= 25 {
        p.floor(0, 0, rooms.open(own, DOWN));
    }
    if !rooms.linked(own, UP) {
        p.fill([1, 4, 1, 6, 4, 6]);
    }
    let pillar = design != 0
        && p.random.next_bool()
        && !rooms.open(own, DOWN)
        && !rooms.open(own, UP)
        && rooms.0[own].open.iter().filter(|open| **open).count() > 1;
    if design == 0 {
        p.cubes(&[
            ([0, 1, 0, 2, 1, 2], BRICKS),
            ([0, 3, 0, 2, 3, 2], BRICKS),
            ([0, 2, 0, 0, 2, 2], PLAIN),
            ([1, 2, 0, 2, 2, 0], PLAIN),
        ]);
        p.put(LANTERN, 1, 2, 1);
        p.cubes(&[
            ([5, 1, 0, 7, 1, 2], BRICKS),
            ([5, 3, 0, 7, 3, 2], BRICKS),
            ([7, 2, 0, 7, 2, 2], PLAIN),
            ([5, 2, 0, 6, 2, 0], PLAIN),
        ]);
        p.put(LANTERN, 6, 2, 1);
        p.cubes(&[
            ([0, 1, 5, 2, 1, 7], BRICKS),
            ([0, 3, 5, 2, 3, 7], BRICKS),
            ([0, 2, 5, 0, 2, 7], PLAIN),
            ([1, 2, 7, 2, 2, 7], PLAIN),
        ]);
        p.put(LANTERN, 1, 2, 6);
        p.cubes(&[
            ([5, 1, 5, 7, 1, 7], BRICKS),
            ([5, 3, 5, 7, 3, 7], BRICKS),
            ([7, 2, 5, 7, 2, 7], PLAIN),
            ([5, 2, 7, 6, 2, 7], PLAIN),
        ]);
        p.put(LANTERN, 6, 2, 6);
        if rooms.open(own, SOUTH) {
            p.cube([3, 3, 0, 4, 3, 0], BRICKS);
        } else {
            p.cubes(&[
                ([3, 3, 0, 4, 3, 1], BRICKS),
                ([3, 2, 0, 4, 2, 0], PLAIN),
                ([3, 1, 0, 4, 1, 1], BRICKS),
            ]);
        }
        if rooms.open(own, NORTH) {
            p.cube([3, 3, 7, 4, 3, 7], BRICKS);
        } else {
            p.cubes(&[
                ([3, 3, 6, 4, 3, 7], BRICKS),
                ([3, 2, 7, 4, 2, 7], PLAIN),
                ([3, 1, 6, 4, 1, 7], BRICKS),
            ]);
        }
        if rooms.open(own, WEST) {
            p.cube([0, 3, 3, 0, 3, 4], BRICKS);
        } else {
            p.cubes(&[
                ([0, 3, 3, 1, 3, 4], BRICKS),
                ([0, 2, 3, 0, 2, 4], PLAIN),
                ([0, 1, 3, 1, 1, 4], BRICKS),
            ]);
        }
        if rooms.open(own, EAST) {
            p.cube([7, 3, 3, 7, 3, 4], BRICKS);
        } else {
            p.cubes(&[
                ([6, 3, 3, 7, 3, 4], BRICKS),
                ([7, 2, 3, 7, 2, 4], PLAIN),
                ([6, 1, 3, 7, 1, 4], BRICKS),
            ]);
        }
    } else if design == 1 {
        p.cubes(&[
            ([2, 1, 2, 2, 3, 2], BRICKS),
            ([2, 1, 5, 2, 3, 5], BRICKS),
            ([5, 1, 5, 5, 3, 5], BRICKS),
            ([5, 1, 2, 5, 3, 2], BRICKS),
        ]);
        p.put(LANTERN, 2, 2, 2);
        p.put(LANTERN, 2, 2, 5);
        p.put(LANTERN, 5, 2, 5);
        p.put(LANTERN, 5, 2, 2);
        p.cubes(&[
            ([0, 1, 0, 1, 3, 0], BRICKS),
            ([0, 1, 1, 0, 3, 1], BRICKS),
            ([0, 1, 7, 1, 3, 7], BRICKS),
            ([0, 1, 6, 0, 3, 6], BRICKS),
            ([6, 1, 7, 7, 3, 7], BRICKS),
            ([7, 1, 6, 7, 3, 6], BRICKS),
            ([6, 1, 0, 7, 3, 0], BRICKS),
            ([7, 1, 1, 7, 3, 1], BRICKS),
        ]);
        p.put(PLAIN, 1, 2, 0);
        p.put(PLAIN, 0, 2, 1);
        p.put(PLAIN, 1, 2, 7);
        p.put(PLAIN, 0, 2, 6);
        p.put(PLAIN, 6, 2, 7);
        p.put(PLAIN, 7, 2, 6);
        p.put(PLAIN, 6, 2, 0);
        p.put(PLAIN, 7, 2, 1);
        if !rooms.open(own, SOUTH) {
            p.cubes(&[
                ([1, 3, 0, 6, 3, 0], BRICKS),
                ([1, 2, 0, 6, 2, 0], PLAIN),
                ([1, 1, 0, 6, 1, 0], BRICKS),
            ]);
        }
        if !rooms.open(own, NORTH) {
            p.cubes(&[
                ([1, 3, 7, 6, 3, 7], BRICKS),
                ([1, 2, 7, 6, 2, 7], PLAIN),
                ([1, 1, 7, 6, 1, 7], BRICKS),
            ]);
        }
        if !rooms.open(own, WEST) {
            p.cubes(&[
                ([0, 3, 1, 0, 3, 6], BRICKS),
                ([0, 2, 1, 0, 2, 6], PLAIN),
                ([0, 1, 1, 0, 1, 6], BRICKS),
            ]);
        }
        if !rooms.open(own, EAST) {
            p.cubes(&[
                ([7, 3, 1, 7, 3, 6], BRICKS),
                ([7, 2, 1, 7, 2, 6], PLAIN),
                ([7, 1, 1, 7, 1, 6], BRICKS),
            ]);
        }
    } else if design == 2 {
        p.cubes(&[
            ([0, 1, 0, 0, 1, 7], BRICKS),
            ([7, 1, 0, 7, 1, 7], BRICKS),
            ([1, 1, 0, 6, 1, 0], BRICKS),
            ([1, 1, 7, 6, 1, 7], BRICKS),
            ([0, 2, 0, 0, 2, 7], DARK),
            ([7, 2, 0, 7, 2, 7], DARK),
            ([1, 2, 0, 6, 2, 0], DARK),
            ([1, 2, 7, 6, 2, 7], DARK),
            ([0, 3, 0, 0, 3, 7], BRICKS),
            ([7, 3, 0, 7, 3, 7], BRICKS),
            ([1, 3, 0, 6, 3, 0], BRICKS),
            ([1, 3, 7, 6, 3, 7], BRICKS),
            ([0, 1, 3, 0, 2, 4], DARK),
            ([7, 1, 3, 7, 2, 4], DARK),
            ([3, 1, 0, 4, 2, 0], DARK),
            ([3, 1, 7, 4, 2, 7], DARK),
        ]);
        if rooms.open(own, SOUTH) {
            p.water([3, 1, 0, 4, 2, 0]);
        }
        if rooms.open(own, NORTH) {
            p.water([3, 1, 7, 4, 2, 7]);
        }
        if rooms.open(own, WEST) {
            p.water([0, 1, 3, 0, 2, 4]);
        }
        if rooms.open(own, EAST) {
            p.water([7, 1, 3, 7, 2, 4]);
        }
    }
    if pillar {
        p.cubes(&[
            ([3, 1, 3, 4, 1, 4], BRICKS),
            ([3, 2, 3, 4, 2, 4], PLAIN),
            ([3, 3, 3, 4, 3, 4], BRICKS),
        ]);
    }
}

/// `OceanMonumentSimpleTopRoom`.
fn simple_top_room(p: &mut Placer<'_, '_>, rooms: &Rooms, own: usize) {
    if rooms.0[own].index >= 25 {
        p.floor(0, 0, rooms.open(own, DOWN));
    }
    if !rooms.linked(own, UP) {
        p.fill([1, 4, 1, 6, 4, 6]);
    }
    for v8 in 1..=6 {
        for v9 in 1..=6 {
            if p.random.next_i32_bound(3) != 0 {
                let v10 = if p.random.next_i32_bound(4) == 0 {
                    2
                } else {
                    3
                };
                p.cube([v8, v10, v9, v8, 3, v9], WET_SPONGE);
            }
        }
    }
    p.cubes(&[
        ([0, 1, 0, 0, 1, 7], BRICKS),
        ([7, 1, 0, 7, 1, 7], BRICKS),
        ([1, 1, 0, 6, 1, 0], BRICKS),
        ([1, 1, 7, 6, 1, 7], BRICKS),
        ([0, 2, 0, 0, 2, 7], DARK),
        ([7, 2, 0, 7, 2, 7], DARK),
        ([1, 2, 0, 6, 2, 0], DARK),
        ([1, 2, 7, 6, 2, 7], DARK),
        ([0, 3, 0, 0, 3, 7], BRICKS),
        ([7, 3, 0, 7, 3, 7], BRICKS),
        ([1, 3, 0, 6, 3, 0], BRICKS),
        ([1, 3, 7, 6, 3, 7], BRICKS),
        ([0, 1, 3, 0, 2, 4], DARK),
        ([7, 1, 3, 7, 2, 4], DARK),
        ([3, 1, 0, 4, 2, 0], DARK),
        ([3, 1, 7, 4, 2, 7], DARK),
    ]);
    if rooms.open(own, SOUTH) {
        p.water([3, 1, 0, 4, 2, 0]);
    }
}

/// `OceanMonumentWingRoom`.
fn wing_room(p: &mut Placer<'_, '_>, design: i32) {
    if design == 0 {
        for v8 in 0..4 {
            p.cube([10 - v8, 3 - v8, 20 - v8, 12 + v8, 3 - v8, 20], BRICKS);
        }
        p.cubes(&[
            ([7, 0, 6, 15, 0, 16], BRICKS),
            ([6, 0, 6, 6, 3, 20], BRICKS),
            ([16, 0, 6, 16, 3, 20], BRICKS),
            ([7, 1, 7, 7, 1, 20], BRICKS),
            ([15, 1, 7, 15, 1, 20], BRICKS),
            ([7, 1, 6, 9, 3, 6], BRICKS),
            ([13, 1, 6, 15, 3, 6], BRICKS),
            ([8, 1, 7, 9, 1, 7], BRICKS),
            ([13, 1, 7, 14, 1, 7], BRICKS),
            ([9, 0, 5, 13, 0, 5], BRICKS),
            ([10, 0, 7, 12, 0, 7], DARK),
            ([8, 0, 10, 8, 0, 12], DARK),
            ([14, 0, 10, 14, 0, 12], DARK),
        ]);
        for v8 in (7..=18).rev().step_by(3) {
            p.put(LANTERN, 6, 3, v8);
            p.put(LANTERN, 16, 3, v8);
        }
        p.put(LANTERN, 10, 0, 10);
        p.put(LANTERN, 12, 0, 10);
        p.put(LANTERN, 10, 0, 12);
        p.put(LANTERN, 12, 0, 12);
        p.put(LANTERN, 8, 3, 6);
        p.put(LANTERN, 14, 3, 6);
        p.put(BRICKS, 4, 2, 4);
        p.put(LANTERN, 4, 1, 4);
        p.put(BRICKS, 4, 0, 4);
        p.put(BRICKS, 18, 2, 4);
        p.put(LANTERN, 18, 1, 4);
        p.put(BRICKS, 18, 0, 4);
        p.put(BRICKS, 4, 2, 18);
        p.put(LANTERN, 4, 1, 18);
        p.put(BRICKS, 4, 0, 18);
        p.put(BRICKS, 18, 2, 18);
        p.put(LANTERN, 18, 1, 18);
        p.put(BRICKS, 18, 0, 18);
        p.put(BRICKS, 9, 7, 20);
        p.put(BRICKS, 13, 7, 20);
        p.cubes(&[
            ([6, 0, 21, 7, 4, 21], BRICKS),
            ([15, 0, 21, 16, 4, 21], BRICKS),
        ]);
        p.elder(11, 2, 16);
    } else if design == 1 {
        p.cubes(&[
            ([9, 3, 18, 13, 3, 20], BRICKS),
            ([9, 0, 18, 9, 2, 18], BRICKS),
            ([13, 0, 18, 13, 2, 18], BRICKS),
        ]);
        for v8 in [9, 13] {
            p.put(BRICKS, v8, 6, 20);
            p.put(LANTERN, v8, 5, 20);
            p.put(BRICKS, v8, 4, 20);
        }
        p.cube([7, 3, 7, 15, 3, 14], BRICKS);
        for v8 in [10, 12] {
            p.cubes(&[
                ([v8, 0, 10, v8, 6, 10], BRICKS),
                ([v8, 0, 12, v8, 6, 12], BRICKS),
            ]);
            p.put(LANTERN, v8, 0, 10);
            p.put(LANTERN, v8, 0, 12);
            p.put(LANTERN, v8, 4, 10);
            p.put(LANTERN, v8, 4, 12);
        }
        for v8 in [8, 14] {
            p.cubes(&[
                ([v8, 0, 7, v8, 2, 7], BRICKS),
                ([v8, 0, 14, v8, 2, 14], BRICKS),
            ]);
        }
        p.cubes(&[([8, 3, 8, 8, 3, 13], DARK), ([14, 3, 8, 14, 3, 13], DARK)]);
        p.elder(11, 5, 13);
    }
}

/// `OceanMonumentPenthouse`.
fn penthouse(p: &mut Placer<'_, '_>) {
    p.cubes(&[
        ([2, -1, 2, 11, -1, 11], BRICKS),
        ([0, -1, 0, 1, -1, 11], PLAIN),
        ([12, -1, 0, 13, -1, 11], PLAIN),
        ([2, -1, 0, 11, -1, 1], PLAIN),
        ([2, -1, 12, 11, -1, 13], PLAIN),
        ([0, 0, 0, 0, 0, 13], BRICKS),
        ([13, 0, 0, 13, 0, 13], BRICKS),
        ([1, 0, 0, 12, 0, 0], BRICKS),
        ([1, 0, 13, 12, 0, 13], BRICKS),
    ]);
    for v8 in (2..=11).step_by(3) {
        p.put(LANTERN, 0, 0, v8);
        p.put(LANTERN, 13, 0, v8);
        p.put(LANTERN, v8, 0, 0);
    }
    p.cubes(&[
        ([2, 0, 3, 4, 0, 9], BRICKS),
        ([9, 0, 3, 11, 0, 9], BRICKS),
        ([4, 0, 9, 9, 0, 11], BRICKS),
    ]);
    p.put(BRICKS, 5, 0, 8);
    p.put(BRICKS, 8, 0, 8);
    p.put(BRICKS, 10, 0, 10);
    p.put(BRICKS, 3, 0, 10);
    p.cubes(&[
        ([3, 0, 3, 3, 0, 7], DARK),
        ([10, 0, 3, 10, 0, 7], DARK),
        ([6, 0, 10, 7, 0, 10], DARK),
    ]);
    for v8 in [3, 10] {
        for v10 in (2..=8).step_by(3) {
            p.cube([v8, 0, v10, v8, 2, v10], BRICKS);
        }
    }
    p.cubes(&[
        ([5, 0, 10, 5, 2, 10], BRICKS),
        ([8, 0, 10, 8, 2, 10], BRICKS),
        ([6, -1, 7, 7, -1, 8], DARK),
    ]);
    p.water([6, -1, 3, 7, -1, 4]);
    p.elder(6, 1, 6);
}

#[cfg(test)]
mod tests {
    use super::super::ore_features::{Tile, decoration_random};
    use super::*;

    /// All chunks of a monument together: three elder guardians, one of them on top, and the
    /// eight blocks of gold.
    #[test]
    fn a_monument_has_three_elders_and_its_gold() {
        let state = |name: &str| ferrite_data::blocks::default_state(name).unwrap();
        let water = state("minecraft:water");
        for seed in [1, 777, 12345] {
            let (mut elders, mut gold) = (0, 0);
            for (x, z) in (-3..=3).flat_map(|x| (-3..=3).map(move |z| (x, z))) {
                let mut blocks = vec![water; 80 * 256];
                let around = Tile::new((x, z), 0, 80);
                let mut site = Site {
                    chunk: (x, z),
                    min_y: 0,
                    height: 80,
                    blocks: &mut blocks,
                    around: &around,
                    air: 0,
                };
                let mut random = decoration_random(seed, x, z, 0, 4);
                elders += place(&mut site, &mut random, seed, 0, 0).len();
                let block = state("minecraft:gold_block");
                gold += blocks.iter().filter(|&&state| state == block).count();
            }
            assert_eq!((elders, gold), (3, 8), "seed {seed}");
        }
    }
}
