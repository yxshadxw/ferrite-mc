//! Vanilla `PlayerSpawnFinder`: where a player without a bed or saved position appears around
//! the world spawn, and which column a new world's spawn goes into.
//!
//! Every function reads blocks through `get`, which answers `None` for a column it cannot read.

mod column;

use ferrite_data::block_props;

pub(super) use column::find_first_spawn;

/// Vanilla `ABSOLUTE_MAX_ATTEMPTS`.
const MAX_ATTEMPTS: i64 = 1024;
const HALF_WIDTH: f64 = 0.3;
const HEIGHT: f64 = 1.8;

fn has_fluid(state: u32) -> bool {
    ferrite_fluid::fluid_state(state).kind != ferrite_fluid::FluidKind::Empty
}

fn collision_boxes(state: u32) -> &'static [[f64; 6]] {
    u16::try_from(state).map_or(&[], block_props::collision_shape)
}

fn has_full_top(state: u32) -> bool {
    collision_boxes(state)
        .iter()
        .any(|b| b[4] >= 1.0 && b[0] <= 0.0 && b[2] <= 0.0 && b[3] >= 1.0 && b[5] >= 1.0)
}

/// Vanilla `getLevelRespawnPos`: the block above the highest full-topped block of the column.
/// A column whose surface is a fluid has none.
pub(crate) fn respawn_pos(
    get: &mut impl FnMut(i32, i32, i32) -> Option<u32>,
    x: i32,
    z: i32,
    min_y: i32,
    top: i32,
) -> Option<[i32; 3]> {
    for y in (min_y..=top).rev() {
        let state = get(x, y, z)?;
        if has_fluid(state) {
            return None;
        }
        if has_full_top(state) {
            return Some([x, y + 1, z]);
        }
    }
    None
}

/// Whether a standing player at the bottom center of `[x, y, z]` touches neither a collision box
/// nor a fluid. An unreadable block counts as blocked.
pub(crate) fn is_free(
    get: &mut impl FnMut(i32, i32, i32) -> Option<u32>,
    [x, y, z]: [i32; 3],
) -> bool {
    let (low, high) = (0.5 - HALF_WIDTH, 0.5 + HALF_WIDTH);
    // The block below matters for shapes taller than a block, such as fences.
    (-1..=1).all(|dy| {
        let Some(state) = get(x, y + dy, z) else {
            return false;
        };
        if dy >= 0 && has_fluid(state) {
            return false;
        }
        let offset = f64::from(dy);
        !collision_boxes(state).iter().any(|b| {
            b[0] < high
                && b[3] > low
                && b[2] < high
                && b[5] > low
                && b[1] + offset < HEIGHT
                && b[4] + offset > 0.0
        })
    })
}

/// Vanilla `fixupSpawnHeight`: moves up out of blocks and fluids, then down onto the ground.
fn fixup_height(
    get: &mut impl FnMut(i32, i32, i32) -> Option<u32>,
    [x, mut y, z]: [i32; 3],
    min_y: i32,
    max_y: i32,
) -> [i32; 3] {
    // An unreadable column says nothing about its height: keep the suggestion.
    if get(x, y, z).is_none() {
        return [x, y, z];
    }
    while !is_free(get, [x, y, z]) && y < max_y {
        y += 1;
    }
    y -= 1;
    while is_free(get, [x, y, z]) && y > min_y {
        y -= 1;
    }
    [x, y + 1, z]
}

/// Vanilla `findSpawn`: tries the columns within `radius` of `suggestion` in a random order and
/// falls back to the suggestion itself. `random(bound)` returns a value in `0..bound`.
pub(crate) fn find_spawn(
    get: &mut impl FnMut(i32, i32, i32) -> Option<u32>,
    suggestion: [i32; 3],
    radius: i32,
    random: impl FnOnce(i32) -> i32,
    min_y: i32,
    max_y: i32,
) -> [i32; 3] {
    find_spawn_with(suggestion, radius, random, |x, z| {
        respawn_pos(get, x, z, min_y, max_y).filter(|&pos| is_free(get, pos))
    })
    .unwrap_or_else(|| fixup_height(get, suggestion, min_y, max_y))
}

fn find_spawn_with(
    suggestion: [i32; 3],
    radius: i32,
    random: impl FnOnce(i32) -> i32,
    mut try_column: impl FnMut(i32, i32) -> Option<[i32; 3]>,
) -> Option<[i32; 3]> {
    let side = i64::from(radius.max(0)) * 2 + 1;
    let count = side.saturating_mul(side).min(MAX_ATTEMPTS);
    let coprime = if count <= 16 { count - 1 } else { 17 };
    let offset = i64::from(random(count as i32));
    (0..count).find_map(|index| {
        let candidate = (offset + coprime * index) % count;
        let x = suggestion[0] + (candidate % side) as i32 - radius.max(0);
        let z = suggestion[2] + (candidate / side) as i32 - radius.max(0);
        try_column(x, z)
    })
}

/// `Level.getWorldBorderAdjustedRespawnData` and the start of `findSpawn`: a world spawn outside
/// the border gives way to the surface at the border's center, and the search around it does not
/// reach past the border.
pub(crate) fn within_border(
    border: &super::world_border::WorldBorderState,
    spawn: [i32; 3],
    radius: i32,
    surface: impl FnOnce(i32, i32) -> Option<i32>,
) -> ([i32; 3], i32) {
    let spawn = if border.holds_block(spawn[0], spawn[2]) {
        spawn
    } else {
        let [x, z] = [border.center_x, border.center_z].map(|at| at.floor() as i32);
        [x, surface(x, z).unwrap_or(spawn[1]), z]
    };
    let room = border
        .distance(f64::from(spawn[0]), f64::from(spawn[2]))
        .floor() as i32;
    let radius = if room <= 1 { 1 } else { radius.min(room) };
    (spawn, radius)
}

/// The order in which vanilla `setInitialSpawn` visits the 11×11 chunks around the climate
/// spawn origin.
pub(crate) fn chunk_spiral() -> impl Iterator<Item = (i32, i32)> {
    let (mut x, mut z, mut dx, mut dz) = (0i32, 0i32, 0i32, -1i32);
    std::iter::from_fn(move || {
        let current = (x, z);
        if x == z || (x < 0 && x == -z) || (x > 0 && x == 1 - z) {
            (dx, dz) = (-dz, dx);
        }
        x += dx;
        z += dz;
        Some(current)
    })
    .take(121)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spawn_outside_the_border_moves_to_its_center() {
        let border = super::super::world_border::WorldBorderState {
            diameter: 40.0,
            ..Default::default()
        };
        assert_eq!(
            within_border(&border, [500, 64, 0], 10, |_, _| Some(70)),
            ([0, 70, 0], 10)
        );
        assert_eq!(
            within_border(&border, [17, 64, 0], 10, |_, _| None),
            ([17, 64, 0], 3)
        );
        assert_eq!(within_border(&border, [19, 64, 0], 10, |_, _| None).1, 1);
    }

    const AIR: u32 = 0;

    fn state(name: &str) -> u32 {
        u32::from(
            ferrite_data::blocks::default_state(name).expect("vanilla block has a default state"),
        )
    }

    /// Ground up to y 62 west of x 0 (dry, top at 63) and water over a floor at 50 elsewhere.
    fn coast() -> impl FnMut(i32, i32, i32) -> Option<u32> {
        let (stone, water) = (state("minecraft:stone"), state("minecraft:water"));
        move |x, y, _| {
            Some(if x < 0 {
                if y <= 63 { stone } else { AIR }
            } else if y <= 50 {
                stone
            } else if y <= 62 {
                water
            } else {
                AIR
            })
        }
    }

    #[test]
    fn a_water_column_has_no_respawn_position() {
        let mut get = coast();
        assert_eq!(respawn_pos(&mut get, 4, 0, -64, 319), None);
        assert_eq!(respawn_pos(&mut get, -4, 0, -64, 319), Some([-4, 64, 0]));
    }

    #[test]
    fn spawning_over_water_moves_to_dry_land_within_the_radius() {
        let mut get = coast();
        for roll in 0..121 {
            let pos = find_spawn(&mut get, [3, 63, 0], 5, |bound| roll % bound, -64, 319);
            assert!(pos[0] < 0 && pos[1] == 64, "roll {roll} gave {pos:?}");
        }
    }

    #[test]
    fn without_dry_land_the_player_floats_above_the_water() {
        let mut get = coast();
        assert_eq!(
            find_spawn(&mut get, [30, 55, 0], 2, |_| 0, -64, 319),
            [30, 63, 0]
        );
    }

    #[test]
    fn the_chunk_spiral_covers_the_square_once() {
        let chunks: std::collections::HashSet<_> = chunk_spiral().collect();
        assert_eq!(chunks.len(), 121);
        assert!(
            chunks
                .iter()
                .all(|(x, z)| (-5..=5).contains(x) && (-5..=5).contains(z))
        );
    }
}
