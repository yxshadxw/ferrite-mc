# Ferrite v1.2.13 (MC 26.3 / Proto 777) — Release Benchmark Report

Measured on the 1.2.13 tree (Wave 46, 2026-12-16) on the shared 12-vCPU
`Intel(R) Xeon(R) Platinum 8358 CPU @ 2.60GHz`, 62 GiB RAM, Linux, Rust,
Edition 2024, `--release` (`lto = "fat"`, `codegen-units = 1`, `mimalloc`).

This report reruns the full 13-scenario bot matrix against the v1.2.12 baseline and the
Overworld/Nether/End worldgen scaling, and keeps the bit-exact terrain hash check
(`7f1092f91dd440a0`). Storage, SLP, pre-generation and fan-out microbenchmarks are carried
from 1.2.2 in [`metrics.json`](metrics.json). Raw logs are in [`raw/full/reps/`](raw/full/reps/).

![Ferrite v1.2.13 full matrix](latency-tail.png)

> **Host and method.** The host was otherwise idle. The recorded 1-minute load at each run start
> included decay from the previous in-process bot run (up to ~7.5 cores) and is listed per run
> in the raw logs; it is not external contention. Every scenario was run 3 times
> (800/view 10: 5 times). Each numeric metric is the per-metric median across those runs; stage
> breakdowns and the raw link come from the median-average run. Bot clients run in the same process
> as the server, so CPU, RSS, and timer lateness include them.

## What changed in Wave 46 (`v1.2.12 → v1.2.13`)

| Wave | Area | Key optimizations |
|---|---|---|
| **Wave 46** | `ferrite-worldgen` | Fast single-input outer expressions (`squeeze`), direct evaluation of the vanilla noodle outer program, secondary density evaluated straight from the interpolated cell grids (no per-block scratch copy), integer aquifer similarity pruning, SSE2 truncation + fixup replacing hot f64 `floor()` calls, padded 16-byte gradient rows. Terrain+surface drops from `3.95–3.99` to `3.26–3.33 ms/chunk`. |
| **Wave 46** | `ferrite-entity`, `ferrite-server` | Shared per-source waypoint frames across receivers (`waypoints::sync_shard` 2.93×); packet/status handling hardening and UI/docs/site polish. |

Wave 45 (the last v1.2.12 changes) is documented in the
[v1.2.12 report](../v1.2.12/README.md).

## Headline matrix (`v1.2.12 → v1.2.13`)

Wave 46 is a worldgen/locator release, so the bot matrix is flat within shared-host drift:
average tick time fell in 7 of 13 scenarios and p99 in 11 of 13, peak RSS fell in 11 of 13,
and process thread count moved between `−6.5%` and `+5.0%`. Twelve of 13 scenarios stayed at
`0` ticks over `50 ms`; 400 bots on superflat logged `1` tick over `50 ms` and `0` over `100 ms`
(v1.2.12: 0 over 50 ms):

| Scenario | `v1.2.12` avg / `p99` (ms) | **`v1.2.13` avg / `p99`** | Delta avg / p99 | Peak RSS (`v1.2.13`) | Threads |
|---|---:|---:|---:|---:|---:|
| 800 bots · fixture · view 10 | `10.64 / 19.58` | **`10.38 / 20.10`** | `-2.4% / +2.7%` | `1,397.9 MiB` | 100 → 105 |
| 400 bots · fixture · view 10 | `8.40 / 17.16` | **`8.27 / 16.24`** | `-1.6% / -5.3%` | `601.6 MiB` | 95 → 98 |
| 200 bots · fixture · view 16 | `6.77 / 11.92` | **`6.80 / 11.29`** | `+0.4% / -5.3%` | `449.1 MiB` | 91 → 91 |
| 800 bots · fixture · view 6 | `6.75 / 15.63` | **`6.48 / 14.01`** | `-4.0% / -10.4%` | `1,072.9 MiB` | 106 → 109 |
| 800 bots · standing still | `5.16 / 18.21` | **`5.09 / 18.21`** | `-1.3% / -0.0%` | `673.6 MiB` | 95 → 95 |
| 400 bots · fixture · view 6 | `4.84 / 15.30` | **`5.00 / 15.01`** | `+3.3% / -1.9%` | `490.2 MiB` | 91 → 94 |
| 400 bots · 10 forceloaded chunks | `4.92 / 13.64` | **`4.90 / 13.60`** | `-0.5% / -0.3%` | `503.4 MiB` | 94 → 92 |
| 1,000 bots · fixture · view 2 | `4.31 / 10.66` | **`4.45 / 9.87`** | `+3.2% / -7.5%` | `1,006.1 MiB` | 93 → 93 |
| 400 bots · 1 ms join storm | `2.36 / 9.92` | **`2.32 / 7.75`** | `-1.6% / -21.9%` | `329.6 MiB` | 112 → 110 |
| 400 bots · fixture · view 2 | `2.28 / 11.69` | **`2.28 / 11.18`** | `+0.1% / -4.4%` | `332.7 MiB` | 83 → 83 |
| 400 bots · superflat | `1.16 / 10.63` | **`1.27 / 9.69`** | `+9.7% / -8.8%` | `241.9 MiB` | 97 → 96 |
| 100 bots · fixture · view 2 | `0.93 / 2.33` | **`0.89 / 2.23`** | `-4.5% / -4.5%` | `170.9 MiB` | 93 → 87 |
| 100 bots · superflat | `0.35 / 0.51` | **`0.37 / 0.54`** | `+7.8% / +6.1%` | `130.5 MiB` | 93 → 96 |

- **800 bots · view 10:** per-metric medians of 5 runs are `10.38 / 20.10 ms`, with peak RSS
  `1,397.9 MiB` (`+8.0%` vs v1.2.12 `1,293.8 MiB`) and `100 → 105` threads, `0` ticks over
  `50 ms`. Individual runs spread `9.92–10.70 ms` average, `18.39–22.02 ms` p99 and
  `1,171.9–1,505.6 MiB` peak RSS; this is the largest spread in the matrix, so treat sub-5% moves
  as noise.
- **1,000 bots · view 2:** median average `4.45 ms` (`+3.2%`), p99 `9.87 ms` (`-7.5%`), peak RSS
  `1,006.1 MiB` (`-4.0%` vs v1.2.12 `1,047.7 MiB`), threads `93`.
- **Tick time is flat within host drift:** the v1.2.13 code changes are in worldgen and the
  waypoint locator, not the region tick. 400 bots on superflat recorded the only tick over
  `50 ms` (`1`, vs `0` in v1.2.12) and no scenario recorded a tick over `100 ms`.
- **Host load:** the recorded 1-minute load at run start was `0.96–10.58`; the high end includes
  decay from the previous in-process 800–1,000-bot run and is not a matched-load A/B.

## Post-release tick-path optimizations (Wave 47, 2026-12-16)

This section records follow-up work on the `yxshadxw/main` development branch after the v1.2.13
release; it is **not** part of the release medians above. The build is `--release`
(`lto = "fat"`, `codegen-units = 1`) and the two scenarios were run once each (30 s walk,
`BOTS_ONLY_FIXTURE=1`) on the same shared host, so the tick totals are single runs and should
be read with the host drift noted above.

| Area | Change |
|---|---|
| `ferrite-entity` natural spawn | 16-block dense player-cell grid; a boolean `any_player_within_min` check (24-block threshold) runs before the spawn table lookup and the full nearest-player distance is deferred until an entry is actually picked; empty biome/structure tables no longer scan every player three times per chunk. Per-category structure override lists avoid probing structures that have no override for the category. |
| `ferrite-server` spawn/region | Spawn-chunk candidate filter uses a player bounding-box lower bound instead of a per-chunk bitmap. Tracking keeps adaptive dirty-target/observer scans and skips static observer emits; empty-hand name lookups and sleep scans short-circuit; extra `mobs/*` stage timers were added. |

| Scenario (single run) | v1.2.13 release median avg / p99 | Post-release avg / p99 (ms) | Delta avg / p99 | Peak RSS (post) | Ticks > 50 ms |
|---|---:|---:|---:|---:|---:|
| 800 bots · fixture · view 10 | `10.38 / 20.10` | **`9.54 / 19.20`** | `−8.1% / −4.5%` | `1,135 MiB` | 0 |
| 1,000 bots · fixture · view 2 | `4.45 / 9.87` | **`4.36 / 9.41`** | `−2.1% / −4.7%` | `1,064 MiB` | 1 |

Stage timings per region call (same `--release` binary before and after this pass):

| Scope | Before (ms/call) | After (ms/call) | Change |
|---|---:|---:|---:|
| `mobs/natural` (800 / view 10) | `1.245` (`946.5 ms / 760`) | **`0.465`** (`351.7 ms / 756`) | **`−62.8%`** |
| `mobs/natural` (1,000 / view 2) | `0.190` (`148.5 ms / 783`) | **`0.131`** (`103.1 ms / 788`) | **`−31.0%`** |
| `region-tick/entities` (800 / view 10) | `2.908` | **`2.158`** | **`−25.8%`** |
| `track/core` (800 / view 10) | `1.354` | `1.405` | `+3.8%` (drift) |
| `region-tick/players` self (800 / view 10) | `0.754` | `0.763` | `+1.2%` (drift) |

Raw logs for the post-release runs are kept outside the repository
(`/tmp/bench_opt4/` and `/tmp/bench_opt5/` on the build host) and were not added to the
committed report matrix.

## Post-release tick-path optimizations (Wave 48, 2026-12-16)

This follow-up was measured with a fresh `--release` build (`lto = "fat"`, `codegen-units = 1`,
`mimalloc`) on the same shared host, one 30 s walk run per scenario (`BOTS_ONLY_FIXTURE=1`).
The 800/view 10 run had `0` ticks over `50 ms`; the 1,000/view 2 run had `1` tick over `50 ms`
and `0` over `100 ms`, so the 1,000/view 2 p99 move is treated as noise.

| Area | Change |
|---|---|
| `ferrite-bench` harness & UI | The harness now passes production `ServerConfig::default()` shared compression into `World::start_configured`, so tracking and fluid broadcasts use the shared pre-framed path. Added the 10 missing Korean/English control labels in `ui/app.js` and a regression test that checks every `data-i18n` key; `site/assets/app.js` no longer overwrites the "showing top N" status text. |
| `ferrite-entity` falling & `ferrite-server` containers | `tick_falling_blocks_into` walks the dense store columns instead of allocating `keys().to_vec()` and doing three hash lookups per entity. `container_tickers` reuses the source-revision block-entity cache instead of rescanning held chunks every region tick. |
| `ferrite-server` wake & entity passes | `wake_loaded_chunks` builds source/open bitsets from one palette pass per section and skips same-liquid seam cells before `wake_seam_cell` (8 s release-dev profile: wake `291 → 220 ms`, fluid wake `108 → 65 ms`). After any entity spawn, the live per-category presence flags are refreshed so a naturally spawned mob no longer forces the absent item/projectile/falling passes to run. |
| CLI/docs/site | Unified `fetch`, `convert` and `plugin-convert` documentation under `ferrite-server` subcommands; the standalone `ferrite-fetch` is documented as the fresh-checkout build bootstrap only. |

| Scenario (single run) | `v1.2.13` release median avg / p99 | Wave 47 avg / p99 (ms) | **Wave 48 avg / p99 (ms)** | Delta vs `v1.2.13` avg / p99 | Peak RSS (Wave 48) | Ticks > 50 ms |
|---|---:|---:|---:|---:|---:|---:|
| 800 bots · fixture · view 10 | `10.38 / 20.10` | `9.54 / 19.20` | **`8.57 / 17.71`** | **`−17.5% / −11.9%`** | `910.1 MiB` (`723.6` steady, `−34.9%` peak) | 0 |
| 1,000 bots · fixture · view 2 | `4.45 / 9.87` | `4.36 / 9.41` | **`4.35 / 10.09`** | `−2.2% / +2.2%` | `840.3 MiB` (`657.4` steady, `−16.5%` peak) | 1 |

800/view 10 stage timings per region call in the Wave 48 run: `region-tick`
`6.41 ms`, `track/core` `1.46 ms`, `spawn_pass` `0.53 ms`, `after/falling` `0.27 ms`,
`region-tick/players` `1.02 ms`, `region-random` `1.08 ms`. Threads: `80` (800/view 10),
`81` (1,000/view 2). Raw logs are outside the repository at
`/tmp/bench_opt6/final800v10.log` and `/tmp/bench_opt6/final1000v2.log`.

## Post-release tick-path optimizations (Wave 49–52, 2026-12-16)

This pass was measured with a fresh `--release` build (`lto = "fat"`, `codegen-units = 1`,
`mimalloc`) on the same shared host, one 30 s walk run per scenario (`BOTS_ONLY_FIXTURE=1`).
The 800/view 10 run had `0` ticks over `50 ms`; the 1,000/view 2 run had `1` tick over
`50 ms` and `0` over `100 ms`, so its p99 move is treated as noise (same as Wave 48).

| Area | Change |
|---|---|
| `ferrite-entity` tracker | Bitset-aware emit targets (`EmitTarget::{Offline, Bits}`) replace per-viewer packet loops for full broadcasts; `send_changes_arc` emits a broadcast once against its viewer bitset. `track_framed_cached` now emits one shared framed stream per tick when every viewer receives the same bytes and splits shared + per-viewer personal streams otherwise (`Outbound::SharedFramedBytes` / `SharedFramedBatch`) so each viewer still gets one send. Added a focused shared/partial/offline framed-tracking test. |
| `ferrite-server` tick path | Cached `Column` ticking masks in `anvil` (`ticking_chunk_arc` reuses the construction-time mask; dirty columns recompute on demand); `PalettedContainer::get_in_bounds` removes duplicate bounds/Option checks from `Chunk::block`; random-tick `SampleAction` lookup table removes per-sample `BlockProps` and turtle-egg lookups; `ChunkReadCache::clear` early-returns for unused caches; wake seam bitsets/scratch + precomputed `SeamInfo`, batched/deduped gravity, in-place `VisibilityCache::refresh` coordinates and random-tick section hoisting from Wave 49. |
| `ferrite-entity` falling | Resting falling blocks wedged in a full-collision cell take the `move_entity` result directly instead of running the collision search every tick (flags and 600-tick removal preserved). |
| `ferrite-world` / worldgen parity | Village terrain parity remains `3840/3840` columns in 16 chunks (100.0000%, every non-village column 256/256); `terrain_bench` remains bit-exact with hash `7f1092f91dd440a0`. |

| Scenario (single run) | `v1.2.13` release median avg / p99 | Wave 48 avg / p99 (ms) | **Wave 49–52 avg / p99 (ms)** | Delta vs Wave 48 avg / p99 | Delta vs `v1.2.13` avg / p99 |
|---|---:|---:|---:|---:|---:|
| 800 bots · fixture · view 10 | `10.38 / 20.10` | `8.57 / 17.71` | **`7.91 / 14.54`** | **`−7.7% / −17.9%`** | **`−23.8% / −27.7%`** |
| 1,000 bots · fixture · view 2 | `4.45 / 9.87` | `4.35 / 10.09` | **`4.08 / 10.89`** | `−6.2% / +8.0%` (noise, 1 tick > 50 ms) | `−8.3% / +10.4%` |

- **800/view 10:** `p50` `7.62 ms`, `p90` `9.85 ms`, `p99.9` `41.15 ms`, steady RSS
  `706.7 MiB` (Wave 48 `723.6`, `−2.3%`), peak RSS `1,028.8 MiB`, threads `82`, CPU `257.0 s`.
- **1,000/view 2:** `p50` `3.78 ms`, `p90` `5.87 ms`, `p99.9` `28.77 ms`, steady RSS
  `694.5 MiB` (Wave 48 `657.4`, `+5.6%`), peak RSS `1,029.1 MiB`, threads `84`, CPU `248.6 s`.

800/view 10 stage timings per region call in the Wave 49–52 run: `region-tick`
`5.92 ms` (Wave 48 `6.41`), `track/core` `1.26 ms` (Wave 48 `1.46`), `spawn_pass`
`0.30 ms` (Wave 48 `0.53`), `after/falling` `0.31 ms` (Wave 48 `0.27`), `region-random`
`0.99 ms` (Wave 48 `1.08`), `region-tick/players` `1.07 ms` (Wave 48 `1.02`).
Raw logs for this pass are in the build workspace at `target/prof/final800v10.log` and
`target/prof/final1000v2.log` (not committed).

## Post-release worldgen feature-path optimizations (Wave 53, 2026-12-17)

Continuation of the worldgen work after Wave 49–52. The earlier part of this pass (uncommitted)
converted the `matching_blocks`/`matching_fluids` predicate sets and block-tag tests to per-state
bitmaps (`tag_state_bitmap`, `name_bitmap`) and sized the vegetation `merged_overlay` map from the
previous chunk on the thread. This continuation removed the remaining per-candidate allocation and
hash cost in the feature host path:

| Area | Change |
|---|---|
| `ferrite-server` ore features | `Host::biome` returns `Cow<'_, str>`; `biome_name_of` returns `&str` (borrowed from the registry, with a once-built static fallback table) so biome-filter checks allocate no `String`. Biome-name sets (`Entry::biomes`, `Host::chunk_biomes`, the 3×3 nearby sets) use `FxSet` instead of `std::HashSet` (FxHash instead of SipHash13), and `apply_with_overlay` keeps the nine shared `Arc` biome sets instead of cloning all names into one union set per step. |
| `ferrite-server` feature reads/writes | `World::index` and `Tile::index` use unsigned range checks; `World::block_at` is split into an inline in-chunk fast path and an `#[inline(never)]` out-of-chunk path; the `top_layer_modification` step (`freeze_top_layer` only) skips creating the 1.77 MB neighbour tile and copying the overlay into it, since it only reads and writes its own chunk. |
| `ferrite-server` host / overlay | `OreHost` and `DimHost` use shifts/masks for chunk and column coordinates and skip the fallible layer conversion; `DimHost::biome` reads the biome id directly from the generator. `cross_chunk_overlay` is pre-sized from the previous chunk on the thread so it no longer rehashes while it grows. |

Single-run `worldgen_bench` (`seed 12345`, full `RustGenerator::generate`, same shared host; the
host load average moved between runs, so treat these as directional):

| Workload | Post-handoff (`wg_run4`) | **Wave 53 (`wg_run8`)** | Delta |
|---|---:|---:|---:|
| Overworld scaling, 1 thread (256 ch × 5) | `33.6 cps` | **`34.7 cps`** | **`+3.3%`** |
| Overworld scaling, 4 threads | `129.1 cps` | **`132.6 cps`** | `+2.7%` |
| Overworld scaling, 12 threads | `209.6 cps` | **`216.3 cps`** | **`+3.2%`** |
| Overworld dimension, 1 thread (128 ch × 3) | `32.3 cps` | **`34.1 cps`** | **`+5.6%`** |
| Overworld dimension, 4 / 12 threads | `122.7 / 204.3 cps` | **`126.9 / 207.6 cps`** | `+3.4% / +1.6%` |
| Nether, 12 threads | `311.9 cps` | **`319.8 cps`** | `+2.5%` |
| End, 12 threads | `3,119.2 cps` | `3,047.9 cps` | `−2.3%` (noise) |

Two attempted tile changes were reverted after measuring a regression: probing the overlay lazily
on every tile miss added a hash probe per first-touched neighbour cell (`−8%` at 12 threads), and
tracking dirty tile cells to clear only those made host-filled read cells pay a push plus clear
(`−5%`). Output remains bit-identical: `ore_features` 39/39, `game::rust_gen` 112 passed / 6
ignored (checksums, village terrain parity 3840/3840, structure starts and fortress parity).
Raw logs are in the build workspace at `target/prof/wg_run4.log` and `target/prof/wg_run8.log`
(not committed).

## Post-release worldgen feature-path optimizations (Wave 54, 2026-12-17)

Follow-up on the Wave 53 feature and worldgen work. The main win was replacing the per-step
recreation of the dense neighbour tile with one persistent tile per chunk generation, so
cells cached from the immutable neighbour terrain and all feature writes stay valid across
decoration steps, and tile-covered writes no longer do an overlay hash insert:

| Area | Change |
|---|---|
| `ferrite-server` ore features / tile | One persistent `Tile` per chunk generation across all feature steps and origins (initialised once instead of once per step, saving repeated 1.77 MB fills and overlay copies). Tile-written cells are authoritative and skip the `OverlayMap` insert; the tile layout makes `z` contiguous for the ore sphere scans. Structure feature pieces (`place_standalone`) share the same tile. Vegetation and `top_layer_modification` run with `propagate=false`, so the unused 42k-entry cross-chunk vegetation overlay merge is skipped. |
| `ferrite-server` feature host / overlays | `OverlayMap` uses packed `u64` keys and a custom Murmur-fmix64 `OverlayHasher` (FxHash's low bits collided badly on packed coordinates); packed `merged_overlay`/`undo` entries; `place_ore` hoists the inner point values and breaks on the `dr <= 0` pruning case; `OreHost::with_terrain` is inlined into the host closures; `zoomed_quart` returns to the direct loop after the thread-local memo showed no gain. Jigsaw template/pool/def/decoration caches and pool-alias lookups use `FxMap` and avoid a `String` allocation per lookup; biome tag sets use `FxMap` and `biome_in_tag`/`StructureTerrain` avoid per-call `String`/`Vec` allocation. |
| `ferrite-worldgen` noise / density | AVX2 8-cell outer transform (`min(primary(interpolated), noodle)` with the same `c * 0.5` squeeze arithmetic), packed hash extraction and SSE smooth plus manual SIMD horizontal lerp in `sample_and_lerp_8x_avx2`, AVX2 gradient/lerp path for the 2-layer `sample_and_lerp_corners_avx2`, AVX2 coordinate preparation in `LegacyNetherNoise::get_avx2`/`get_8x_xz_avx2`, transparent wrapper peeling in `sample_block` and `compute_cached`. |
| `ferrite-worldgen` material / aquifer | `Ctx::apply` flattens sequence leaf/condition children into the sequence loop; `Aquifer::status` is inlined with `status_slow` out of line; `material` uniform-cell caching only caches uniform results (a lazily filled biome grid can turn a non-uniform cell uniform later). Surface biome-grid seeding from section biomes was **removed**: it changed RTree `lastResult` tie order and failed the pinned rare-biome surface checksum. |

Single-run `worldgen_bench` (`seed 12345`, release, same shared host; the host load varies, so
treat these as directional):

| Workload | Wave 53 (`wg_run8`) | **Wave 54** | Delta |
|---|---:|---:|---:|
| Overworld scaling, 1 thread (256 ch × 5) | `34.7 cps` | **`40.9 cps`** | **`+17.9%`** |
| Overworld scaling, 4 threads | `132.6 cps` | **`159.0 cps`** | **`+19.9%`** |
| Overworld scaling, 12 threads | `216.3 cps` | **`265.6 cps`** | **`+22.8%`** |
| Overworld dimension, 1 thread (128 ch × 3) | `34.1 cps` | **`40.2 cps`** | **`+17.9%`** |
| Overworld dimension, 4 / 12 threads | `126.9 / 207.6 cps` | **`154.2 / 262.1 cps`** | `+21.5% / +26.3%` |
| Nether, 12 threads | `319.8 cps` | **`387.5 cps`** | **`+21.2%`** |
| End, 12 threads | `3,047.9 cps` | **`3,749.9 cps`** | **`+23.0%`** |

`terrain_bench` (release, 64 chunks) ran `2838.3 / 2852.6 / 2846.0 us/chunk` (median
`2846.0`, best observed `2800.0`) with the bit-exact hash `7f1092f91dd440a0`. The
`sample_and_lerp_8x_avx2` packed-hash transpose experiment regressed the bench to
`2934–2968 us/chunk` and was reverted.

Output checks: `worldgen_hash` matches all 8 expected seeds in both release-dev and release;
`ore_features` 39/39; the pinned rare-biome surface checksum passes after removing the biome
grid seeding. Raw logs: `target/prof/perf_1t_dev*.data` (not committed).

## Worldgen (`v1.2.12 → v1.2.13`)

| Workload | `v1.2.12` | **`v1.2.13`** | Delta |
|---|---:|---:|---:|
| Overworld, 1 thread (256 ch × 5) | `28.0 cps` | **`28.4 cps`** | `+1.4%` |
| Overworld, 12 threads (256 ch × 5) | `170.1 cps` | **`176.9 cps`** (peak at 12) | **`+4.0%`** (6.23× scaling, 51.9% efficiency) |
| Overworld, 12 threads (128 ch × 3) | `152.7 cps` | **`154.9 cps`** (`6.455 ms/ch`) | `+1.4%` |
| Nether, 12 threads (128 ch × 3) | `300.3 cps` | **`300.2 cps`** (`3.331 ms/ch`) | `-0.0%` |
| End, 12 threads (128 ch × 3) | `2,795.6 cps` | **`3,084.4 cps`** (`0.324 ms/ch`) | **`+10.3%`** |
| Terrain + surface (`terrain_bench`, 64 ch) | `3.95–3.99 ms/chunk` | **`3.26–3.33 ms/chunk`** (3 runs: 3.29 / 3.26 / 3.33) | **`~−17%`** · bit-exact hash `7f1092f91dd440a0` |

The terrain-only gain is the largest single-thread worldgen improvement of the 1.2.x line;
the full generator path (terrain + structures + decoration, counted by `worldgen_bench`) moves
less because terrain is roughly a fifth of that path. The 1,000 chunks/s worldgen stretch goal
was **not** reached; output remains bit-identical to vanilla. Raw worldgen rows are in
[`worldgen-1213-full.csv`](worldgen-1213-full.csv).

> **Host topology note (checked 2026-12-16).** The 12 logical CPUs are 6 physical Xeon 8358
> cores with 2 SMT threads each (`/sys/devices/system/cpu/cpu*/topology/thread_siblings_list`
> pairs `0-1` … `10-11`). The 12-thread result of `6.23×` is therefore about all of the
> physical-core scaling (`6` cores) plus a small SMT gain, not a `51.9%` parallel-efficiency
> shortfall. More threads cannot raise this number on this host; only single-thread speedups can.

## Microbenchmarks (carried from 1.2.2, unchanged)

| Workload | Result |
|---|---:|
| `.fworld` FWRD zstd full save, 64 chunks | `45.68 ms` (`1.78 ms` incremental, `0.15 ms` cold load) |
| Anvil 4-region parallel (LZ4) | `35.59 ms` (`1.81×` vs serial Zlib) |
| SLP sequential / pipelined | `8,881.5 / 12,218.7 req/s` |
| Pre-generation 512 / 1,024 / 2,048 chunks | `118.2 / 106.7 / 113.8 ch/s` (`1.86× / 1.49× / 1.41×`) |
| 200-player chunk fan-out | `69.34 ms → 0.36 ms` (`195.2×`, SharedFrame) |
| Heightmaps / raycasts | `15.3 µs/chunk` / `41.0 ns/ray` |

## Charts and raw data

- [`latency-tail.png`](latency-tail.png) — avg and p99 tick time, v1.2.12 vs v1.2.13
- [`delta-v129.png`](delta-v129.png) — percent change per scenario
- [`bench-version-delta.png`](bench-version-delta.png) — tick-time trend across releases
- [`bench-stages.png`](bench-stages.png) — per-region-tick stage breakdown
- [`bench-worldgen.png`](bench-worldgen.png) — worldgen thread scaling and dimensions
- [`bench-join.png`](bench-join.png) / [`bench-resources.png`](bench-resources.png) — join time, RSS and CPU
- [`compare-join-memory.png`](compare-join-memory.png), [`compare-same-run.png`](compare-same-run.png),
  [`compare-mechanisms.png`](compare-mechanisms.png) — comparison and mechanism charts

Raw scenario logs: [`raw/full/reps/`](raw/full/reps/). Worldgen: [`worldgen-1213-full.csv`](worldgen-1213-full.csv).
Microbenchmark logs: [`slp-122.log`](slp-122.log), [`flush-122.log`](flush-122.log).

## Post-release worldgen deep optimization (Wave 55, 2026-12-18)

Second continuation on the same uncommitted tree, focused on the remaining single-thread
worldgen hotspots.

| Area | Change |
|---|---|
| `ferrite-server` ore features | `Tile` storage changed from 4×4×4 cube blocks to x-y-z row-major (`(lx * depth + ly) * 48 + lz`), so sphere rows and vertical scans stay contiguous and prefetchable. `place_ore` computes all y-row masks for one x in one AVX2 call (`sphere_row_masks_avx2`), hoists AVX2 detection, and skips zero masks and zero-fresh rows. `ocean_floor_reaches` scans clamped heights with unchecked pointers. |
| `ferrite-server` rules / density | `rule_matches` has an inline fast leaf check (`Tag`/`Block`/`Height`) and an out-of-line recursive slow path. `compute_cached` wrapper peel was split from `compute_cached_peeled`, and `cached_child` calls the peeled body directly. |
| `ferrite-worldgen` noise | `LegacyNetherNoise::get_avx2` 2-layer path interleaves the permutation lookups of both layers (`sample_corners_2x_avx2`), hiding dependent byte-load latency; shared gradient dot and lerp moved to `corners_from_packed`. |
| `ferrite-worldgen` aquifer / material / chunk | `Aquifer::compute_substance` selects the 3 smallest of 12 candidates with AVX2 `(distance, late-first)` keys (`top3_avx2`) with the scalar path as fallback. `fill_base_terrain` hoists cell coordinates and uses unchecked cell slices in the fill closure. `build_surface` removes `block_at` closure bounds checks and scans below-surface stone with unchecked in-range indices. |
| `ferrite-worldgen` ore vein | `sample_block` is an inline non-recursive wrapper (wrapper peel + `Interpolated` grid/`Constant`) with the recursive work in `sample_block_slow`. |

Release `terrain_bench` A/B on the shared host (same tree, old binary saved before the
Wave 55 edits; 3 runs each, best-of-5 per run):

| Run | Old release (µs/chunk) | New release (µs/chunk) |
|---|---:|---:|
| 1 | 2669.0 | 2441.1 |
| 2 | 2676.6 | 2395.2 |
| 3 | 2664.1 | 2378.3 |
| Median | 2669.0 | **2395.2** (`−10.3%`) |

Both binaries report the bit-exact terrain hash `7f1092f91dd440a0`. `worldgen_hash` md5 is
`cfa1b6d3c337f6f4e3f4da6f0afdd3de`. Profiled release-dev `worldgen_1t` samples fell from
6188 (dev66) to 5923 (dev74).

Reverted: branchless `ImprovedNoise::grad_dot` (bit-exact, but `PerlinNoise::get_value` rose
from 1.99% to 4.46%). Earlier rejected experiments (surface biome-grid seeding, packed-hash
transpose, overlay-on-tile-miss, dirty tile clearing, etc.) remain untouched.

Verification: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`,
`git diff --check`; `ferrite-worldgen --lib` 56/56; `ore_features` 39/39; pinned
`overworld_multi_seed_checksums_are_stable`, `overworld_surface_rare_biomes_checksum_is_stable`
(`11552378414217048615`) and `overworld_full_generation_checksum_is_stable` all pass.
Frozen-ocean oracle test was blocked by missing `vanilla/26.3/oracle-world-full`; resolved in Wave 56 below.

## Post-release worldgen deep optimization (Wave 56, 2026-12-18)

Follow-up on the same uncommitted tree. The frozen-ocean oracle test is unblocked by generating
`vanilla/26.3/oracle-world-full` locally with the official 26.3 server jar (seed 777, Java 25).
The world forceloads overworld `(496,240)..(735,479)` and `(-256,1312)..(-113,1455)` plus the
nether `(-112,-112)..(127,127)`; `.mca` region files are written by the server and gitignored.

| Area | Change |
|---|---|
| `ferrite-worldgen` noise | `FloatPerlin::sample_and_lerp_nx_avx2<LANES, SMEARED>` replaces the fixed 8-lane routine: smeared blends pass `<8,true>`, plain stacks `<8,false>`, and 4/6-layer tails specialize their hash work. Plain stacks no longer load/smooth the y fraction twice. `LegacyNetherNoise::get_avx2` skips the repeated 4-lane prep for a 4-layer tail and hashes only six lanes for a 6-layer tail. |
| `ferrite-worldgen` noise | `AvxArrays` precomputes `y0_i`/`y0_r` from each layer's wrapped origin once; `get_avx2` uses those slices when `y == 0.0` instead of preparing y coordinates per call. |
| `ferrite-worldgen` ore vein | `sample_block` evaluates shift-free `DensityFunction::Noise` leaves directly without entering the recursive slow path; shifted noises keep the existing path. |
| `ferrite-server` ore features | `try_block` hoists the block-state bitset word index/bit mask/bounds check out of the target loop for `Tag`/`Block` rules. |

Release `terrain_bench` A/B against the Wave 55 binary (same host, alternating runs, best-of-5
per run):

| Run | Wave 55 release (µs/chunk) | Wave 56 release (µs/chunk) |
|---|---:|---:|
| 1 | 2420.2 | 2365.1 |
| 2 | 2387.6 | 2359.6 |
| 3 | 2412.2 | 2357.7 |
| Median | 2412.2 | **2359.6** (`−2.2%`) |

Both binaries report terrain hash `7f1092f91dd440a0`; `worldgen_hash` md5 is
`cfa1b6d3c337f6f4e3f4da6f0afdd3de`. Release-dev `worldgen_1t 64 8` profiling (dev75) puts
`place_ore` 9.78%, `get_avx2` 6.88%, `material::apply` 4.93%, `biome_slow` 4.80%,
`OreHost::block` 4.52%, `block_at` 4.44% at the top.

Frozen-ocean oracle test now runs:
`cargo test -p ferrite-server --lib game::rust_gen::tests::frozen_ocean_matches_the_26_3_server -- --ignored --nocapture`
→ `1 passed; 0 failed` (51.39s). Output counts: snow vanilla 419 / ours 418,
snow_block 420 / 406, ice 11140 / 11141, packed_ice 6312 / 6313, blue_ice 101 / 101;
the test passes without `FROZEN_STRICT` (same pre-existing non-strict parity counts as the
first run on the oracle world).

Reverted Wave 56 experiments (no gain or slower): ore-candidate software prefetch (batch and
next-bit, −0.5~1%), `Tile` y-x-z transpose, and per-neighbour-chunk slab tile layout (neutral
or −0.9%). Earlier rejected experiments remain untouched.

Verification: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
`git diff --check`; `ferrite-worldgen --lib` 56/56; `ferrite-server ore_features` 39/39;
`worldgen_hash` md5 and `terrain_bench` hash unchanged; frozen-ocean oracle test 1/1.

## Post-release worldgen deep optimization (Wave 57, 2026-12-18)

Follow-up on the same uncommitted tree, focused on ore-feature chunk writes and neighbour reads.
No `ferrite-worldgen` code changed in this wave; the terrain hash is unaffected.

| Area | Change |
|---|---|
| `ferrite-server` ore features | `Tile` is split into a presence bitmap (`Vec<Cell<u64>>`, ~110 KB) and a values array (`Vec<Cell<u16>>`) that is reused across chunks without clearing. Cells unused by features stay absent and are read as raw terrain from the host instead of being copied into the tile. |
| `ferrite-server` ore features | `Scratch` caches the last neighbour raw chunk (slice pointer, `min_y`, air state). `Host::raw_chunk(cx, cz)` was added with a default `None`; `OreHost` and `DimHost` implement it. `World` falls back to the host only when the chunk changes. |
| `ferrite-server` ore features | `sphere_row_masks_avx2` skips the z scan for rows where `xd2 + y_square >= 1.0`. |
| `ferrite-server` ore features | `do_place` precomputes x squares with `fill_squares_avx2` alongside the y squares instead of recomputing scalar squares inside the x loop. |
| `ferrite-server` ore features | `cached_state(&'static str)` memoises block-state lookups per thread; hot `default_state` string lookups were replaced with it. Origin-chunk reads/writes in `block_at`/`set_world_block` skip the repeated bounds check after `index()`. |

Release `worldgen_1t 64 5 1` A/B against the Wave 56 binary (alternating 4 pairs, median of the
stable reps 2~4 of all runs):

| Binary | Run medians (chunks/s) | Median (chunks/s) |
|---|---|---:|
| Wave 56 | 34.94 / 34.66 / 35.15 / 35.08 | 35.01 |
| Wave 57 | 36.12 / 35.85 / 35.88 / 36.15 | **36.00** (+2.8%) |

`worldgen_hash` md5 is `cfa1b6d3c337f6f4e3f4da6f0afdd3de` and `terrain_bench` hash is
`7f1092f91dd440a0` (release build `2376.0 us/chunk`, best of 5).

Verification: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
`git diff --check`; `ferrite-server ore_features` 39/39; pinned
`overworld_full_generation_checksum_is_stable`, `overworld_multi_seed_checksums_are_stable` and
`overworld_surface_rare_biomes_checksum_is_stable` pass; frozen-ocean oracle test 1/1 (50.69s).
Earlier rejected experiments remain untouched and were not retried.

## Post-release worldgen deep optimization (Wave 58, 2026-12-18)

Follow-up on the same uncommitted tree, covering terrain noise, surface material rules and
ore-feature replay. Bit-identical worldgen: `worldgen_hash` md5 `cfa1b6d3c337f6f4e3f4da6f0afdd3de`,
`terrain_bench` hash `7f1092f91dd440a0`, pinned checksum tests pass.

| Area | Change |
|---|---|
| `ferrite-worldgen` noise | `LegacyNetherNoise` has a dedicated two-layer AVX2 path (`get_pair_avx2`); coordinate prep stays in two-lane registers and the pair sampler is inlined. `sample_corners_2x_avx2`/`corners_from_packed` are `#[inline(always)]` with the same mask sequence preserved (`setr_ps` broadcast-sub). |
| `ferrite-worldgen` biome/material | Biome noise `fast_caves` helper; the eight jitter-corner squared terms are cached per column/quart cell; `biome_slow` computes the nearest corner as two independent four-corner groups (first-index tie order preserved). |
| `ferrite-worldgen` material | `Program` stores the flattened rule tree as a `u32` token stream with separate condition and ore-vein tables instead of recursive `Op` dispatch. `Cond` discriminants are sparse (`#[repr(u8)]`), removing the indirect jump table from `apply`'s condition test. |
| `ferrite-server` ore features | `block_at` keeps the cached raw-chunk hit inline and outlines only the chunk switch; `try_block` is out-of-line to shrink `place_ore`'s stack frame; `place_vegetation_patch` scans a chunk-local column directly when x/z stay in the target chunk; `load_outside_slow` skips empty local/overlay hash lookups. |

Development milestones (`worldgen_1t 64 5 1`, reps 2~4): Wave 57 dev ~35.8–36.0 chunks/s →
early Wave 58 ~38.1 (+5.9%); making `biome_slow` scalar again and outlining `try_block` added
+1.6~1.7%; sparse `Cond` tags cut `apply` self time 5.67% → 5.34% (jump table gone, full run
neutral to +0.5%); vegetation column scan added +0.8%.

Release A/B (`worldgen_1t 64 5 1`, alternating binaries, four runs per binary, median of stable
reps 2~4 across all runs):

| Binary | Stable reps (chunks/s, all runs) | Median (chunks/s) | Change |
|---|---|---:|---:|
| Wave 57 release | 35.59 35.92 36.56 / 35.75 35.81 36.11 / 36.04 35.77 36.43 / 35.45 36.37 36.78 | 35.98 | — |
| Wave 58 release | 38.38 39.24 38.59 / 38.56 38.92 40.01 / 38.23 38.52 39.17 / 37.98 39.08 39.92 | **38.76** | **+7.7%** |

Release `terrain_bench` (alternating runs, best of 5): Wave 57 2389.2 / 2383.4 µs/chunk → Wave 58
2282.5 / 2270.2 µs/chunk, median 2386.3 → **2276.4 µs/chunk** (−4.6% time, +4.8% throughput);
both report hash `7f1092f91dd440a0`.

Reverted Wave 58 experiments: a second-level presence bitmap (`Tile.upper`) plus vegetation
position-vector pooling regressed full worldgen ~2% and was reverted; an out-of-line AVX2 nearest-corner helper raised `biome_slow` total 6.49% → 6.88% with call overhead and was replaced by the
inlined scalar balanced groups. Earlier rejected experiments were not retried.

Verification: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`;
`ferrite-worldgen --lib` 56/56; `ferrite-server ore_features` 39/39; pinned
`overworld_full_generation_checksum_is_stable`, `overworld_multi_seed_checksums_are_stable`,
`overworld_surface_rare_biomes_checksum_is_stable` pass; frozen-ocean oracle test 1/1 (51.64s);
`worldgen_hash` md5 and terrain bench hash unchanged.
