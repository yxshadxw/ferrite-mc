# Ferrite 1.2.14

> Performance release: at 800 bots/view 10 average tick time fell from 10.38 to 8.17 ms
> (−21.3%), p99 from 20.10 to 16.77 ms (−16.6%), and peak RSS from 1,398 to 934 MiB (−33.2%).
> Pure-Rust worldgen throughput nearly doubled (12 threads 176.9 → 351.3 cps; 1 thread
> 28.4 → 55.6 cps) and terrain+surface dropped from 3.26–3.33 to 2.27 ms/chunk — with
> bit-identical 26.3 output. Includes a more detailed benchmark report, thread-by-thread
> worldgen scaling, per-dimension results, and a documented comparison with Bukkit-family
> servers.

## Performance

Measured on the shared 12-vCPU Xeon 8358 host (`--release`, `lto = "fat"`,
`codegen-units = 1`, `mimalloc`) against the v1.2.13 release report on 2026-12-16. Raw logs,
`metrics.json`, charts and the full 13-scenario matrix are in
[`docs/perf/v1.2.14/README.md`](perf/v1.2.14/README.md). Both runs are on the same host but not
a matched-load A/B; individual small deltas are within shared-host drift.

### Tick path (`v1.2.13 → v1.2.14`)

The high-load scenarios improved the most; several lighter scenarios had small or mixed
moves consistent with host drift and p99 variance. Average tick time fell in 9 of 13
scenarios, p99 in 6 of 13 and peak RSS in 3 of 13. No scenario recorded a tick over 100 ms;
800/view 6 recorded 1 tick over 50 ms in its median run set and one 800/view 10 rep logged
1 tick over 50 ms (median 0; the other two reps had 0).

| Scenario | v1.2.13 avg / p99 (ms) | **v1.2.14 avg / p99 (ms)** | Delta avg / p99 | Peak RSS |
|---|---:|---:|---:|---:|
| 800 bots · fixture · view 10 | `10.38 / 20.10` | **8.17 / 16.77** | `−21.3% / −16.6%` | 934.0 MiB (−33.2%) |
| 400 bots · fixture · view 10 | `8.27 / 16.24` | **6.77 / 16.27** | `−18.2% / +0.2%` | 570.0 MiB (−5.3%) |
| 200 bots · fixture · view 16 | `6.80 / 11.29` | **5.74 / 10.61** | `−15.6% / −6.0%` | 450.5 MiB (+0.3%) |
| 400 bots · fixture · view 6 | `5.00 / 15.01` | **4.55 / 14.09** | `−8.9% / −6.2%` | 506.8 MiB (+3.4%) |
| 400 bots · superflat | `1.27 / 9.69` | **1.15 / 6.95** | `−9.3% / −28.3%` | 259.1 MiB (+7.1%) |
| 1,000 bots · fixture · view 2 | `4.45 / 9.87` | **4.37 / 11.27** | `−1.7% / +14.3%` | 1,048.2 MiB (+4.2%) |
| 100 bots · superflat | `0.37 / 0.54` | **0.38 / 0.89** | `+0.5% / +65.8%` | 138.3 MiB (+6.0%) |

Highlights behind the numbers:

- **Natural spawning:** a dense player-cell grid, a boolean within-range check before table
  lookup, and nearest-player distance deferred until a spawn entry is actually picked cut the
  `mobs/natural` stage by 62.8% (`1.245 → 0.465 ms/call` at 800/view 10 in Wave 47).
- **Tracking and entity work:** bitset-aware emit targets, one shared framed stream per tick for
  full broadcasts, cached container tickers, dense falling-block columns, early-out wake seam
  cells and refreshed entity-presence flags cut per-region entity/tracking/bookkeeping work.
- **Chunk/block reads and tick passes:** opaque ticking-column masks, duplicate-free
  `PalettedContainer::get_in_bounds`, a random-tick sample lookup table, hoisted section work,
  in-place visibility refresh, and resting-falling-block short-circuiting.
- **Joins and storage:** the harness passes the production shared compression config, so tracking
  and fluid broadcasts reuse the shared pre-framed path; 100-bot superflat join p50 is
  1.80 ms with 138.3 MiB peak RSS in the repo harness.
- **Stage detail (800/view 10, per region call):** `region-tick/entities` 2.86 → 2.26 ms
  (−20.9%), `region-tick/track-entities` 1.82 → 1.50 ms (−17.7%),
  `global-tick/entity-tracking` 0.84 → 0.33 ms (−61.1%),
  `region-tick/gravity-redstone` 0.41 → 0.29 ms (−28.3%),
  `region-tick/buttons-and-block-updates` 0.44 → 0.35 ms (−20.3%); players 1.01 → 1.02 ms.

### Worldgen (`v1.2.13 → v1.2.14`)

| Workload (`worldgen_bench`, seed 12345, release) | v1.2.13 report | **v1.2.14** | Change |
|---|---:|---:|---:|
| Overworld, 1 thread (256 chunks × reps) | `28.4 cps` | **55.6 cps** | **+95.8%** |
| Overworld, 4 threads | `132.6 cps` (Wave 53) | **217.4 cps** | **+63.9%** |
| Overworld, 12 threads | `176.9 cps` (6.23× scaling) | **351.3 cps** (6.32× scaling) | **+98.6%** |
| Overworld dimension, 12 threads | `154.9 cps` | **340.8 cps** | **+120.0%** |
| Nether, 12 threads | `300.2 cps` | **724.1 cps** | **+141.2%** |
| End, 12 threads | `3,084.4 cps` | **4,485.6 cps** | **+45.4%** |
| Terrain+surface (`terrain_bench`, 64 chunks) | `3.26–3.33 ms/ch` | **2.27 ms/ch** | **−30.5%** |

*(For the 4-thread row the only published v1.2.13-era baseline is the Wave 53 report's
`132.6 cps`; the v1.2.13 release report published 1, 12 and per-dimension rows only.)*

- **Worldgen throughput nearly doubled:** 351.3 cps at 12 threads and 55.6 cps at one thread
  (2.0× vs v1.2.13's 28.4 cps), with 6.32× thread scaling on the 12-logical-CPU host (52.6%
  parallel efficiency; 6 physical cores with SMT as documented in the v1.2.13 report).
- **Terrain+surface** ran 2,236.0–2,273.5 µs/chunk over five release runs (median 2,266.6,
  best 2,236.0) and keeps the bit-exact hash `7f1092f91dd440a0`.
- **Verification:** `worldgen_hash` md5 `cfa1b6d3c337f6f4e3f4da6f0afdd3de`; pinned
  `overworld_full_generation_checksum_is_stable` (`1953490932214804893`),
  `overworld_multi_seed_checksums_are_stable`,
  `overworld_surface_rare_biomes_checksum_is_stable`, village terrain parity (`3840/3840`
  columns) and the frozen-ocean oracle test all pass; `ferrite-worldgen` 56/56 and
  `ore_features` 39/39 pass.

## What changed

### Tick path (Waves 47–52)

- Natural-spawn player-cell grid and deferred nearest-player lookup; spawn-chunk candidate filter
  uses an AABB lower bound; tracking skips static-observer emits and empty-hand lookups.
- Shared framed tracking broadcasts (`Outbound::SharedFramedBytes` / `SharedFramedBatch`) with
  bitset emit targets; shared compression configuration passed from the harness.
- Falling blocks walk dense store columns and resting wedged blocks skip collision search; container
  tickers reuse the source-revision block-entity cache.
- Wake-loaded chunks build source/open bitsets from one palette pass and skip same-liquid seam
  cells; entity presence flags refresh after spawns; column ticking masks and random-tick sample
  tables; `PalettedContainer::get_in_bounds`; batched gravity and in-place visibility refresh.
- Unified CLI documentation for `fetch`, `convert` and `plugin-convert` under `ferrite-server`
  (the standalone `ferrite-fetch` remains the fresh-checkout bootstrap), and benchmark UI i18n
  completeness fixes.

### Worldgen and feature path (Waves 53–59)

- **Feature host and tiles:** one persistent neighbour `Tile` per chunk generation across all
  feature steps, x-y-z row-major tile layout with a presence bitmap and reusable values array,
  cached raw neighbour chunks, `Cow<'_, str>` biome names and `FxSet`/`FxMap` lookup tables,
  pre-sized overlays, and a split in-chunk/out-of-chunk `block_at` fast path.
- **Ore features:** AVX2 sphere row masks and x-square precomputation, zero-mask/zero-fresh-row
  skip, cached block-state lookups, hoisted rule bitset checks, outlined `try_block`, and direct
  chunk-local reads/writes after an index check.
- **Feature replay and biome filter (Wave 59):** a bounded per-shard origin write cache replays
  the context-independent decoration steps — local modifications, underground structures and
  surface structures — across the neighbouring target chunks that contain the same origin.
  Lakes/geodes and underground decoration read writes made by earlier origins in the same step
  and are recomputed; caching them failed the pinned full-generation checksum. A per-origin
  biome-set prefilter skips entries whose biome set cannot intersect the origin biome cells.
  Capturing records every attempted write (including no-op writes and out-of-target candidates)
  so a replayed origin produces the same block/block-entity output in every target chunk.
- **Noise, density, aquifer, material:** AVX2 outer density transforms, packed gradient rows,
  SSE smooth/floor paths, fast `FloatPerlin` lane specializations and precomputed y coordinates,
  interleaved two-layer `LegacyNetherNoise` sampling, AVX2 top-3 aquifer candidate selection,
  a flattened `u32` material program with sparse condition tags, and uniform-only material cache.
- **Structures and decoration:** persistent jigsaw template/pool/def caches in `FxMap`, faster
  biome-tag checks, and AVX2 winding/ore-vein paths as documented in the wave log.

Two experiments were tried and reverted on evidence: biome-grid seeding (broke the rare-biome
surface checksum and is documented as a prohibited retry in the v1.2.13 wave log) and
`#[inline(always)]` `block_at`/inlined `is_air` fast path (regressed single-thread worldgen by
~4–5% through code growth, so only the mild biome prefilter and safe origin cache remain).
Unsafe origin-cache steps were also excluded after the full checksum caught context-dependent
output.

## Detailed benchmarks and comparison with other Bukkit servers

The full tables (all 13 bot scenarios with avg/p50/p90/p99/p99.9/max, join, RSS, CPU,
throughput and tick stages; 1–12 thread worldgen scaling; all three dimensions at 1/4/12
threads; five terrain runs; 10 charts and raw logs) are in
[`docs/perf/v1.2.14/README.md`](perf/v1.2.14/README.md).

Ferrite's advantages against Paper/Folia/Purpur/Leaf and other servers are from previously
published comparison runs; they were **not** rerun on 1.2.14 and are not a same-run A/B with
the 1.2.14 repo-harness numbers:

| Comparison | Ferrite | Paper 26.3 | Folia 26.3 | Purpur 26.3 | Leaf | Source / caveat |
|---|---:|---:|---:|---:|---:|---|
| 100-bot join p50 (external harness) | **45.59 ms** (1.2.0) | 602.62 ms | 3,427 ms | — | — | same external harness, one run each, 2026-12-01 snapshot |
| 100-bot peak RSS (external harness) | **142.8 MB** (1.2.0) | 2,585.6 MB | 2,526.9 MB | — | — | same external harness, not rerun against 1.2.14 |
| 400-bot join p50 (same run) | **72 ms** | 12,556 ms | did not finish (275/400) | 11,555 ms | 11,107 ms | 2026-11-23 run, older Ferrite `5e76edd2`; one run per point |
| 400-bot TPS (same run) | **20.0** | 12.8 | 18.7 at 200, no 400-bot point | 20.0 | 20.0 | Leaf/Purpur also hold 20.0 TPS — no tick-time win claimed over them |
| 400-bot peak RSS (same run) | **981 MiB** | 2,483 MiB | 1,704 MiB at 200 | 3,034 MiB | 4,468 MiB | same-run snapshot; Ferrite more CPU (943% vs 446–473%) |
| Worldgen | **351.3 ch/s** 12T, bit-exact 26.3 | — | — | — | — | no other-server worldgen numbers in repo; Ferrite-only benchmark |

What this shows, and what it does not:

- **Bukkit-family servers:** Paper and its forks (Purpur, Leaf) tick on one main thread and
  showed much longer joins and higher memory in the 2026-11-23 same-run snapshot; Folia uses
  regionized threading but did not finish the 400-bot run and joined slower at every completed
  point in the external snapshot. Ferrite is pure Rust with no JVM warm-up or GC, shares
  encoded chunk frames across viewers (`SharedFrame`), and uses a compact native chunk/block
  representation, which is why joins and RSS differ.
- **Where Ferrite is not better:** it used 919–944% CPU vs 222–473% for the JVM servers in the
  same-run test; Folia and Ferrite both use parallel regions; Leaf/Purpur also hold 20 TPS at
  400 bots; Paper/Folia have broader plugin-ecosystem maturity (Ferrite's embedded JVM host
  covers 100% of non-NMS methods in 10 core Bukkit/Paper API classes, not every plugin/NMS).
  These comparisons are snapshots from 2026-11-23/12-01 on older Ferrite builds, with one run
  per point and untuned competitor settings; the 1.2.14 numbers are repo-harness measurements.
- **1.2.14-specific benchmarks:** the 13-scenario matrix now records per-scenario p99.9/max,
  CPU, throughput, join percentiles and stage breakdowns (2 runs per scenario, 3 for
  800/view 10); worldgen now reports every thread count 1–12 with min–max, speedup, efficiency
  and p99, plus all three dimensions at 1/4/12 threads and five terrain runs. Raw logs and
  `metrics.json` are committed with the report.

## Verification

- `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`
- `ferrite-worldgen --lib`: 56 passed; `ferrite-server --lib ore_features`: 39 passed
- Pinned worldgen checks: full generation `1953490932214804893`, multi-seed, rare-biome surface,
  village terrain `3840/3840` columns, frozen-ocean oracle (non-strict counts unchanged)
- `worldgen_hash` md5 `cfa1b6d3c337f6f4e3f4da6f0afdd3de`; `terrain_bench` hash
  `7f1092f91dd440a0`

## Full report

See [`docs/perf/v1.2.14/README.md`](perf/v1.2.14/README.md) for the complete benchmark tables,
charts, raw logs (`docs/perf/v1.2.14/raw/full/reps/`) and `metrics.json`.
