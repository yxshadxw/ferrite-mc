//! Chunk generation timing: `worldgen_1t [chunks] [reps] [threads]`, prints cps
//! and per-chunk p50/p99/max per rep.
//! `threads` (default 1) shares one generator across that many workers pulling chunks from a
//! common counter, so the same binary measures single-thread cost and in-process scaling.
//!
//! `FERRITE_DIM=nether|end` picks another dimension and `FERRITE_ORIGIN=<chunk>` moves the
//! measured area to `(chunk, chunk)`: the outer End islands start about 64 chunks out. Every rep
//! takes new chunks (as an exploring player does) unless `FERRITE_SAME` is set. The area is
//! `FERRITE_WIDTH` chunks wide (default 8); with many threads take about a view's width, since on a
//! narrow strip the workers mostly wait for each other's terrain.
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use ferrite_server::game::{ChunkGenerator, Dimension, RustGenerator};
use ferrite_world::RuntimeRegistry;

fn main() {
    let mut args = std::env::args().skip(1);
    let chunks: i32 = args.next().and_then(|v| v.parse().ok()).unwrap_or(64);
    let reps: i32 = args.next().and_then(|v| v.parse().ok()).unwrap_or(5);
    let threads: usize = args.next().and_then(|v| v.parse().ok()).unwrap_or(1).max(1);
    let vanilla = Path::new("vanilla/26.3/generated");
    let registry = Arc::new(RuntimeRegistry::load(vanilla).unwrap());
    let generator = RustGenerator::with_vanilla_data(12345, registry, vanilla);
    for i in 0..4 {
        std::hint::black_box(
            generator
                .generate(Dimension::Overworld, 1000 + i, 1000)
                .unwrap(),
        );
    }
    let dimension = match std::env::var("FERRITE_DIM").as_deref() {
        Ok("nether") => Dimension::Nether,
        Ok("end") => Dimension::End,
        _ => Dimension::Overworld,
    };
    let origin: i32 = std::env::var("FERRITE_ORIGIN")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let width: i32 = std::env::var("FERRITE_WIDTH")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(8);
    let same = std::env::var_os("FERRITE_SAME").is_some();
    let stages = std::env::var_os("FERRITE_STAGES").is_some();
    ferrite_worldgen::stage::set_enabled(stages);
    for rep in 0..reps {
        if stages {
            let _ = (
                ferrite_worldgen::stage::take(),
                ferrite_worldgen::stage::take_calls(),
            );
        }
        let timings = std::sync::Mutex::new(Vec::with_capacity(chunks as usize));
        let next = std::sync::atomic::AtomicI32::new(0);
        let started = Instant::now();
        std::thread::scope(|scope| {
            for _ in 0..threads {
                scope.spawn(|| {
                    let mut local = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if i >= chunks {
                            break;
                        }
                        let cx = origin + i % width + if same { 0 } else { rep * width };
                        let cz = origin + i / width;
                        let chunk_started = Instant::now();
                        std::hint::black_box(generator.generate(dimension, cx, cz).unwrap());
                        local.push(chunk_started.elapsed().as_secs_f64() * 1e3);
                    }
                    timings.lock().unwrap().extend(local);
                });
            }
        });
        let secs = started.elapsed().as_secs_f64();
        let mut timings = timings.into_inner().unwrap();
        timings.sort_by(f64::total_cmp);
        let at = |q: f64| timings[((timings.len() - 1) as f64 * q).round() as usize];
        println!(
            "{:.2} p50={:.2} p99={:.2} max={:.2}",
            f64::from(chunks) / secs,
            at(0.5),
            at(0.99),
            at(1.0)
        );
        if stages {
            let table = ferrite_worldgen::stage::take();
            let calls = ferrite_worldgen::stage::take_calls();
            let total: u64 = table.iter().map(|(_, ns)| ns).sum();
            for ((name, ns), calls) in table.iter().zip(calls) {
                let ms = *ns as f64 / 1e6 / f64::from(chunks);
                let pct = *ns as f64 * 100.0 / total.max(1) as f64;
                let per_chunk = calls as f64 / f64::from(chunks);
                println!("  {name:<36} {ms:8.3} ms/chunk {pct:5.1}% {per_chunk:9.2} calls/chunk");
            }
            println!(
                "  {:<36} {:8.3} ms/chunk",
                "TOTAL",
                total as f64 / 1e6 / f64::from(chunks)
            );
        }
    }
}
