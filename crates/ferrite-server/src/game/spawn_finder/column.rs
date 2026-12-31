//! The coordinator's first-login search through loaded spawn columns.

use ferrite_world::Chunk;

use super::super::anvil::AnvilChunkSource;
use super::{find_spawn_with, fixup_height, has_fluid, has_full_top, is_free};

/// The shard read guard covers one candidate column and is released before trying
/// a different one, or before the existing block-by-block fallback.
pub(in super::super) fn find_first_spawn(
    source: &AnvilChunkSource,
    suggestion: [i32; 3],
    radius: i32,
    random: impl FnOnce(i32) -> i32,
    min_y: i32,
    max_y: i32,
) -> [i32; 3] {
    find_spawn_with(suggestion, radius, random, |x, z| {
        source.with_loaded_chunk(x >> 4, z >> 4, |chunk| {
            let pos = respawn_in_chunk(chunk, x, z, min_y, max_y)?;
            let mut get = |x: i32, y, z: i32| chunk.block((x & 15) as u8, y, (z & 15) as u8);
            is_free(&mut get, pos).then_some(pos)
        })?
    })
    .unwrap_or_else(|| {
        fixup_height(
            &mut |x, y, z| source.block(x, y, z),
            suggestion,
            min_y,
            max_y,
        )
    })
}

/// Get the same first blocking state, skipping entire uniform sections at a time.
fn respawn_in_chunk(chunk: &Chunk, x: i32, z: i32, min_y: i32, top: i32) -> Option<[i32; 3]> {
    let chunk_bottom = chunk.min_y();
    let bottom = min_y.max(chunk_bottom);
    if top < bottom || top >= chunk_bottom + chunk.height_blocks() as i32 {
        return None;
    }
    let xz = ((z & 15) as usize) * 16 + ((x & 15) as usize);
    let mut next_y = top;
    while next_y >= bottom {
        let section_index = ((next_y - chunk_bottom) / 16) as usize;
        let section_bottom = chunk_bottom + section_index as i32 * 16;
        let limit = bottom.max(section_bottom);
        let blocks = chunk.sections().get(section_index)?.blocks();
        match *blocks.palette() {
            [state] if has_fluid(state) => return None,
            [state] => {
                if has_full_top(state) {
                    return Some([x, next_y + 1, z]);
                }
            }
            _ => {
                for y in (limit..=next_y).rev() {
                    let state = blocks.get_in_bounds((y - section_bottom) as usize * 256 + xz);
                    if has_fluid(state) {
                        return None;
                    }
                    if has_full_top(state) {
                        return Some([x, y + 1, z]);
                    }
                }
            }
        }
        if limit == bottom {
            break;
        }
        next_y = limit - 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::spawn_finder::find_spawn;

    fn state(name: &str) -> u32 {
        u32::from(ferrite_data::blocks::default_state(name).unwrap())
    }

    #[test]
    fn first_spawn_in_loaded_chunks_matches_block_by_block_search() {
        let source = AnvilChunkSource::new_memory();
        let wait = std::time::Duration::from_secs(10);
        for cx in [-1, 0] {
            assert!(source.ensure_chunk_loaded(cx, 0, wait));
        }
        // A wet column, a non-full collision shape, and a surface at the
        // world ceiling exercise the same early returns and height fixup.
        source
            .set_block(-1, 66, 2, state("minecraft:water"))
            .unwrap();
        source
            .set_block(0, 66, 2, state("minecraft:oak_fence"))
            .unwrap();
        source
            .set_block(1, 319, 2, state("minecraft:stone"))
            .unwrap();

        for (suggestion, radius) in [
            ([0, 65, 2], 4),
            ([-1, 66, 2], 0),
            ([0, 66, 2], 0),
            ([1, 319, 2], 0),
            ([40, 65, 2], 4),
        ] {
            for roll in 0..(2 * radius + 1_i32).pow(2) {
                let expected = find_spawn(
                    &mut |x, y, z| source.block(x, y, z),
                    suggestion,
                    radius,
                    |_| roll,
                    -64,
                    319,
                );
                assert_eq!(
                    find_first_spawn(&source, suggestion, radius, |_| roll, -64, 319),
                    expected,
                    "suggestion {suggestion:?}, radius {radius}, roll {roll}"
                );
            }
        }
    }
}
