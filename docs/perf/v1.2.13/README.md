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
