//! Prints the FNV-1a hash of the network encoding of overworld chunk grids, one line per
//! `(seed, origin)` configuration. The same table is pinned by the differential test
//! `overworld_multi_seed_checksums_are_stable` in `game/rust_gen.rs`.
//!
//! `worldgen_hash [overworld|nether|end] [grid side, default 3] [threads, default 1] [reverse]`: the chunks
//! are hashed in grid order, so every thread count must print the same table.
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use ferrite_server::game::{ChunkGenerator, Dimension, RustGenerator};
use ferrite_world::RuntimeRegistry;

/// `(seed, chunk x origin, chunk z origin)`; each covers a chunk grid from there.
const CONFIGS: &[(u64, i32, i32)] = &[
    (1, 0, 0),
    (4242, 600, -300),
    (9001, -2000, 1500),
    (31337, 40, 4000),
    (2024, -770, -90),
    (777, 3000, 3000),
    (0xDEAD_BEEF, -1500, -2500),
    (123_456_789, 250, 250),
];

fn main() {
    let mut args = std::env::args().skip(1);
    let dimension = match args.next().as_deref() {
        Some("nether") => Dimension::Nether,
        Some("end") => Dimension::End,
        _ => Dimension::Overworld,
    };
    let side: i32 = args.next().and_then(|v| v.parse().ok()).unwrap_or(3);
    let threads: usize = args.next().and_then(|v| v.parse().ok()).unwrap_or(1).max(1);
    let reverse = args.next().as_deref() == Some("reverse");
    let vanilla = Path::new("vanilla/26.3/generated");
    let registry = Arc::new(RuntimeRegistry::load(vanilla).unwrap());
    for &(seed, ox, oz) in CONFIGS {
        let generator = RustGenerator::with_vanilla_data(seed, Arc::clone(&registry), vanilla);
        let chunks: Vec<OnceLock<Vec<u8>>> = (0..side * side).map(|_| OnceLock::new()).collect();
        let next = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..threads {
                scope.spawn(|| {
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        if index >= chunks.len() {
                            break;
                        }
                        let i = if reverse {
                            chunks.len() - 1 - index
                        } else {
                            index
                        };
                        let slot = &chunks[i];
                        let (cx, cz) = (ox + i as i32 % side, oz + i as i32 / side);
                        let generated = generator.generate(dimension, cx, cz).unwrap();
                        let mut bytes = Vec::new();
                        for section in generated.chunk.sections() {
                            bytes.extend(section.encode_network());
                        }
                        let entities = generated.chunk.block_entities.len() as u64;
                        bytes.extend(entities.to_le_bytes());
                        slot.set(bytes).unwrap();
                    }
                });
            }
        });
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        for byte in chunks.iter().flat_map(|chunk| chunk.get().unwrap()) {
            hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
        println!("({seed}, {ox}, {oz}) {hash}");
    }
}
