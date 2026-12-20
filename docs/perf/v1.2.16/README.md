# Ferrite v1.2.16 performance report

Fresh release-LTO measurements on 2026-12-20. All bot, worldgen, terrain and comparison numbers in this report were measured for v1.2.16; no earlier release values are carried in.

## Environment

- Host: 12 logical vCPU Xeon 8358, 62 GiB RAM, shared host. Matrix 1-minute load at run start ranged **1.00–9.13**; external comparison started at load 3.18.
- Build: release LTO binaries (`target/release/ferrite-server`, `target/release/ferrite-bench`, `target/release/examples/worldgen_bench`, `terrain_bench`).
- Date: 2026-12-20 (matrix 11:16–11:33 UTC; external comparison 11:47–12:03 UTC, Leaf 100-bot load rerun at 12:02 UTC after the first boot-detection attempt failed).
- Bot matrix: per-metric median of 2 runs per scenario, 3 runs for 800 bots/view 10 (27 runs total); server and bot clients share one process for the in-process matrix, so RSS/CPU include bot clients.
- `worldgen_bench`: Overworld scaling 256 chunks × 5 reps for 1–12 threads; dimensions 128 chunks × 3 reps. Seed 12345.
- `terrain_bench`: 5 release runs, best of 5 over 64 chunks.
- External comparison: Ferrite v1.2.16 release LTO vs Paper 26.3-251-main@da964e3 (2026-11-14T13:23:20Z), Folia 26.3-26-ver/26.3.x@eca40f9 (2026-11-19T04:43:55Z), Purpur 26.3-2660-HEAD@a040e50 (2026-11-18T23:30:22Z), Leaf 26.3-22-ver/26.3@3ab8807 (2026-11-07T22:01:24Z). Fresh clean world per server, `online-mode=false`, `white-list=false`, `enforce-whitelist=false`, `view-distance=8`, `simulation-distance=8`, `level-seed=0`, `max-players=500`, `spawn-protection=0`, `127.0.0.1:25650`. JVMs `-Xms1G -Xmx4G` (OpenJDK 25).

## Full 13-scenario bot matrix (v1.2.16)

| Scenario | Avg ms | p50 | p90 | p99 | p99.9 | Max | Peak RSS MiB | Threads | Join p50 ms | Join p99 ms | CPU % | Recv MiB/s | >50 / >100 ms ticks |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 800 bots · Fixture view 10 | 7.336 | 7.117 | 9.020 | 13.408 | 24.041 | 40.283 | 960.8 | 85 | 41.052 | 1268.251 | 719.9 | 71.30 | 0 / 0 |
| 400 bots · Fixture view 10 | 6.396 | 5.995 | 7.764 | 15.235 | 23.918 | 30.184 | 568.1 | 82 | 3.188 | 61.084 | 706.0 | 70.20 | 0 / 0 |
| 800 bots · Fixture view 6 | 5.416 | 4.787 | 7.752 | 15.367 | 26.207 | 34.687 | 1025.2 | 84 | 35.431 | 927.764 | 720.6 | 69.06 | 0 / 0 |
| 200 bots · Fixture view 16 | 5.334 | 5.030 | 6.839 | 8.969 | 20.599 | 26.157 | 447.1 | 78 | 3.977 | 17.215 | 324.4 | 38.67 | 0 / 0 |
| 400 bots · Fixture view 6 | 4.165 | 3.731 | 5.331 | 13.427 | 15.136 | 19.764 | 522.2 | 84 | 2.738 | 67.132 | 486.8 | 50.13 | 0 / 0 |
| 400 bots · forceload ×10 | 4.117 | 3.648 | 5.348 | 12.607 | 21.677 | 31.843 | 537.4 | 82 | 2.892 | 62.133 | 498.3 | 50.22 | 0 / 0 |
| 1,000 bots · Fixture view 2 | 4.058 | 3.710 | 5.575 | 10.427 | 42.213 | 46.392 | 1058.2 | 76 | 41.451 | 1353.909 | 678.7 | 48.76 | 0 / 0 |
| 800 bots · standing still | 3.978 | 3.004 | 5.653 | 16.337 | 21.221 | 33.693 | 695.5 | 83 | 3.201 | 50.446 | 219.0 | 25.92 | 0 / 0 |
| 400 bots · Fixture view 2 | 2.359 | 2.120 | 2.849 | 10.986 | 13.407 | 26.135 | 353.1 | 74 | 2.717 | 31.574 | 388.3 | 35.35 | 0 / 0 |
| 400 bots · 1 ms join storm | 2.235 | 2.045 | 2.774 | 6.004 | 12.896 | 28.031 | 355.3 | 84 | 3.976 | 79.770 | 443.5 | 37.72 | 0 / 0 |
| 400 bots · Superflat | 1.069 | 0.927 | 1.044 | 5.998 | 11.015 | 16.808 | 261.5 | 82 | 2.832 | 51.722 | 404.0 | 33.17 | 0 / 0 |
| 100 bots · Fixture view 2 | 0.896 | 0.736 | 1.337 | 2.567 | 3.960 | 9.338 | 175.2 | 68 | 1.894 | 6.290 | 43.1 | 3.46 | 0 / 0 |
| 100 bots · Superflat | 0.371 | 0.316 | 0.403 | 1.192 | 2.772 | 8.973 | 138.8 | 65 | 1.822 | 6.785 | 36.9 | 2.19 | 0 / 0 |

Key rows: 800 bots/view 10 averaged **7.336 ms** with p99 **13.408 ms**, max 40.283 ms, 0 ticks over 50 ms and 0 over 100 ms, 960.8 MiB peak RSS (server + bots). 1,000 bots/view 2 averaged 4.058 ms with p99 10.427 ms and 1058.2 MiB. 200 bots/view 16 averaged 5.334 ms with p99 8.969 ms.

Raw logs: `docs/perf/v1.2.16/raw/full/reps/<scenario>-r<rep>.log`. Matrix script: [`tools/bench_matrix_v1_2_16.sh`](../../../tools/bench_matrix_v1_2_16.sh).

### Top tick stages at 800 bots/view 10

| Stage | Self ms | Total ms | Calls | % of tick |
|---|---:|---:|---:|---:|
| `region-tick/players` | 515.4 | 733.7 | 786 | 1467.4% |
| `region-fluids/advance` | 349.5 | 349.5 | 744 | 699.0% |
| `global-tick/entity-tracking` | 264.4 | 264.4 | 786 | 528.8% |
| `region-tick/region/refresh` | 127.9 | 127.9 | 786 | 255.8% |
| `region-tick/fire` | 27.2 | 27.2 | 786 | 54.5% |
| `region-tick/finish` | 11.9 | 195.3 | 786 | 390.6% |
| `region-tick/entities` | 11.4 | 1488.4 | 786 | 2976.9% |
| `region-tick/hoppers` | 7.9 | 7.9 | 786 | 15.8% |
| `region-fluids/updates` | 6.6 | 6.6 | 744 | 13.3% |
| `region-tick/track-entities` | 4.1 | 1081.4 | 786 | 2162.7% |
| `region-tick/gravity-redstone` | 2.2 | 229.5 | 786 | 458.9% |
| `region-tick/buttons-and-block-updates` | 1.5 | 269.0 | 786 | 538.0% |

Stage values are total over the median-average run; `% of tick` is per-call or per-run scaling as printed by Ferrite's profiler. Full report is in `raw/full/reps/fix800v10-r*.log`.

## Worldgen (`worldgen_bench`)

### Overworld thread scaling (256 chunks × 5 reps)

| Threads | Median cps | Min–max cps | Speedup | Efficiency | p50 ms | p99 ms |
|---:|---:|---:|---:|---:|---:|---:|
| 1 | 100.7 | 72.9–101.9 | 1.00× | 100.0% | 9.00 | 18.18 |
| 2 | 191.0 | 188.3–195.1 | 1.90× | 94.8% | 9.48 | 17.26 |
| 3 | 278.4 | 277.3–282.4 | 2.76× | 92.1% | 9.73 | 18.47 |
| 4 | 367.6 | 366.9–370.3 | 3.65× | 91.3% | 9.87 | 18.44 |
| 5 | 448.4 | 434.8–450.7 | 4.45× | 89.1% | 9.97 | 19.64 |
| 6 | 522.0 | 500.9–526.2 | 5.18× | 86.4% | 10.38 | 20.59 |
| 7 | 540.9 | 501.7–544.9 | 5.37× | 76.7% | 12.07 | 25.87 |
| 8 | 554.5 | 549.4–558.0 | 5.51× | 68.8% | 13.15 | 31.03 |
| 9 | 575.8 | 565.4–582.9 | 5.72× | 63.5% | 14.46 | 29.78 |
| 10 | 594.7 | 580.5–597.9 | 5.91× | 59.1% | 15.43 | 32.84 |
| 11 | 600.2 | 599.4–609.0 | 5.96× | 54.2% | 16.35 | 33.55 |
| 12 | 617.6 | 596.9–619.8 | 6.13× | 51.1% | 17.16 | 35.66 |

Overworld scaling reaches **617.6 cps** at 12 threads, **6.13×** over 1 thread at **51.1%** efficiency. The 1,000 cps target remains unreached.

### Dimensions (128 chunks × 3 reps)

| Dimension | Threads | Median cps | Min–max cps | ms/chunk | p99 ms |
|---|---:|---:|---:|---:|---:|
| Overworld | 1 | 98.3 | 91.8–101.7 | 10.176 | 15.01 |
| Overworld | 4 | 364.8 | 359.9–366.1 | 2.741 | 16.57 |
| Overworld | 12 | 592.0 | 588.0–602.6 | 1.689 | 39.92 |
| Nether | 1 | 142.9 | 69.1–144.1 | 6.998 | 10.30 |
| Nether | 4 | 559.9 | 557.5–559.9 | 1.786 | 10.09 |
| Nether | 12 | 861.7 | 859.7–870.4 | 1.160 | 29.73 |
| End | 1 | 624.7 | 600.9–639.0 | 1.601 | 2.67 |
| End | 4 | 2,466.3 | 2,460.6–2,543.5 | 0.405 | 2.32 |
| End | 12 | 3,906.9 | 3,523.8–3,934.8 | 0.256 | 6.24 |

Raw CSV: [`worldgen-1216.csv`](worldgen-1216.csv), log: [`worldgen-1216.log`](worldgen-1216.log).

## Terrain and output hashes

- `terrain_bench` 5 runs (µs/chunk): 1477.9, 1500.4, 1467.2, 1486.4, 1453.2; **median 1477.9 µs/chunk**; hash `7f1092f91dd440a0`.
- `worldgen_hash` md5: `cfa1b6d3c337f6f4e3f4da6f0afdd3de` ([worldgen-hash-1216.txt](worldgen-hash-1216.txt)).
- Terrain log: [`terrain-1216.log`](terrain-1216.log).

## Same-host external comparison (100 and 400 bots)

| Server | Bots | Status | Boot s | Wall s | Join p50 / p90 / p99 / max ms | Walk s | Recv MiB/s | RSS ready MiB | Peak RSS MiB | CPU % |
|---|---:|---|---:|---:|---|---:|---:|---:|---:|---:|
| ferrite | 100 | ok | 1.02 | 40.57 | 4.88 / 34.79 / 57.30 / 58.45 | 40.60 | 4.82 | 77.4 | 436.6 | 29.0 |
| ferrite | 400 | ok | 1.02 | 42.20 | 10.48 / 91.63 / 146.68 / 160.83 | 42.20 | 20.38 | 77.3 | 654.7 | 47.3 |
| paper | 100 | ok | 11.07 | 42.84 | 2149.15 / 2263.17 / 2326.62 / 2326.78 | 42.80 | 5.42 | 1448.0 | 1662.5 | 265.0 |
| paper | 400 | ok | 11.07 | 64.54 | 10830.25 / 17751.53 / 20453.34 / 20527.13 | 64.50 | 17.95 | 1438.1 | 2431.8 | 442.5 |
| folia | 100 | ok | 11.07 | 50.37 | 5582.99 / 9047.53 / 9708.95 / 9976.06 | 50.40 | 5.07 | 1406.9 | 1602.2 | 225.9 |
| folia | 400 | failed | 10.07 | 300.03 | 0.00 / 0.00 / 0.00 / 0.00 | 0.00 | 0.00 | 1414.0 | 2028.7 | 80.0 |
| purpur | 100 | ok | 11.07 | 42.88 | 2323.86 / 2354.40 / 2374.35 / 2379.62 | 42.90 | 5.55 | 1423.8 | 1619.2 | 265.0 |
| purpur | 400 | ok | 11.06 | 66.95 | 11761.88 / 18810.83 / 21547.34 / 22012.05 | 66.90 | 17.72 | 1410.4 | 2629.4 | 443.5 |
| leaf | 100 | ok | 11.06 | 42.89 | 2315.57 / 2353.27 / 2363.55 / 2365.00 | 42.90 | 5.53 | 1322.7 | 1631.6 | 255.7 |
| leaf | 400 | ok | 12.07 | 63.91 | 6592.32 / 15827.66 / 19344.89 / 19422.56 | 63.90 | 18.20 | 1367.2 | 3561.1 | 421.8 |

**Method.** Each server ran in `.depot/compare-v1.2.16/<server>` with a freshly deleted world/log directory before each run. Configuration: `online-mode=false`, `white-list=false`, `enforce-whitelist=false`, `view-distance=8`, `simulation-distance=8`, `level-seed=0`, `max-players=500`, `spawn-protection=0`, bind `127.0.0.1:25650`. JVMs: `java -Xms1G -Xmx4G -jar <jar> --nogui` (OpenJDK 25). Ferrite: `target/release/ferrite-server --headless` with `FERRITE_VANILLA_ROOT=vanilla/26.3/generated`.

The same release `ferrite-bench --cli N` external client connected `N=100` and `N=400` bots with `BOTS_ADDR=127.0.0.1:25650`, `BOTS_VIEW=8`, `BOTS_STAGGER_MS=5`, `BOTS_WALK_SECS=30`, `BOTS_SETTLE_SECS=10`. Each bot waits 10 s after joining, then walks for 30 s sending one small random position move per second. The external client also sends `client_tick_end` after each move: vanilla-family servers accept one position packet per client tick and reset that gate only on `client_tick_end`; without it Paper/Folia/Purpur/Leaf kick the bot with `Invalid move player packet received`. Ferrite ignores the packet. This change is in `crates/ferrite-bench/src/harness.rs` (`run_external` only).

**Definitions.** Join time is measured per bot by the client from TCP connect until the first play-ready state; boot time is time from server process launch until readiness (`Done (` or Ferrite listener line) and is recorded separately. Wall time is from bot client start to exit. RSS is read from `/proc/<pid>/status` (`VmRSS` ready, `VmHWM` peak). CPU is `/proc/<pid>/stat` utime+stime delta divided by wall time (boot excluded); process CPU can exceed 100% across threads. Throughput is bytes received by all bots divided by walk duration. Bot clients run in a separate process, so their CPU/RSS are not included in the server figures.

**Result notes.** Folia 400-bot run failed in the join phase: bots timed out / server closed connections and the harness aborted after the 300 s join barrier; its row records the failed run's boot, wall and peak RSS, with join/walk/throughput values zero. Paper 400-bot run completed with much slower joins (p50 10,830.25 ms, p99 20,453.34 ms) and a longer 64.54 s wall because all bots must finish joining before the 30 s walk begins. Ferrite 400-bot p50 was 10.48 ms and p99 146.68 ms. External comparison is one fresh run per server per bot load on a shared host and is not a tuned A/B; no server-side TPS/MSPT probe is used for the JVM servers, and join time is not a real client loading-screen measurement.

Raw outputs: `docs/perf/v1.2.16/raw/compare/<server>-<bots>.{meta,out}` and `server-<server>-<bots>.log`; script: [`tools/bench_compare_v1_2_16.sh`](../../../tools/bench_compare_v1_2_16.sh); metrics: [`metrics.json`](metrics.json); charts: [`latency-tail.png`](latency-tail.png), [`bench-join.png`](bench-join.png), [`bench-resources.png`](bench-resources.png), [`bench-stages.png`](bench-stages.png), [`bench-worldgen.png`](bench-worldgen.png), [`compare-bukkit.png`](compare-bukkit.png).

## Reproduce

```sh
source tools/env.sh
export FERRITE_VANILLA_ROOT=$PWD/vanilla/26.3/generated
cargo build --release -p ferrite-bench --bin ferrite-bench -p ferrite-server --bin ferrite-server
tools/bench_matrix_v1_2_16.sh docs/perf/v1.2.16/raw/full/reps
cargo run --release -p ferrite-server --example worldgen_bench -- docs/perf/v1.2.16/worldgen-1216.csv
tools/bench_compare_v1_2_16.sh docs/perf/v1.2.16/raw/compare
python3 tools/bench_metrics_v1_2_16.py
python3 tools/bench_charts_v1_2_16.py
python3 tools/write_perf_report_v1_2_16.py
```
