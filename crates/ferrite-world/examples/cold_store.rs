//! Cost of opening a `.fworld`, of one chunk from it, and of closing it after adding chunks.
//!
//! `cold_store gen <file> [chunks]` writes a world of noise, `cold_store open <file>` and
//! `cold_store save <file>` measure one process each.

use std::path::Path;
use std::time::Instant;

use ferrite_world::{BlobCompression::Zstd, FworldColdStore};

fn status(key: &str) -> f64 {
    let text = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = text.lines().find(|line| line.starts_with(key));
    let kib = line.and_then(|line| line.split_whitespace().nth(1)?.parse::<f64>().ok());
    kib.unwrap_or(f64::NAN) / 1024.0
}

/// 40,000 bytes that Zstd brings to the size of a typical chunk.
fn payload(state: &mut u64) -> Vec<u8> {
    let mut raw = Vec::with_capacity(40_256);
    while raw.len() < 40_000 {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        if state.is_multiple_of(3) {
            raw.extend(state.to_le_bytes());
        } else {
            raw.resize(
                raw.len() + (*state >> 8) as usize % 64 + 8,
                (*state >> 20) as u8,
            );
        }
    }
    raw
}

fn ms(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1e3
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (mode, path) = (args[0].as_str(), Path::new(&args[1]));
    if mode == "gen" {
        let chunks: i32 = args.get(2).map_or(30_025, |n| n.parse().unwrap());
        let width = f64::from(chunks).sqrt() as i32;
        let mut state = 99;
        let mut store = FworldColdStore::new([0, 64, 0], Zstd);
        for first in (0..chunks).step_by(2000) {
            let batch: Vec<_> = (first..chunks.min(first + 2000))
                .map(|i| ((i % width, i / width), payload(&mut state)))
                .collect();
            store.insert_raw_batch(&batch).unwrap();
        }
        store.write_file_atomic(path).unwrap();
        return;
    }

    let started = Instant::now();
    let mut store = FworldColdStore::read_file(path, Zstd).unwrap();
    print!("open_ms={:.1} rss_mib={:.1}", ms(started), status("VmRSS"));
    if mode == "open" {
        let started = Instant::now();
        let mut read = 0;
        for (x, z) in (40..65).flat_map(|x| (40..65).map(move |z| (x, z))) {
            read += usize::from(store.get_raw(x, z).unwrap().is_some());
        }
        println!(" chunks={read} each_us={:.1}", ms(started) * 1e3 / 625.0);
        return;
    }
    let mut state = 5;
    let batch: Vec<_> = (0..278)
        .map(|i| ((1000 + i % 16, i / 16), payload(&mut state)))
        .collect();
    store.insert_raw_batch(&batch).unwrap();
    drop(batch);
    let started = Instant::now();
    store.save(path).unwrap();
    print!(" save_ms={:.1}", ms(started));
    drop(store.release_saved());
    let started = Instant::now();
    store.compact(path).unwrap();
    print!(" compact_ms={:.1}", ms(started));
    drop(store.release_saved());
    println!(
        " end_rss_mib={:.1} max_rss_mib={:.1}",
        status("VmRSS"),
        status("VmHWM")
    );
}
