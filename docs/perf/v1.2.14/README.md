# Ferrite v1.2.14 (MC 26.3 / Proto 777) — Release Benchmark Report

Measured on the 1.2.14 tree (Waves 47–59, 2026-12-18) on the shared 12-vCPU
`Intel(R) Xeon(R) Platinum 8358 CPU @ 2.60GHz`, 62 GiB RAM, Linux, Rust Edition 2024,
`--release` (`lto = "fat"`, `codegen-units = 1`, `mimalloc`).

This report reruns the full 13-scenario bot matrix against the v1.2.13 baseline on the same
host, adds detailed worldgen thread scaling (1–12 threads) and per-dimension results at
1/4/12 threads, and repeats `terrain_bench` five times. Output remains bit-identical:
`terrain_bench` hash `7f1092f91dd440a0` and `worldgen_hash` md5
`cfa1b6d3c337f6f4e3f4da6f0afdd3de`. Storage, SLP, pre-generation and fan-out microbenchmarks
are carried from 1.2.2 in [`metrics.json`](metrics.json); raw logs are in
[`raw/full/reps/`](raw/full/reps/) and [`worldgen-1214.log`](worldgen-1214.log) +
[`worldgen-1214-run2.log`](worldgen-1214-run2.log).

![Ferrite v1.2.14 full matrix](latency-tail.png)

> **Host and method.** The host was otherwise idle; the recorded 1-minute load at each bot run
> start is listed in the raw logs and in `metrics.json`. Every scenario was run 2 times
> (800/view 10: 3 times); numeric bot-matrix metrics are per-metric medians across those runs.
> Bot clients run in the same process as the server, so CPU, RSS and timer lateness include
> them. The 13-scenario matrix ran on 2026-12-18 while the v1.2.13 baseline in the comparison
> columns is the 2026-12-16 release rerun from [`../v1.2.13/metrics.json`](../v1.2.13/metrics.json):
> both use the same shared host and method, but this is **not** a matched-load A/B, so small
> moves are host drift.

## What changed in Waves 47–59 (`v1.2.13 → v1.2.14`)

| Wave | Area | Key changes |
|---|---|---|
| **47–48** | Tick path, spawn, wake | Dense player-cell grid + deferred nearest-player lookup; AABB spawn-candidate filter; shared compressed server config in the harness; falling blocks walk dense store columns; container tickers reuse source-revision caches; wave-loaded chunks build source/open bitsets from one palette pass and skip same-liquid seam cells; live entity-presence flags refresh after spawn. |
| **49–52** | Tracking, tick passes | Bitset-aware emit targets and shared framed tracking broadcasts; cached column ticking masks; duplicate-free `PalettedContainer::get_in_bounds`; random-tick sample lookup table; hoisted section work and in-place visibility refresh; resting wedged falling-block short-circuit. |
| **53–54** | Feature host, persistent tile | One persistent neighbour `Tile` per chunk generation across all feature steps; packed `u64` overlay keys with `OverlayHasher`; `FxSet`/`FxMap` biome and jigsaw lookup tables; shared `Arc` biome sets; row-major tile storage; AVX2 outer density transforms, packed gradient rows, SSE smooth/floor, flattened material program, uniform-only material cache. |
| **55–58** | Ore features, noise, material | Tile presence bitmap + reusable values; cached raw neighbour chunk; AVX2 sphere row masks, x-square precomputation and zero-mask skips; hoisted rule bitset checks; cached block-state lookups; Fast `FloatPerlin` lane specializations, precomputed y coordinates, interleaved two-layer `LegacyNetherNoise` sampling, AVX2 top-3 aquifer selection; sparse `Cond` tags and flattened `u32` material program; split in-chunk/out-of-chunk `block_at`; outlined `try_block`; chunk-local vegetation column scan. |
| **59** | Safe origin replay, biome prefilter | Bounded per-shard origin write cache replays context-independent steps (local modifications, underground structures, surface structures) across neighbour target chunks; every attempted write (including no-op writes and out-of-target candidates) is captured so replay matches block/block-entity output. Per-origin biome-set prefilter skips entries whose biome set cannot intersect the origin cells. Lakes/geodes (step 1) and underground decoration (step 7) are context-dependent and recomputed; caching them failed the pinned full checksum. |

Two experiments were measured and reverted: biome-grid seeding (broke the rare-biome surface
checksum; documented as a prohibited retry) and `#[inline(always)]` `block_at`/inlined `is_air`
(regressed single-thread worldgen by ~4–5% through code growth). A Wave 59 development A/B on
`worldgen_1t 64 5 1` (Wave 58 dev vs final Wave 59 dev, alternating 3×3 runs, stable reps 2–4)
moved the median from `37.70` to `39.18 chunks/s` (+3.9%); the release build below includes
all waves 47–59.

## Headline bot matrix (`v1.2.13 → v1.2.14`)

- **800 bots · view 10 (3 runs):** average **8.17 ms** vs v1.2.13 `10.38` (**−21.3%**), p99 **16.77 ms** vs `20.10` (**−16.6%**), peak RSS **934.0 MiB** vs `1,397.9` (**−33.2%**), threads `87` vs `105`. Median run set: 0 ticks over 50 ms; one of the three reps logged 1 tick over 50 ms and none over 100 ms.
- **400 bots · view 10:** average **6.77 ms** (`−18.2%`), p99 **16.27 ms** (`+0.2%`, flat), peak RSS **570.0 MiB** (`−5.3%`).
- **200 bots · view 16:** average **5.74 ms** (`−15.6%`), p99 **10.61 ms** (`−6.0%`).
- **Across the matrix:** average tick time fell in **9 of 13** scenarios, p99 in **6 of 13** and peak RSS in **3 of 13**; small moves in the lighter scenarios are shared-host drift and p99 variance. No scenario recorded a tick over 100 ms; 800/view 6 recorded 1 tick over 50 ms in its median run set.
- **1,000 bots · view 2:** average **4.37 ms** (`−1.7%`), p99 **11.27 ms** (`+14.3%`, mixed/noise), peak RSS **1,048.2 MiB** (`+4.2%`).

| Scenario | v1.2.13 avg / p99 (ms) | **v1.2.14 avg / p99 (ms)** | Delta avg / p99 | Peak RSS | Threads |
|---|---:|---:|---:|---:|---:|
| 800 bots · fixture · view 10 | `10.38 / 20.10` | **`8.17 / 16.77`** | `−21.3% / −16.6%` | 934.0 MiB | 105 → 87 |
| 400 bots · fixture · view 10 | `8.27 / 16.24` | **`6.77 / 16.27`** | `−18.2% / +0.2%` | 570.0 MiB | 98 → 82 |
| 200 bots · fixture · view 16 | `6.80 / 11.29` | **`5.74 / 10.61`** | `−15.6% / −6.0%` | 450.5 MiB | 91 → 81 |
| 800 bots · fixture · view 6 | `6.48 / 14.01` | **`6.27 / 17.22`** | `−3.3% / +22.9%` | 1,015.4 MiB | 109 → 84 |
| 800 bots · standing still | `5.09 / 18.21` | **`4.31 / 17.78`** | `−15.3% / −2.4%` | 686.0 MiB | 95 → 80 |
| 400 bots · fixture · view 6 | `5.00 / 15.01` | **`4.55 / 14.09`** | `−8.9% / −6.2%` | 506.8 MiB | 94 → 82 |
| 400 bots · fixture · view 2 | `2.28 / 11.18` | **`2.43 / 11.44`** | `+6.3% / +2.4%` | 353.0 MiB | 83 → 73 |
| 1,000 bots · fixture · view 2 | `4.45 / 9.87` | **`4.37 / 11.27`** | `−1.7% / +14.3%` | 1,048.2 MiB | 93 → 84 |
| 400 bots · 1 ms join storm | `2.32 / 7.75` | **`2.48 / 11.72`** | `+6.6% / +51.2%` | 352.5 MiB | 110 → 82 |
| 100 bots · fixture · view 2 | `0.89 / 2.23` | **`0.94 / 2.55`** | `+6.1% / +14.3%` | 172.1 MiB | 87 → 66 |
| 400 bots · superflat | `1.27 / 9.69` | **`1.15 / 6.95`** | `−9.3% / −28.3%` | 259.1 MiB | 96 → 80 |
| 100 bots · superflat | `0.37 / 0.54` | **`0.38 / 0.89`** | `+0.5% / +65.8%` | 138.3 MiB | 96 → 66 |
| 400 bots · 10 forceloaded chunks | `4.90 / 13.60` | **`4.49 / 12.67`** | `−8.2% / −6.9%` | 529.1 MiB | 92 → 82 |

- All 13 scenarios are listed in [`metrics.json`](metrics.json) with per-scenario p50/p90/p99.9/max,
  join p50/p90/p99/max, phase timings, RSS growth, CPU seconds, throughput and top-12 stage
  breakdown. Stage rows and details come from the median-average run.
- Scenario definitions match `tools/bench_matrix_v1_2_14.sh` / `tools/bench_metrics_v1_2_14.py`:
  30 s walk, server view 2 unless noted, client view 10. 800/view 10 has 3 runs; every other
  scenario has 2 runs (v1.2.13 used 3, with 5 for 800/view 10).

## Detailed worldgen benchmarks

`worldgen_bench` (seed 12345, full `RustGenerator::generate`: terrain + structures +
decoration, no lighting/serialization). Two complete runs were combined for the tables below:
10 scaling reps per thread count (5 per run) and 6 dimension reps per `(dimension, threads)`
(3 per run). The `1` thread min–max includes one cold first rep at `36.5 cps` in each run;
the steady reps are `~55 cps`. Raw CSVs: [`worldgen-1214-full.csv`](worldgen-1214-full.csv)
(combined) plus [`worldgen-1214-run1.csv`](worldgen-1214-run1.csv) /
[`worldgen-1214-run2.csv`](worldgen-1214-run2.csv).

### Overworld thread scaling (256 chunks × 5 reps per run, 2 runs)

| Threads | Median cps | Min–max | Speedup | Efficiency | p50 ms | p99 ms |
|---:|---:|---:|---:|---:|---:|---:|
| 1 | **55.6** | 36.5–55.9 | 1.00× | 100.0% | 17.08 | 35.63 |
| 2 | **110.6** | 108.5–111.8 | 1.99× | 99.4% | 17.07 | 35.73 |
| 3 | **164.1** | 162.0–165.4 | 2.95× | 98.4% | 17.17 | 36.89 |
| 4 | **217.4** | 216.0–220.3 | 3.91× | 97.7% | 17.21 | 36.19 |
| 5 | **265.8** | 264.2–270.5 | 4.78× | 95.6% | 17.51 | 36.59 |
| 6 | **311.7** | 302.5–317.4 | 5.60× | 93.4% | 17.69 | 39.09 |
| 7 | **318.3** | 288.5–323.3 | 5.72× | 81.8% | 18.99 | 44.29 |
| 8 | **321.6** | 312.9–332.2 | 5.78× | 72.3% | 22.55 | 53.67 |
| 9 | **332.8** | 328.0–336.8 | 5.98× | 66.5% | 24.87 | 61.00 |
| 10 | **340.3** | 323.5–344.6 | 6.12× | 61.2% | 27.98 | 63.94 |
| 11 | **346.4** | 327.8–350.8 | 6.23× | 56.6% | 30.01 | 68.34 |
| 12 | **351.3** | 348.2–357.0 | 6.32× | 52.6% | 31.03 | 76.51 |

### Dimension throughput (128 chunks × 3 reps per run, 2 runs)

| Dimension | 1 thread cps / ms/ch | 4 threads cps / ms/ch | 12 threads cps / ms/ch | 12T p99 ms |
|---|---:|---:|---:|---:|
| Overworld | 54.2 / 18.453 | 207.4 / 4.821 | **340.8 / 2.935** | 63.83 |
| Nether | 118.7 / 8.428 | 465.2 / 2.150 | **724.1 / 1.381** | 29.80 |
| End | 739.1 / 1.353 | 2820.2 / 0.355 | **4485.6 / 0.223** | 5.37 |

- The 1-thread scaling number (`55.6 cps`) is **+95.8%** vs v1.2.13's `28.4 cps`; 12-thread
  scaling (`351.3 cps`) is **+98.6%** vs `176.9 cps` and scales `6.32×` on the 12-logical-CPU
  host (6 physical Xeon cores with SMT; see the v1.2.13 topology note). The 4-thread v1.2.13-era
  reference is the Wave 53 report's `132.6 cps`; v1.2.13's release report published 1, 12 and
  per-dimension rows only.
- Dimension 12-thread vs v1.2.13: Overworld `154.9 → 340.8 cps` (+120.0%), Nether
  `300.2 → 724.1 cps` (+141.2%), End `3,084.4 → 4,485.6 cps` (+45.4%).
- **Terrain+surface** (`terrain_bench`, 64 chunks, best of 5; five runs):
  `2,268.2 / 2,236.0 / 2,273.5 / 2,263.5 / 2,266.6 µs/chunk` — median `2,266.6 µs/chunk`,
  best `2,236.0` (v1.2.13 report: `3,260–3,330 µs/chunk`, ~−30.5%). Every run prints the
  bit-exact hash `7f1092f91dd440a0` ([`terrain-1214.log`](terrain-1214.log)).
- **Output hashes:** `worldgen_hash` md5 `cfa1b6d3c337f6f4e3f4da6f0afdd3de`; pinned checksum
  tests pass (`overworld_full_generation_checksum_is_stable` = `1953490932214804893`,
  multi-seed, rare-biome surface, village terrain `3840/3840` columns, frozen-ocean oracle
  non-strict counts unchanged).

## Where the tick time goes (800 bots / view 10)

| Stage (per region call) | v1.2.13 ms | **v1.2.14 ms** | Change |
|---|---:|---:|---:|
| `region-tick/entities` | 2.861 | **2.263** | −20.9% |
| `region-tick/track-entities` | 1.821 | **1.499** | −17.7% |
| `region-tick/players` | 1.010 | **1.020** | +1.0% |
| `region-fluids/advance` | 0.510 | **0.486** | −4.5% |
| `region-tick/buttons-and-block-updates` | 0.435 | **0.347** | −20.3% |
| `global-tick/entity-tracking` | 0.842 | **0.327** | −61.1% |
| `region-tick/gravity-redstone` | 0.410 | **0.294** | −28.3% |
| `region-tick/finish` | 0.288 | **0.260** | −9.6% |
| `region-tick/containers` | 0.147 | **0.152** | +3.4% |
| `region-tick/hoppers` | 0.031 | **0.054** | +75.3% |
| `region-tick/fire` | 0.021 | **0.047** | +121.0% |
| `region-fluids/updates` | 0.010 | **0.010** | −2.0% |

## Detailed scenario table

| Scenario | avg | p50 | p90 | p99 | p99.9 | max | Peak RSS | CPU % | join p50 / p99 | Threads | >50 ms |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 800 bots · fixture · view 10 | 8.170 | 7.633 | 10.299 | 16.774 | 37.239 | 48.58 | 934.0 MiB | 710% | 51.8 / 1068.1 ms | 87 | 0 |
| 400 bots · fixture · view 10 | 6.768 | 6.338 | 8.302 | 16.267 | 18.934 | 26.31 | 570.0 MiB | 696% | 3.5 / 61.9 ms | 82 | 0 |
| 200 bots · fixture · view 16 | 5.738 | 5.362 | 7.611 | 10.613 | 16.032 | 23.48 | 450.5 MiB | 330% | 4.2 / 17.6 ms | 81 | 0 |
| 800 bots · fixture · view 6 | 6.266 | 5.335 | 9.014 | 17.218 | 45.466 | 63.43 | 1,015.4 MiB | 695% | 38.0 / 1056.2 ms | 84 | 1 |
| 800 bots · standing still | 4.312 | 3.247 | 6.121 | 17.780 | 22.048 | 32.67 | 686.0 MiB | 218% | 3.1 / 37.9 ms | 80 | 0 |
| 400 bots · fixture · view 6 | 4.555 | 3.956 | 6.028 | 14.085 | 17.918 | 32.69 | 506.8 MiB | 493% | 2.8 / 51.9 ms | 82 | 0 |
| 400 bots · fixture · view 2 | 2.429 | 2.183 | 3.062 | 11.442 | 13.095 | 15.04 | 353.0 MiB | 404% | 2.5 / 45.1 ms | 73 | 0 |
| 1,000 bots · fixture · view 2 | 4.369 | 3.925 | 5.852 | 11.271 | 31.534 | 38.81 | 1,048.2 MiB | 686% | 27.8 / 1167.9 ms | 84 | 0 |
| 400 bots · 1 ms join storm | 2.476 | 2.076 | 2.944 | 11.716 | 20.128 | 48.00 | 352.5 MiB | 436% | 4.5 / 86.1 ms | 82 | 0 |
| 100 bots · fixture · view 2 | 0.939 | 0.797 | 1.412 | 2.546 | 3.785 | 11.45 | 172.1 MiB | 44% | 2.0 / 5.3 ms | 66 | 0 |
| 400 bots · superflat | 1.152 | 0.974 | 1.102 | 6.952 | 12.032 | 33.66 | 259.1 MiB | 401% | 2.8 / 47.2 ms | 80 | 0 |
| 100 bots · superflat | 0.375 | 0.338 | 0.429 | 0.892 | 2.544 | 8.66 | 138.3 MiB | 39% | 1.8 / 4.7 ms | 66 | 0 |
| 400 bots · 10 forceloaded chunks | 4.493 | 4.040 | 5.788 | 12.670 | 15.869 | 30.53 | 529.1 MiB | 503% | 2.9 / 64.0 ms | 82 | 0 |

## Comparison with other Bukkit-family servers

These competitor numbers are published snapshots from 2026-11-23 (same-run sequential test,
Ferrite `5e76edd2`, view 10, one run per point) and 2026-12-01 (external harness, 100 bots,
view 8, seed 0, one run each). They were **not** rerun against 1.2.14 and are **not** a
same-run A/B with this report's repo-harness rows. Full method notes: [`../v1.2.13/README.md`](../v1.2.13/README.md)
and the comparison section in the top-level [README](../../../README.md#why-ferrite-is-faster).

| Server | 100-bot join p50 (external) | 100-bot peak RSS (external) | 400-bot join p50 (same run) | 400-bot TPS | 400-bot peak RSS |
|---|---:|---:|---:|---:|---:|
| **Ferrite** | **45.59 ms** (1.2.0) | **142.8 MB** (1.2.0) | **72 ms** (`5e76edd2`) | **20.0** | **981 MiB** |
| Paper 26.3 | 602.62 ms | 2,585.6 MB | 12,556 ms | 12.8 | 2,483 MiB |
| Folia 26.3 | 3,427 ms | 2,526.9 MB | did not finish (275/400) | — | 1,704 MiB at 200 |
| Purpur 26.3 | — | — | 11,555 ms | 20.0 | 3,034 MiB |
| Leaf | — | — | 11,107 ms | 20.0 | 4,468 MiB |
| Pumpkin 0.2.2 | 113.98 ms | 625.0 MB | — | — | — |
| Vanilla 26.3 | 181.73 ms | 2,095.3 MB | — | — | — |

What Ferrite does better, and what it does not:

- **Joins under load:** Paper/Purpur/Leaf are single-main-thread Paper-family servers and took
  11–12.6 s to admit 400 bots in the 2026-11-23 run, where Ferrite held a 72 ms median; Folia
  uses region threads but stopped at 275/400 bots and was slower at every completed join point
  in the snapshot. In the external 100-bot harness Ferrite 1.2.0 joined 13.2× faster than
  Paper and 75.2× faster than Folia.
- **Memory:** Ferrite used 142.8 MB at 100 bots (external) vs Paper 2,585.6 MB, Folia
  2,526.9 MB, Vanilla 2,095.3 MB and Pumpkin 625 MB; at 400 bots it used 981 MiB vs
  2,483–4,468 MiB for Paper/Purpur/Leaf. The repo harness v1.2.14 100-bot superflat figure is
  1.80 ms join p50 and 138.3 MiB peak RSS (superflat, a different client and
  settings — shown for reference only, not used in the ratios).
- **TPS:** Ferrite held 20.0 TPS at 400 bots where Paper fell to 12.8 TPS; Leaf and Purpur also
  held 20.0 TPS, so no tick-time win over those two is claimed. Ferrite's tick-time advantage
  is not measured against the JVM servers' different `/mspt` metric.
- **CPU trade-off:** Ferrite used 919–944% CPU in the same-run test vs 222–473% for the JVM
  servers — it is a throughput-for-latency design, not a CPU saving.
- **Worldgen:** no other Bukkit-family server has a comparable 26.3 pure-Rust AVX2 worldgen
  measurement in this repository. Ferrite's 351.3 cps 12-thread, bit-exact 26.3 output is a
  Ferrite-specific benchmark, so no head-to-head worldgen ratio is claimed.
- **Plugins:** Paper/Folia have a much broader mature plugin ecosystem. Ferrite offers an
  embedded JVM host covering 100% of non-NMS methods in 10 core Bukkit/Paper API classes plus a
  `.jar` → Rust C-ABI v2 transpiler, but not every plugin or NMS API.

## Charts and raw data

- [`latency-tail.png`](latency-tail.png) — avg and p99 tick time, v1.2.13 vs v1.2.14
- [`delta-v129.png`](delta-v129.png) — percent change per scenario (avg and p99)
- [`bench-version-delta.png`](bench-version-delta.png) — tick-time trend across releases
- [`bench-stages.png`](bench-stages.png) — per-region-tick stage breakdown at 800/view 10
- [`bench-worldgen.png`](bench-worldgen.png) — worldgen thread scaling and per-dimension cps
- [`bench-join.png`](bench-join.png) / [`bench-resources.png`](bench-resources.png) — join, RSS, CPU
- [`compare-join-memory.png`](compare-join-memory.png), [`compare-same-run.png`](compare-same-run.png),
  [`compare-mechanisms.png`](compare-mechanisms.png) — comparison and mechanism charts

Raw bot scenario logs: [`raw/full/reps/`](raw/full/reps/). Worldgen:
[`worldgen-1214-full.csv`](worldgen-1214-full.csv), [`worldgen-1214.log`](worldgen-1214.log),
[`worldgen-1214-run2.log`](worldgen-1214-run2.log), [`terrain-1214.log`](terrain-1214.log).
Microbenchmark logs (carried from 1.2.2): [`slp-122.log`](slp-122.log),
[`flush-122.log`](flush-122.log). Structured data: [`metrics.json`](metrics.json).
