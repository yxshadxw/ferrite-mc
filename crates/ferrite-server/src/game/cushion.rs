//! Vanilla `Cushion`: the seat a player sets on top of a block.

use ferrite_data::block_props;

/// A cushion's box, `EntityTypes.CUSHION.sized(1.0F, 0.25F)`.
const HALF_WIDTH: f64 = 0.5;
const HEIGHT: f64 = 0.25;
/// How far below itself a cushion looks for what it rests on, and how thick its bottom is.
const SKIN: f64 = 1.0 / 64.0;
const INSIDE: f64 = 1.0e-7;

/// The dye colour of a cushion item.
pub fn color_of(item: &str) -> Option<i32> {
    let color = item.strip_prefix("minecraft:")?.strip_suffix("_cushion")?;
    let at = super::entity_layout::DYES
        .iter()
        .position(|&dye| dye == color)?;
    i32::try_from(at).ok()
}

/// The block positions that the box from `low` to `high` reaches into.
fn cells(low: [f64; 3], high: [f64; 3]) -> impl Iterator<Item = [i32; 3]> {
    let from = low.map(|at| at.floor() as i32);
    let to = high.map(|at| at.floor() as i32);
    (from[0]..=to[0]).flat_map(move |x| {
        (from[1]..=to[1]).flat_map(move |y| (from[2]..=to[2]).map(move |z| [x, y, z]))
    })
}

/// The box of the block at `cell` in world coordinates.
fn placed(cell: [i32; 3], shape: &[f64; 6]) -> ([f64; 3], [f64; 3]) {
    let at = cell.map(f64::from);
    (
        [at[0] + shape[0], at[1] + shape[1], at[2] + shape[2]],
        [at[0] + shape[3], at[1] + shape[4], at[2] + shape[5]],
    )
}

fn overlaps(low: [f64; 3], high: [f64; 3], other: ([f64; 3], [f64; 3])) -> bool {
    (0..3).all(|axis| other.0[axis] < high[axis] && other.1[axis] > low[axis])
}

/// `hasAnchorBelow`: the bounds of some block's outline reach the cushion's underside.
fn anchored(state: &impl Fn([i32; 3]) -> Option<u16>, at: [f64; 3]) -> bool {
    let low = [at[0] - HALF_WIDTH, at[1] - SKIN, at[2] - HALF_WIDTH];
    let high = [
        at[0] + HALF_WIDTH - INSIDE,
        at[1],
        at[2] + HALF_WIDTH - INSIDE,
    ];
    // Fences and walls stand higher than their cell.
    let search = [low[0], low[1] - 0.125, low[2]];
    cells([search[0], search[1] - 1.0, search[2]], high).any(|cell| {
        let Some(state) = state(cell) else {
            return false;
        };
        let bounds = block_props::outline_shape(state)
            .iter()
            .map(|shape| placed(cell, shape))
            .reduce(|a, b| {
                (
                    std::array::from_fn(|i| a.0[i].min(b.0[i])),
                    std::array::from_fn(|i| a.1[i].max(b.1[i])),
                )
            });
        bounds.is_some_and(|bounds| overlaps(low, high, bounds))
    })
}

/// `isCoveredBySuffocatingBlocks`.
fn smothered(state: &impl Fn([i32; 3]) -> Option<u16>, at: [f64; 3]) -> bool {
    let low = [
        at[0] - HALF_WIDTH + INSIDE,
        at[1] + INSIDE,
        at[2] - HALF_WIDTH + INSIDE,
    ];
    let high = [
        at[0] + HALF_WIDTH - INSIDE,
        at[1] + HEIGHT - INSIDE,
        at[2] + HALF_WIDTH - INSIDE,
    ];
    cells(low, high).all(|cell| {
        state(cell).is_some_and(|state| {
            let props = block_props::get(state);
            props.blocks_motion && props.is_redstone_conductor
        })
    })
}

/// `isAnchorBuried`: collision boxes cover all of the cushion's bottom slice.
fn buried(state: &impl Fn([i32; 3]) -> Option<u16>, at: [f64; 3]) -> bool {
    let low = [
        at[0] - HALF_WIDTH + INSIDE,
        at[1] + INSIDE,
        at[2] - HALF_WIDTH + INSIDE,
    ];
    let high = [
        at[0] + HALF_WIDTH - INSIDE,
        at[1] + SKIN - INSIDE,
        at[2] + HALF_WIDTH - INSIDE,
    ];
    let boxes: Vec<_> = cells([low[0], low[1] - 1.0, low[2]], high)
        .filter_map(|cell| Some((cell, state(cell)?)))
        .flat_map(|(cell, state)| {
            block_props::collision_shape(state)
                .iter()
                .map(move |shape| placed(cell, shape))
        })
        .filter(|&found| overlaps(low, high, found))
        .collect();
    // Cut the slice at every box edge and look for a piece no box holds.
    let cuts = |axis: usize| {
        let mut cuts = vec![low[axis], high[axis]];
        cuts.extend(
            boxes
                .iter()
                .flat_map(|found| [found.0[axis], found.1[axis]])
                .filter(|&at| at > low[axis] && at < high[axis]),
        );
        cuts.sort_by(f64::total_cmp);
        cuts.windows(2)
            .filter(|pair| pair[1] - pair[0] > 2.0 * INSIDE)
            .map(|pair| (pair[0] + pair[1]) / 2.0)
            .collect::<Vec<_>>()
    };
    let (xs, ys, zs) = (cuts(0), cuts(1), cuts(2));
    xs.iter().all(|&x| {
        ys.iter().all(|&y| {
            zs.iter().all(|&z| {
                let point = [x, y, z];
                boxes
                    .iter()
                    .any(|found| (0..3).all(|i| found.0[i] < point[i] && point[i] < found.1[i]))
            })
        })
    })
}

/// `VoxelShape.clip` for the `CUSHION_USES_COLLISION_SHAPE` blocks: where the look from `eye`
/// towards `aim` first meets the collision shape at `cell`, and whether that is a top face.
pub fn clip(state: u16, cell: [i32; 3], eye: [f64; 3], aim: [f64; 3]) -> Option<(bool, f64)> {
    let length = (0..3)
        .map(|i| (aim[i] - eye[i]).powi(2))
        .sum::<f64>()
        .sqrt();
    // The aim is carried a little further, so that a hit on the shape itself counts.
    let ray: [f64; 3] = std::array::from_fn(|i| (aim[i] - eye[i]) * (1.0 + 0.001 / length));
    block_props::collision_shape(state)
        .iter()
        .filter_map(|shape| {
            let (low, high) = placed(cell, shape);
            let (mut enter, mut leave, mut side) = (0.0_f64, 1.0_f64, 0);
            for axis in 0..3 {
                if ray[axis] == 0.0 {
                    if eye[axis] < low[axis] || eye[axis] > high[axis] {
                        return None;
                    }
                    continue;
                }
                let a = (low[axis] - eye[axis]) / ray[axis];
                let b = (high[axis] - eye[axis]) / ray[axis];
                if a.min(b) > enter {
                    (enter, side) = (a.min(b), axis);
                }
                leave = leave.min(a.max(b));
            }
            (enter <= leave).then(|| (enter, side == 1 && ray[1] < 0.0))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(t, top)| (top, eye[1] + ray[1] * t))
}

/// `Cushion.wouldSurviveAt`, with the cushion's bottom centre at `at`.
pub fn survives(state: &impl Fn([i32; 3]) -> Option<u16>, at: [f64; 3]) -> bool {
    anchored(state, at) && !smothered(state, at)
}

/// `Cushion.canBePlacedAt`.
pub fn can_be_placed(state: &impl Fn([i32; 3]) -> Option<u16>, at: [f64; 3]) -> bool {
    survives(state, at) && !buried(state, at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(name: &str) -> u16 {
        block_props::block_info(name).unwrap().default_state
    }

    /// `below` under the origin's cell and `here` in it.
    fn world(below: &str, here: &str) -> impl Fn([i32; 3]) -> Option<u16> {
        let (below, here, air) = (block(below), block(here), block("air"));
        move |[_, y, _]| {
            Some(match y {
                63 => below,
                64 => here,
                _ => air,
            })
        }
    }

    #[test]
    fn a_cushion_rests_on_an_outline_and_not_inside_blocks() {
        let at = [0.5, 64.0, 0.5];
        assert!(can_be_placed(&world("stone", "air"), at));
        assert!(!survives(&world("air", "air"), at), "nothing under it");
        assert!(!survives(&world("stone", "stone"), at), "inside a block");
        assert!(
            survives(&world("stone", "glass"), at),
            "glass does not suffocate"
        );
        assert!(
            !can_be_placed(&world("stone", "glass"), at),
            "but it buries"
        );
        assert!(can_be_placed(&world("stone_slab", "air"), [0.5, 63.5, 0.5]));
        assert!(!survives(&world("stone_slab", "air"), at), "above the slab");
        // Looking down into a cauldron finds its floor; a shallow look meets the wall.
        let aim = [0.5, 64.25, 0.5];
        let cauldron = block("cauldron");
        let down = clip(cauldron, [0, 64, 0], [0.5, 66.0, 0.6], aim).unwrap();
        assert!(down.0 && (down.1 - 64.25).abs() < 0.01, "{down:?}");
        assert!(!clip(cauldron, [0, 64, 0], [0.5, 65.6, 2.5], aim).unwrap().0);
        assert_eq!(color_of("minecraft:light_blue_cushion"), Some(3));
        assert_eq!(color_of("minecraft:cushion"), None);
    }
}
