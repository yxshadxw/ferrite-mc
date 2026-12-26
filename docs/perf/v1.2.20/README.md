# Ferrite v1.2.20 performance report

Fresh release-LTO measurements on 2026-12-26. All bot, worldgen, terrain and comparison numbers in this report were measured for v1.2.20; no earlier release values are carried in. v1.2.20 follows v1.2.19 with vanilla-accurate worldgen blocks, fence/pane/wall and glass fixes, a once-per-tick redstone wire network, chunk packets encoded only when a viewer asks, and Nether/End terrain built once per chunk; the worldgen output changed, so the terrain and worldgen hashes differ from v1.2.19.

## Environment

- Host: 12 logical vCPU Xeon 8358, 62 GiB RAM, shared host. Matrix 1-minute load at run start ranged **0.50–5.39**; the external comparison ran separately after the matrix on the same host.
- Build: release LTO binaries (`target/release/ferrite-server`, `target/release/ferrite-bench`, `target/release/examples/worldgen_bench`, `terrain_bench`).
- Date: 2026-12-26 (matrix rerun 02:52–03:08 UTC; external comparison after the matrix).
- Bot matrix: per-metric median of 2 runs per scenario, 3 runs for 800 bots/view 10 (27 runs total); server and bot clients share one process for the in-process matrix, so RSS/CPU include bot clients. Every bot drains the join storm and waits for all bots to finish joining before starting its 30 s walk, so join p99 measures connect-to-play-ready and is not inflated by earlier bots already walking.
- `worldgen_bench`: Overworld scaling 256 chunks × 5 reps for 1–12 threads; dimensions 128 chunks × 3 reps. Seed 12345.
- `terrain_bench`: 5 release runs, best of 5 over 64 chunks.
- External comparison: Ferrite v1.2.20 release LTO vs Paper 26.3-251-main@da964e3 (2026-11-14T13:23:20Z), Folia 26.3-26-ver/26.3.x@eca40f9 (2026-11-19T04:43:55Z), Purpur 26.3-2660-HEAD@a040e50 (2026-11-18T23:30:22Z), Leaf 26.3-22-ver/26.3@3ab8807 (2026-11-07T22:01:24Z). Fresh clean world per server, `online-mode=false`, `white-list=false`, `enforce-whitelist=false`, `view-distance=8`, `simulation-distance=8`, `level-seed=0`, `max-players=500`, `spawn-protection=0`, `127.0.0.1:25650`. JVMs `-Xms1G -Xmx4G` (OpenJDK 25).

## Full 13-scenario bot matrix (v1.2.20)

| Scenario | Avg ms | p50 | p90 | p99 | p99.9 | Max | Peak RSS MiB | Threads | Join p50 ms | Join p99 ms | CPU % | Recv MiB/s | >50 / >100 ms ticks |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 800 bots · Fixture view 10 | 9.076 | 8.223 | 13.172 | 17.886 | 27.237 | 30.244 | 973.8 | 81 | 2.189 | 9.342 | 333.3 | 196.38 | 0 / 0 |
| 800 bots · Fixture view 6 | 5.774 | 4.819 | 9.062 | 13.093 | 29.556 | 56.721 | 906.5 | 80 | 2.119 | 7.702 | 250.5 | 153.16 | 1 / 0 |
| 400 bots · Fixture view 10 | 5.455 | 4.985 | 7.508 | 10.563 | 23.849 | 44.483 | 551.2 | 80 | 2.070 | 7.228 | 136.0 | 73.16 | 0 / 0 |
| 1,000 bots · Fixture view 2 | 4.707 | 4.098 | 7.187 | 9.947 | 14.918 | 16.358 | 828.7 | 74 | 2.460 | 7.543 | 275.4 | 187.52 | 0 / 0 |
| 200 bots · Fixture view 16 | 4.585 | 4.255 | 6.029 | 8.246 | 27.310 | 42.852 | 455.0 | 80 | 2.869 | 10.584 | 80.8 | 39.16 | 0 / 0 |
| 400 bots · Fixture view 6 | 3.288 | 2.737 | 4.890 | 8.441 | 14.120 | 42.636 | 503.8 | 80 | 2.027 | 5.434 | 92.3 | 50.93 | 0 / 0 |
| 800 bots · standing still | 3.274 | 3.026 | 3.901 | 5.931 | 13.794 | 43.349 | 691.4 | 80 | 2.122 | 7.829 | 93.8 | 24.62 | 0 / 0 |
| 400 bots · forceload ×10 | 3.256 | 2.678 | 4.902 | 7.606 | 21.006 | 45.479 | 533.5 | 80 | 2.042 | 6.303 | 93.1 | 50.70 | 0 / 0 |
| 400 bots · Fixture view 2 | 1.785 | 1.490 | 3.107 | 4.179 | 5.085 | 5.217 | 364.9 | 74 | 2.074 | 4.967 | 62.4 | 35.73 | 0 / 0 |
| 400 bots · 1 ms join storm | 1.724 | 1.427 | 3.058 | 4.127 | 5.151 | 9.220 | 349.9 | 88 | 2.250 | 9.556 | 63.5 | 37.47 | 0 / 0 |
| 400 bots · Superflat | 0.782 | 0.577 | 1.422 | 1.901 | 3.136 | 6.867 | 273.9 | 78 | 1.916 | 7.392 | 46.6 | 33.19 | 0 / 0 |
| 100 bots · Fixture view 2 | 0.740 | 0.649 | 1.145 | 1.762 | 2.095 | 2.713 | 175.2 | 66 | 1.994 | 3.556 | 14.7 | 3.42 | 0 / 0 |
| 100 bots · Superflat | 0.282 | 0.229 | 0.475 | 0.618 | 0.796 | 0.983 | 135.9 | 65 | 1.762 | 3.332 | 9.8 | 2.19 | 0 / 0 |

Key rows: 800 bots/view 10 averaged **9.076 ms** with p99 **17.886 ms**, max 30.244 ms, 0 ticks over 50 ms and 0 over 100 ms, 973.8 MiB peak RSS (server + bots). 1,000 bots/view 2 averaged 4.707 ms with p99 9.947 ms and 828.7 MiB. 200 bots/view 16 averaged 4.585 ms with p99 8.246 ms.

Join p50/p99 is measured per bot from its staggered connect start to play-ready. Bots wait for the full join storm before walking, so the join tail is not mixed with walk load. Raw logs: `docs/perf/v1.2.20/raw/full/reps/<scenario>-r<rep>.log`. Matrix script: [`tools/bench_matrix_v1_2_20.sh`](../../../tools/bench_matrix_v1_2_20.sh).

### Top tick stages at 800 bots/view 10

| Stage | Self ms | Total ms | Calls | % of tick |
|---|---:|---:|---:|---:|
| `region-tick/players` | 646.7 | 993.4 | 741 | 1986.8% |
| `global-tick/entity-tracking` | 327.2 | 327.2 | 741 | 654.4% |
| `region-fluids/advance` | 291.2 | 291.2 | 716 | 582.4% |
| `region-tick/region/refresh` | 79.1 | 79.1 | 741 | 158.1% |
| `region-tick/fire` | 19.8 | 19.8 | 741 | 39.5% |
| `region-tick/finish` | 18.0 | 192.9 | 741 | 385.9% |
| `region-tick/entities` | 16.3 | 1589.7 | 741 | 3179.4% |
| `region-fluids/updates` | 5.8 | 5.8 | 716 | 11.5% |
| `region-tick/track-entities` | 4.3 | 1049.7 | 741 | 2099.5% |
| `region-tick/gravity-redstone` | 2.5 | 353.3 | 741 | 706.6% |
| `region-tick/buttons-and-block-updates` | 1.6 | 262.4 | 741 | 524.9% |
| `region-tick/containers` | 1.2 | 181.9 | 741 | 363.9% |

Stage values are total over the median-average run; `% of tick` is per-call or per-run scaling as printed by Ferrite's profiler. Full report is in `raw/full/reps/fix800v10-r*.log`.

## Worldgen (`worldgen_bench`)

### Overworld thread scaling (256 chunks × 5 reps)

| Threads | Median cps | Min–max cps | Speedup | Efficiency | p50 ms | p99 ms |
|---:|---:|---:|---:|---:|---:|---:|
| 1 | 182.0 | 42.7–182.8 | 1.00× | 100.0% | 5.05 | 11.85 |
| 2 | 344.5 | 335.4–348.5 | 1.89× | 94.6% | 5.33 | 11.75 |
| 3 | 502.8 | 493.0–505.6 | 2.76× | 92.1% | 5.47 | 12.11 |
| 4 | 635.1 | 602.6–664.2 | 3.49× | 87.2% | 5.70 | 14.26 |
| 5 | 797.5 | 779.7–806.4 | 4.38× | 87.6% | 5.66 | 12.40 |
| 6 | 922.1 | 871.2–955.0 | 5.07× | 84.4% | 5.90 | 14.02 |
| 7 | 931.1 | 908.2–971.4 | 5.12× | 73.1% | 6.63 | 15.48 |
| 8 | 954.6 | 939.5–986.5 | 5.24× | 65.6% | 7.77 | 17.14 |
| 9 | 1007.1 | 985.2–1022.9 | 5.53× | 61.5% | 8.40 | 18.37 |
| 10 | 1040.6 | 1025.6–1049.4 | 5.72× | 57.2% | 8.86 | 21.04 |
| 11 | 1013.8 | 949.7–1066.8 | 5.57× | 50.6% | 9.57 | 23.50 |
| 12 | 1071.7 | 1069.7–1082.0 | 5.89× | 49.1% | 9.85 | 21.86 |

Overworld scaling reaches **1071.7 cps** at 12 threads, **5.89×** over 1 thread at **49.1%** efficiency. The 1,000 cps goal is reached at 12 threads.

### Dimensions (128 chunks × 3 reps)

| Dimension | Threads | Median cps | Min–max cps | ms/chunk | p99 ms |
|---|---:|---:|---:|---:|---:|
| Overworld | 1 | 179.3 | 177.6–179.5 | 5.578 | 8.73 |
| Overworld | 4 | 644.3 | 634.0–644.4 | 1.552 | 9.24 |
| Overworld | 12 | 1,023.8 | 1,005.1–1,041.4 | 0.977 | 16.68 |
| Nether | 1 | 442.4 | 69.4–450.1 | 2.261 | 3.26 |
| Nether | 4 | 1,746.8 | 1,715.4–1,756.3 | 0.572 | 3.27 |
| Nether | 12 | 2,886.4 | 2,885.4–2,963.0 | 0.346 | 7.51 |
| End | 1 | 5,094.9 | 486.5–5,135.4 | 0.196 | 0.35 |
| End | 4 | 18,593.3 | 17,933.9–19,108.7 | 0.054 | 0.44 |
| End | 12 | 27,636.1 | 25,336.6–30,173.7 | 0.036 | 0.73 |

Raw CSV: [`worldgen-1220.csv`](worldgen-1220.csv), log: [`worldgen-1220.log`](worldgen-1220.log).

## Terrain and output hashes

- `terrain_bench` 5 runs (µs/chunk): 1640.3, 1636.0, 1622.0, 1637.3, 1669.0; **median 1637.3 µs/chunk**; hash `33a9ff429848d85d`.
- `worldgen_hash` md5: `d6066ba9b363437855e3f96cc4832be3` ([worldgen-hash-1220.txt](worldgen-hash-1220.txt)).
- Terrain log: [`terrain-1220.log`](terrain-1220.log).

## Same-host external comparison (100 and 400 bots)

| Server | Bots | Status | Boot s | Wall s | Join p50 / p90 / p99 / max ms | Walk s | Recv MiB/s | RSS ready MiB | Peak RSS MiB | CPU % |
|---|---:|---|---:|---:|---|---:|---:|---:|---:|---:|
| ferrite | 100 | ok | 1.02 | 40.52 | 2.76 / 8.43 / 18.07 / 26.28 | 40.50 | 5.70 | 62.7 | 676.0 | 39.7 |
| ferrite | 400 | ok | 1.02 | 42.03 | 10.81 / 95.42 / 164.80 / 180.23 | 42.00 | 23.32 | 62.3 | 904.5 | 59.0 |
| paper | 100 | ok | 11.07 | 42.94 | 2278.31 / 2431.09 / 2455.69 / 2470.54 | 42.90 | 5.43 | 1449.8 | 1653.7 | 264.5 |
| paper | 400 | ok | 11.06 | 63.63 | 11498.08 / 17586.22 / 21388.63 / 21482.14 | 63.60 | 18.43 | 1433.3 | 2443.3 | 451.9 |
| folia | 100 | ok | 10.07 | 49.86 | 5363.13 / 8827.00 / 9465.78 / 9500.57 | 49.80 | 5.33 | 1425.3 | 1635.4 | 228.9 |
| folia | 400 | failed | 10.06 | 300.03 | 0.00 / 0.00 / 0.00 / 0.00 | 0.00 | 0.00 | 1410.6 | 2170.3 | 81.5 |
| purpur | 100 | ok | 11.07 | 42.99 | 2293.43 / 2466.41 / 2506.87 / 2535.39 | 43.00 | 5.51 | 1460.5 | 1692.7 | 267.6 |
| purpur | 400 | ok | 11.07 | 61.38 | 10852.96 / 17196.52 / 18552.99 / 19235.21 | 61.40 | 18.71 | 1463.6 | 3200.2 | 438.5 |
| leaf | 100 | ok | 11.06 | 42.90 | 2211.59 / 2365.05 / 2407.95 / 2418.71 | 42.90 | 5.58 | 1348.2 | 1674.2 | 258.4 |
| leaf | 400 | ok | 11.07 | 59.39 | 6356.52 / 16784.15 / 17231.32 / 17274.43 | 59.40 | 19.31 | 1319.1 | 3382.2 | 429.7 |

**Method.** Each server ran in `.depot/compare-v1.2.20/<server>` with a freshly deleted world/log directory before each run. Configuration: `online-mode=false`, `white-list=false`, `enforce-whitelist=false`, `view-distance=8`, `simulation-distance=8`, `level-seed=0`, `max-players=500`, `spawn-protection=0`, bind `127.0.0.1:25650`. JVMs: `java -Xms1G -Xmx4G -jar <jar> --nogui` (OpenJDK 25). Ferrite: `target/release/ferrite-server --headless` with `FERRITE_VANILLA_ROOT=vanilla/26.3/generated`.

The same release `ferrite-bench --cli N` external client connected `N=100` and `N=400` bots with `BOTS_ADDR=127.0.0.1:25650`, `BOTS_VIEW=8`, `BOTS_STAGGER_MS=5`, `BOTS_WALK_SECS=30`, `BOTS_SETTLE_SECS=10`. Each bot waits 10 s after joining, then walks for 30 s sending one small random position move per second. The external client also sends `client_tick_end` after each move: vanilla-family servers accept one position packet per client tick and reset that gate only on `client_tick_end`; without it Paper/Folia/Purpur/Leaf kick the bot with `Invalid move player packet received`. Ferrite ignores the packet. This change is in `crates/ferrite-bench/src/harness.rs` (`run_external` only).

**Definitions.** Join time is measured per bot by the client from TCP connect until the first play-ready state; boot time is time from server process launch until readiness (`Done (` or Ferrite listener line) and is recorded separately. Wall time is from bot client start to exit. RSS is read from `/proc/<pid>/status` (`VmRSS` ready, `VmHWM` peak). CPU is `/proc/<pid>/stat` utime+stime delta divided by wall time (boot excluded); process CPU can exceed 100% across threads. Throughput is bytes received by all bots divided by total elapsed bot-run time (join/settle plus walk). With 100 bots, p99 is the 99th of 100 samples (the second slowest bot), so it naturally sits close to max; with 400 bots it is the 396th of 400. Bot clients run in a separate process, so their CPU/RSS are not included in the server figures.

**Result notes.** Folia 400-bot run failed in the join phase: bots timed out / server closed connections and the harness aborted after the 300 s join barrier; its row records the failed run's boot, wall and peak RSS, with join/walk/throughput values zero. Paper 400-bot run completed with joins p50 11,498.08 ms, p99 21,388.63 ms and a 63.63 s wall because all bots must finish joining before the 30 s walk begins. Ferrite 400-bot p50 was 10.81 ms and p99 164.80 ms. External comparison is one fresh run per server per bot load on a shared host and is not a tuned A/B; no server-side TPS/MSPT probe is used for the JVM servers, and join time is not a real client loading-screen measurement. The external table keeps p90 and max next to p99 because a 100-bot p99 is the second-slowest bot and sits near max.

Raw outputs: `docs/perf/v1.2.20/raw/compare/<server>-<bots>.{meta,out}` and `server-<server>-<bots>.log`; script: [`tools/bench_compare_v1_2_20.sh`](../../../tools/bench_compare_v1_2_20.sh); metrics: [`metrics.json`](metrics.json); charts: [`latency-tail.png`](latency-tail.png), [`bench-join.png`](bench-join.png), [`bench-resources.png`](bench-resources.png), [`bench-stages.png`](bench-stages.png), [`bench-worldgen.png`](bench-worldgen.png), [`compare-bukkit.png`](compare-bukkit.png).

## Reproduce

```sh
source tools/env.sh
export FERRITE_VANILLA_ROOT=$PWD/vanilla/26.3/generated
cargo build --release -p ferrite-bench --bin ferrite-bench -p ferrite-server --bin ferrite-server
tools/bench_matrix_v1_2_20.sh docs/perf/v1.2.20/raw/full/reps
cargo run --release -p ferrite-server --example worldgen_bench -- docs/perf/v1.2.20/worldgen-1220.csv
tools/bench_compare_v1_2_20.sh docs/perf/v1.2.20/raw/compare
python3 tools/bench_metrics_v1_2_20.py
python3 tools/bench_charts_v1_2_20.py
python3 tools/write_perf_report_v1_2_20.py
```
