# Ferrite v1.2.19 performance report

Fresh release-LTO measurements on 2026-12-21. All bot, worldgen, terrain and comparison numbers in this report were measured for v1.2.19; no earlier release values are carried in. v1.2.19 is a tick-path follow-up to v1.2.18 with packed random-tick action tables, lazy viewer-bitset scans and whole-word frame fan-out in entity tracking, and idle fast paths for player effects; v1.2.18 added single-pass player roster scans, cached or skipped per-player work, reduced spawn/census work, sparse falling-block iteration, faster entity-tracking range checks and recipe-unlock biome tables.

## Environment

- Host: 12 logical vCPU Xeon 8358, 62 GiB RAM, shared host. Matrix 1-minute load at run start ranged **0.74–10.02**; the external comparison ran separately after the matrix on the same host.
- Build: release LTO binaries (`target/release/ferrite-server`, `target/release/ferrite-bench`, `target/release/examples/worldgen_bench`, `terrain_bench`).
- Date: 2026-12-21 (matrix rerun 11:10–11:27 UTC; external comparison after the matrix).
- Bot matrix: per-metric median of 2 runs per scenario, 3 runs for 800 bots/view 10 (27 runs total); server and bot clients share one process for the in-process matrix, so RSS/CPU include bot clients. Every bot drains the join storm and waits for all bots to finish joining before starting its 30 s walk, so join p99 measures connect-to-play-ready and is not inflated by earlier bots already walking.
- `worldgen_bench`: Overworld scaling 256 chunks × 5 reps for 1–12 threads; dimensions 128 chunks × 3 reps. Seed 12345.
- `terrain_bench`: 5 release runs, best of 5 over 64 chunks.
- External comparison: Ferrite v1.2.19 release LTO vs Paper 26.3-251-main@da964e3 (2026-11-14T13:23:20Z), Folia 26.3-26-ver/26.3.x@eca40f9 (2026-11-19T04:43:55Z), Purpur 26.3-2660-HEAD@a040e50 (2026-11-18T23:30:22Z), Leaf 26.3-22-ver/26.3@3ab8807 (2026-11-07T22:01:24Z). Fresh clean world per server, `online-mode=false`, `white-list=false`, `enforce-whitelist=false`, `view-distance=8`, `simulation-distance=8`, `level-seed=0`, `max-players=500`, `spawn-protection=0`, `127.0.0.1:25650`. JVMs `-Xms1G -Xmx4G` (OpenJDK 25).

## Full 13-scenario bot matrix (v1.2.19)

| Scenario | Avg ms | p50 | p90 | p99 | p99.9 | Max | Peak RSS MiB | Threads | Join p50 ms | Join p99 ms | CPU % | Recv MiB/s | >50 / >100 ms ticks |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 800 bots · Fixture view 10 | 7.317 | 7.037 | 8.868 | 11.727 | 17.301 | 29.626 | 867.7 | 80 | 2.159 | 9.558 | 734.0 | 70.93 | 0 / 0 |
| 400 bots · Fixture view 10 | 5.949 | 5.701 | 7.728 | 10.363 | 12.329 | 18.532 | 576.2 | 80 | 2.115 | 5.861 | 710.3 | 71.08 | 0 / 0 |
| 800 bots · Fixture view 6 | 5.557 | 4.984 | 7.565 | 12.053 | 19.328 | 26.829 | 957.1 | 80 | 2.076 | 7.506 | 719.6 | 64.89 | 0 / 0 |
| 200 bots · Fixture view 16 | 4.745 | 4.469 | 6.429 | 9.093 | 11.991 | 28.447 | 462.9 | 78 | 2.948 | 11.951 | 317.8 | 39.14 | 0 / 0 |
| 1,000 bots · Fixture view 2 | 4.335 | 4.062 | 5.784 | 8.923 | 10.880 | 13.540 | 885.0 | 74 | 2.268 | 7.243 | 670.3 | 42.09 | 0 / 0 |
| 400 bots · Fixture view 6 | 3.722 | 3.375 | 5.155 | 8.004 | 13.237 | 21.631 | 509.0 | 80 | 1.991 | 5.982 | 483.3 | 50.67 | 0 / 0 |
| 400 bots · forceload ×10 | 3.521 | 3.189 | 5.033 | 7.356 | 11.437 | 14.285 | 527.4 | 79 | 2.040 | 6.041 | 485.3 | 50.62 | 0 / 0 |
| 800 bots · standing still | 3.213 | 3.023 | 3.903 | 5.296 | 7.783 | 15.250 | 685.2 | 80 | 2.120 | 8.160 | 188.5 | 24.32 | 0 / 0 |
| 400 bots · Fixture view 2 | 1.994 | 1.760 | 3.021 | 4.265 | 5.343 | 5.752 | 343.9 | 74 | 1.956 | 4.643 | 403.7 | 35.73 | 0 / 0 |
| 400 bots · 1 ms join storm | 1.964 | 1.719 | 3.006 | 4.499 | 5.648 | 6.210 | 361.4 | 86 | 2.240 | 10.602 | 427.2 | 37.54 | 0 / 0 |
| 400 bots · Superflat | 0.909 | 0.785 | 1.414 | 1.980 | 3.397 | 5.484 | 267.6 | 82 | 1.859 | 8.291 | 389.8 | 33.19 | 0 / 0 |
| 100 bots · Fixture view 2 | 0.783 | 0.663 | 1.226 | 2.136 | 2.833 | 3.221 | 177.5 | 66 | 2.110 | 3.668 | 37.7 | 3.45 | 0 / 0 |
| 100 bots · Superflat | 0.286 | 0.243 | 0.461 | 0.601 | 0.805 | 1.144 | 139.9 | 65 | 1.761 | 3.263 | 31.5 | 2.19 | 0 / 0 |

Key rows: 800 bots/view 10 averaged **7.317 ms** with p99 **11.727 ms**, max 29.626 ms, 0 ticks over 50 ms and 0 over 100 ms, 867.7 MiB peak RSS (server + bots). 1,000 bots/view 2 averaged 4.335 ms with p99 8.923 ms and 885.0 MiB. 200 bots/view 16 averaged 4.745 ms with p99 9.093 ms.

Join p50/p99 is measured per bot from its staggered connect start to play-ready. Bots wait for the full join storm before walking, so the join tail is not mixed with walk load. Raw logs: `docs/perf/v1.2.19/raw/full/reps/<scenario>-r<rep>.log`. Matrix script: [`tools/bench_matrix_v1_2_19.sh`](../../../tools/bench_matrix_v1_2_19.sh).

### Top tick stages at 800 bots/view 10

| Stage | Self ms | Total ms | Calls | % of tick |
|---|---:|---:|---:|---:|
| `region-tick/players` | 449.0 | 622.7 | 741 | 1245.3% |
| `region-fluids/advance` | 296.2 | 296.2 | 704 | 592.3% |
| `global-tick/entity-tracking` | 220.3 | 220.3 | 741 | 440.7% |
| `region-tick/region/refresh` | 79.9 | 79.9 | 741 | 159.8% |
| `region-tick/fire` | 18.8 | 18.8 | 741 | 37.6% |
| `region-tick/entities` | 14.9 | 1458.2 | 741 | 2916.4% |
| `region-tick/finish` | 11.4 | 172.9 | 741 | 345.9% |
| `region-fluids/updates` | 5.9 | 5.9 | 704 | 11.7% |
| `region-tick/track-entities` | 4.1 | 813.1 | 741 | 1626.3% |
| `region-tick/gravity-redstone` | 2.2 | 239.8 | 741 | 479.6% |
| `region-tick/buttons-and-block-updates` | 1.7 | 229.4 | 741 | 458.8% |
| `region-tick/containers` | 1.1 | 198.4 | 741 | 396.7% |

Stage values are total over the median-average run; `% of tick` is per-call or per-run scaling as printed by Ferrite's profiler. Full report is in `raw/full/reps/fix800v10-r*.log`.

## Worldgen (`worldgen_bench`)

### Overworld thread scaling (256 chunks × 5 reps)

| Threads | Median cps | Min–max cps | Speedup | Efficiency | p50 ms | p99 ms |
|---:|---:|---:|---:|---:|---:|---:|
| 1 | 99.9 | 72.7–102.0 | 1.00× | 100.0% | 9.15 | 17.30 |
| 2 | 193.7 | 193.1–196.7 | 1.94× | 96.9% | 9.34 | 18.25 |
| 3 | 279.6 | 277.2–284.0 | 2.80× | 93.2% | 9.74 | 18.04 |
| 4 | 366.4 | 361.1–370.2 | 3.67× | 91.6% | 9.83 | 18.68 |
| 5 | 445.2 | 435.8–454.2 | 4.45× | 89.1% | 10.03 | 19.61 |
| 6 | 527.2 | 507.9–533.3 | 5.27× | 87.9% | 10.22 | 20.50 |
| 7 | 536.5 | 522.4–549.5 | 5.37× | 76.7% | 12.03 | 26.27 |
| 8 | 553.9 | 549.9–559.5 | 5.54× | 69.3% | 13.26 | 29.76 |
| 9 | 569.3 | 550.4–575.8 | 5.70× | 63.3% | 14.45 | 30.96 |
| 10 | 590.3 | 583.9–600.9 | 5.91× | 59.1% | 15.55 | 31.53 |
| 11 | 607.2 | 589.0–610.8 | 6.07× | 55.2% | 16.38 | 33.74 |
| 12 | 611.7 | 594.3–612.7 | 6.12× | 51.0% | 17.30 | 37.35 |

Overworld scaling reaches **611.7 cps** at 12 threads, **6.12×** over 1 thread at **51.0%** efficiency. The 1,000 cps target remains unreached.

### Dimensions (128 chunks × 3 reps)

| Dimension | Threads | Median cps | Min–max cps | ms/chunk | p99 ms |
|---|---:|---:|---:|---:|---:|
| Overworld | 1 | 97.1 | 89.2–98.9 | 10.297 | 15.22 |
| Overworld | 4 | 360.5 | 359.8–364.2 | 2.774 | 16.37 |
| Overworld | 12 | 601.6 | 599.6–610.7 | 1.662 | 30.50 |
| Nether | 1 | 142.0 | 71.5–144.7 | 7.041 | 9.84 |
| Nether | 4 | 551.5 | 544.8–565.6 | 1.813 | 10.45 |
| Nether | 12 | 872.5 | 868.2–891.8 | 1.146 | 19.11 |
| End | 1 | 623.4 | 602.7–623.5 | 1.604 | 2.64 |
| End | 4 | 2,464.7 | 2,352.1–2,478.2 | 0.406 | 2.72 |
| End | 12 | 3,920.2 | 3,861.6–4,107.7 | 0.255 | 5.17 |

Raw CSV: [`worldgen-1219.csv`](worldgen-1219.csv), log: [`worldgen-1219.log`](worldgen-1219.log).

## Terrain and output hashes

- `terrain_bench` 5 runs (µs/chunk): 1465.6, 1470.1, 1480.5, 1469.5, 1471.1; **median 1470.1 µs/chunk**; hash `7f1092f91dd440a0`.
- `worldgen_hash` md5: `cfa1b6d3c337f6f4e3f4da6f0afdd3de` ([worldgen-hash-1219.txt](worldgen-hash-1219.txt)).
- Terrain log: [`terrain-1219.log`](terrain-1219.log).

## Same-host external comparison (100 and 400 bots)

| Server | Bots | Status | Boot s | Wall s | Join p50 / p90 / p99 / max ms | Walk s | Recv MiB/s | RSS ready MiB | Peak RSS MiB | CPU % |
|---|---:|---|---:|---:|---|---:|---:|---:|---:|---:|
| ferrite | 100 | ok | 1.02 | 40.55 | 4.77 / 12.14 / 21.28 / 23.49 | 40.50 | 5.44 | 78.2 | 459.2 | 31.7 |
| ferrite | 400 | ok | 1.02 | 42.32 | 9.43 / 97.87 / 171.43 / 197.94 | 42.30 | 22.14 | 78.5 | 702.9 | 49.5 |
| paper | 100 | ok | 11.06 | 42.92 | 2043.52 / 2548.92 / 2615.38 / 2619.01 | 42.90 | 5.52 | 1438.9 | 1626.2 | 262.6 |
| paper | 400 | ok | 11.06 | 66.00 | 9871.17 / 17588.21 / 19211.19 / 21000.70 | 66.00 | 17.56 | 1451.9 | 2681.0 | 438.7 |
| folia | 100 | ok | 10.06 | 50.05 | 5326.90 / 8881.03 / 9572.37 / 9710.94 | 50.00 | 5.07 | 1403.7 | 1576.3 | 227.9 |
| folia | 400 | failed | 10.06 | 300.03 | 0.00 / 0.00 / 0.00 / 0.00 | 0.00 | 0.00 | 1401.0 | 2012.4 | 83.4 |
| purpur | 100 | ok | 11.07 | 42.81 | 2212.67 / 2334.87 / 2370.69 / 2409.41 | 42.80 | 5.56 | 1443.9 | 1701.8 | 267.2 |
| purpur | 400 | ok | 11.07 | 63.29 | 11449.21 / 18180.30 / 18891.11 / 18927.92 | 63.30 | 18.20 | 1421.9 | 2905.1 | 456.3 |
| leaf | 100 | ok | 11.06 | 42.82 | 2097.79 / 2300.47 / 2338.46 / 2340.27 | 42.80 | 5.54 | 1365.8 | 1641.0 | 263.0 |
| leaf | 400 | ok | 12.07 | 62.81 | 8421.25 / 18156.26 / 18726.54 / 18885.88 | 62.80 | 18.37 | 1339.5 | 3208.7 | 433.7 |

**Method.** Each server ran in `.depot/compare-v1.2.19/<server>` with a freshly deleted world/log directory before each run. Configuration: `online-mode=false`, `white-list=false`, `enforce-whitelist=false`, `view-distance=8`, `simulation-distance=8`, `level-seed=0`, `max-players=500`, `spawn-protection=0`, bind `127.0.0.1:25650`. JVMs: `java -Xms1G -Xmx4G -jar <jar> --nogui` (OpenJDK 25). Ferrite: `target/release/ferrite-server --headless` with `FERRITE_VANILLA_ROOT=vanilla/26.3/generated`.

The same release `ferrite-bench --cli N` external client connected `N=100` and `N=400` bots with `BOTS_ADDR=127.0.0.1:25650`, `BOTS_VIEW=8`, `BOTS_STAGGER_MS=5`, `BOTS_WALK_SECS=30`, `BOTS_SETTLE_SECS=10`. Each bot waits 10 s after joining, then walks for 30 s sending one small random position move per second. The external client also sends `client_tick_end` after each move: vanilla-family servers accept one position packet per client tick and reset that gate only on `client_tick_end`; without it Paper/Folia/Purpur/Leaf kick the bot with `Invalid move player packet received`. Ferrite ignores the packet. This change is in `crates/ferrite-bench/src/harness.rs` (`run_external` only).

**Definitions.** Join time is measured per bot by the client from TCP connect until the first play-ready state; boot time is time from server process launch until readiness (`Done (` or Ferrite listener line) and is recorded separately. Wall time is from bot client start to exit. RSS is read from `/proc/<pid>/status` (`VmRSS` ready, `VmHWM` peak). CPU is `/proc/<pid>/stat` utime+stime delta divided by wall time (boot excluded); process CPU can exceed 100% across threads. Throughput is bytes received by all bots divided by total elapsed bot-run time (join/settle plus walk). With 100 bots, p99 is the 99th of 100 samples (the second slowest bot), so it naturally sits close to max; with 400 bots it is the 396th of 400. Bot clients run in a separate process, so their CPU/RSS are not included in the server figures.

**Result notes.** Folia 400-bot run failed in the join phase: bots timed out / server closed connections and the harness aborted after the 300 s join barrier; its row records the failed run's boot, wall and peak RSS, with join/walk/throughput values zero. Paper 400-bot run completed with joins p50 9,871.17 ms, p99 19,211.19 ms and a 66.00 s wall because all bots must finish joining before the 30 s walk begins. Ferrite 400-bot p50 was 9.43 ms and p99 171.43 ms. External comparison is one fresh run per server per bot load on a shared host and is not a tuned A/B; no server-side TPS/MSPT probe is used for the JVM servers, and join time is not a real client loading-screen measurement. The external table keeps p90 and max next to p99 because a 100-bot p99 is the second-slowest bot and sits near max.

Raw outputs: `docs/perf/v1.2.19/raw/compare/<server>-<bots>.{meta,out}` and `server-<server>-<bots>.log`; script: [`tools/bench_compare_v1_2_19.sh`](../../../tools/bench_compare_v1_2_19.sh); metrics: [`metrics.json`](metrics.json); charts: [`latency-tail.png`](latency-tail.png), [`bench-join.png`](bench-join.png), [`bench-resources.png`](bench-resources.png), [`bench-stages.png`](bench-stages.png), [`bench-worldgen.png`](bench-worldgen.png), [`compare-bukkit.png`](compare-bukkit.png).

## Reproduce

```sh
source tools/env.sh
export FERRITE_VANILLA_ROOT=$PWD/vanilla/26.3/generated
cargo build --release -p ferrite-bench --bin ferrite-bench -p ferrite-server --bin ferrite-server
tools/bench_matrix_v1_2_19.sh docs/perf/v1.2.19/raw/full/reps
cargo run --release -p ferrite-server --example worldgen_bench -- docs/perf/v1.2.19/worldgen-1219.csv
tools/bench_compare_v1_2_19.sh docs/perf/v1.2.19/raw/compare
python3 tools/bench_metrics_v1_2_19.py
python3 tools/bench_charts_v1_2_19.py
python3 tools/write_perf_report_v1_2_19.py
```
