# Ferrite v1.2.16 performance report

Fresh release-LTO measurements on 2026-12-20. All bot, worldgen, terrain and comparison numbers in this report were measured for v1.2.16; no earlier release values are carried in.

## Environment

- Host: 12 logical vCPU Xeon 8358, 62 GiB RAM, shared host. Matrix 1-minute load at run start ranged **1.89–9.66**; external comparison started at load 3.18.
- Build: release LTO binaries (`target/release/ferrite-server`, `target/release/ferrite-bench`, `target/release/examples/worldgen_bench`, `terrain_bench`).
- Date: 2026-12-20 (matrix rerun 12:32–12:49 UTC; external comparison 11:47–12:03 UTC, Leaf 100-bot load rerun at 12:02 UTC after the first boot-detection attempt failed).
- Bot matrix: per-metric median of 2 runs per scenario, 3 runs for 800 bots/view 10 (27 runs total); server and bot clients share one process for the in-process matrix, so RSS/CPU include bot clients. Every bot drains the join storm and waits for all bots to finish joining before starting its 30 s walk, so join p99 measures connect-to-play-ready and is not inflated by earlier bots already walking.
- `worldgen_bench`: Overworld scaling 256 chunks × 5 reps for 1–12 threads; dimensions 128 chunks × 3 reps. Seed 12345.
- `terrain_bench`: 5 release runs, best of 5 over 64 chunks.
- External comparison: Ferrite v1.2.16 release LTO vs Paper 26.3-251-main@da964e3 (2026-11-14T13:23:20Z), Folia 26.3-26-ver/26.3.x@eca40f9 (2026-11-19T04:43:55Z), Purpur 26.3-2660-HEAD@a040e50 (2026-11-18T23:30:22Z), Leaf 26.3-22-ver/26.3@3ab8807 (2026-11-07T22:01:24Z). Fresh clean world per server, `online-mode=false`, `white-list=false`, `enforce-whitelist=false`, `view-distance=8`, `simulation-distance=8`, `level-seed=0`, `max-players=500`, `spawn-protection=0`, `127.0.0.1:25650`. JVMs `-Xms1G -Xmx4G` (OpenJDK 25).

## Full 13-scenario bot matrix (v1.2.16)

| Scenario | Avg ms | p50 | p90 | p99 | p99.9 | Max | Peak RSS MiB | Threads | Join p50 ms | Join p99 ms | CPU % | Recv MiB/s | >50 / >100 ms ticks |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 800 bots · Fixture view 10 | 7.678 | 7.375 | 9.207 | 13.601 | 28.125 | 31.838 | 903.2 | 81 | 2.245 | 18.725 | 730.5 | 72.51 | 0 / 0 |
| 400 bots · Fixture view 10 | 6.224 | 5.771 | 7.899 | 16.665 | 18.498 | 27.108 | 562.6 | 81 | 2.104 | 9.552 | 711.9 | 70.11 | 0 / 0 |
| 800 bots · Fixture view 6 | 5.277 | 4.769 | 7.153 | 10.998 | 24.685 | 28.819 | 960.9 | 80 | 2.131 | 16.270 | 713.5 | 65.37 | 0 / 0 |
| 200 bots · Fixture view 16 | 4.912 | 4.704 | 6.579 | 8.715 | 11.750 | 19.197 | 456.7 | 79 | 2.969 | 21.392 | 320.8 | 39.10 | 0 / 0 |
| 1,000 bots · Fixture view 2 | 4.204 | 3.784 | 5.858 | 9.396 | 12.393 | 20.681 | 903.4 | 74 | 2.437 | 19.902 | 670.7 | 41.97 | 0 / 0 |
| 400 bots · Fixture view 6 | 4.020 | 3.399 | 5.655 | 12.689 | 19.488 | 28.999 | 516.2 | 80 | 2.022 | 11.880 | 466.6 | 50.49 | 0 / 0 |
| 400 bots · forceload ×10 | 3.912 | 3.309 | 5.495 | 11.559 | 15.621 | 24.332 | 522.8 | 79 | 2.029 | 9.834 | 481.5 | 50.60 | 0 / 0 |
| 800 bots · standing still | 3.787 | 3.003 | 4.230 | 15.938 | 22.053 | 27.119 | 688.1 | 81 | 2.117 | 16.385 | 195.9 | 24.54 | 0 / 0 |
| 400 bots · Fixture view 2 | 2.160 | 1.690 | 3.306 | 8.082 | 11.641 | 12.386 | 360.5 | 73 | 1.971 | 8.727 | 393.2 | 35.79 | 0 / 0 |
| 400 bots · 1 ms join storm | 2.066 | 1.651 | 3.024 | 8.271 | 12.396 | 28.007 | 355.4 | 90 | 2.241 | 11.189 | 415.6 | 37.52 | 0 / 0 |
| 400 bots · Superflat | 1.062 | 0.770 | 1.497 | 6.513 | 9.827 | 11.251 | 269.5 | 80 | 1.931 | 6.789 | 380.0 | 33.19 | 0 / 0 |
| 100 bots · Fixture view 2 | 0.799 | 0.651 | 1.276 | 2.232 | 3.554 | 9.384 | 177.2 | 66 | 1.969 | 3.748 | 38.6 | 3.44 | 0 / 0 |
| 100 bots · Superflat | 0.339 | 0.252 | 0.497 | 1.078 | 2.793 | 8.338 | 139.2 | 65 | 1.792 | 3.300 | 31.8 | 2.19 | 0 / 0 |

Key rows: 800 bots/view 10 averaged **7.678 ms** with p99 **13.601 ms**, max 31.838 ms, 0 ticks over 50 ms and 0 over 100 ms, 903.2 MiB peak RSS (server + bots). 1,000 bots/view 2 averaged 4.204 ms with p99 9.396 ms and 903.4 MiB. 200 bots/view 16 averaged 4.912 ms with p99 8.715 ms.

Join p50/p99 is measured per bot from its staggered connect start to play-ready. Bots wait for the full join storm before walking, so the join tail is not mixed with walk load. Raw logs: `docs/perf/v1.2.16/raw/full/reps/<scenario>-r<rep>.log`. Matrix script: [`tools/bench_matrix_v1_2_16.sh`](../../../tools/bench_matrix_v1_2_16.sh).

### Top tick stages at 800 bots/view 10

| Stage | Self ms | Total ms | Calls | % of tick |
|---|---:|---:|---:|---:|
| `region-tick/players` | 525.6 | 728.6 | 741 | 1457.2% |
| `region-fluids/advance` | 304.0 | 304.0 | 695 | 608.0% |
| `global-tick/entity-tracking` | 211.5 | 211.5 | 741 | 422.9% |
| `region-tick/region/refresh` | 175.5 | 175.5 | 741 | 351.1% |
| `region-tick/fire` | 13.3 | 13.3 | 741 | 26.6% |
| `region-tick/entities` | 11.8 | 1656.2 | 741 | 3312.3% |
| `region-tick/finish` | 11.3 | 178.1 | 741 | 356.2% |
| `region-fluids/updates` | 5.9 | 5.9 | 695 | 11.8% |
| `region-tick/track-entities` | 4.0 | 845.7 | 741 | 1691.3% |
| `region-tick/gravity-redstone` | 2.0 | 239.1 | 741 | 478.2% |
| `region-tick/buttons-and-block-updates` | 1.4 | 234.5 | 741 | 469.1% |
| `region-tick/containers` | 1.0 | 71.9 | 741 | 143.9% |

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

**Definitions.** Join time is measured per bot by the client from TCP connect until the first play-ready state; boot time is time from server process launch until readiness (`Done (` or Ferrite listener line) and is recorded separately. Wall time is from bot client start to exit. RSS is read from `/proc/<pid>/status` (`VmRSS` ready, `VmHWM` peak). CPU is `/proc/<pid>/stat` utime+stime delta divided by wall time (boot excluded); process CPU can exceed 100% across threads. Throughput is bytes received by all bots divided by total elapsed bot-run time (join/settle plus walk). With 100 bots, p99 is the 99th of 100 samples (the second slowest bot), so it naturally sits close to max; with 400 bots it is the 396th of 400. Bot clients run in a separate process, so their CPU/RSS are not included in the server figures.

**Result notes.** Folia 400-bot run failed in the join phase: bots timed out / server closed connections and the harness aborted after the 300 s join barrier; its row records the failed run's boot, wall and peak RSS, with join/walk/throughput values zero. Paper 400-bot run completed with much slower joins (p50 10,830.25 ms, p99 20,453.34 ms) and a longer 64.54 s wall because all bots must finish joining before the 30 s walk begins. Ferrite 400-bot p50 was 10.48 ms and p99 146.68 ms. External comparison is one fresh run per server per bot load on a shared host and is not a tuned A/B; no server-side TPS/MSPT probe is used for the JVM servers, and join time is not a real client loading-screen measurement. The external table keeps p90 and max next to p99 because a 100-bot p99 is the second-slowest bot and sits near max.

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
