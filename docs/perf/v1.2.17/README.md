# Ferrite v1.2.17 performance report

Fresh release-LTO measurements on 2026-12-20. All bot, worldgen, terrain and comparison numbers in this report were measured for v1.2.17; no earlier release values are carried in. v1.2.17 is a follow-up to v1.2.16 with crafting result and inventory sync fixes, a fish air-tick fix, worldgen frozen-heightmap and feature-terrain cache fixes, and a locator source-frame cache.

## Environment

- Host: 12 logical vCPU Xeon 8358, 62 GiB RAM, shared host. Matrix 1-minute load at run start ranged **1.40–9.84**; the external comparison ran separately after the matrix on the same host.
- Build: release LTO binaries (`target/release/ferrite-server`, `target/release/ferrite-bench`, `target/release/examples/worldgen_bench`, `terrain_bench`).
- Date: 2026-12-20 (matrix rerun 16:21–16:37 UTC; external comparison after the matrix).
- Bot matrix: per-metric median of 2 runs per scenario, 3 runs for 800 bots/view 10 (27 runs total); server and bot clients share one process for the in-process matrix, so RSS/CPU include bot clients. Every bot drains the join storm and waits for all bots to finish joining before starting its 30 s walk, so join p99 measures connect-to-play-ready and is not inflated by earlier bots already walking.
- `worldgen_bench`: Overworld scaling 256 chunks × 5 reps for 1–12 threads; dimensions 128 chunks × 3 reps. Seed 12345.
- `terrain_bench`: 5 release runs, best of 5 over 64 chunks.
- External comparison: Ferrite v1.2.17 release LTO vs Paper 26.3-251-main@da964e3 (2026-11-14T13:23:20Z), Folia 26.3-26-ver/26.3.x@eca40f9 (2026-11-19T04:43:55Z), Purpur 26.3-2660-HEAD@a040e50 (2026-11-18T23:30:22Z), Leaf 26.3-22-ver/26.3@3ab8807 (2026-11-07T22:01:24Z). Fresh clean world per server, `online-mode=false`, `white-list=false`, `enforce-whitelist=false`, `view-distance=8`, `simulation-distance=8`, `level-seed=0`, `max-players=500`, `spawn-protection=0`, `127.0.0.1:25650`. JVMs `-Xms1G -Xmx4G` (OpenJDK 25).

## Full 13-scenario bot matrix (v1.2.17)

| Scenario | Avg ms | p50 | p90 | p99 | p99.9 | Max | Peak RSS MiB | Threads | Join p50 ms | Join p99 ms | CPU % | Recv MiB/s | >50 / >100 ms ticks |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 800 bots · Fixture view 10 | 7.831 | 7.479 | 9.321 | 14.499 | 30.563 | 34.152 | 870.5 | 81 | 2.186 | 18.236 | 734.6 | 71.35 | 0 / 0 |
| 400 bots · Fixture view 10 | 6.553 | 6.122 | 8.334 | 16.598 | 18.227 | 20.389 | 564.1 | 80 | 2.134 | 11.426 | 707.9 | 70.69 | 0 / 0 |
| 800 bots · Fixture view 6 | 5.476 | 4.965 | 7.454 | 10.765 | 21.727 | 26.177 | 972.7 | 80 | 2.154 | 16.048 | 714.9 | 63.24 | 0 / 0 |
| 200 bots · Fixture view 16 | 5.029 | 4.832 | 6.775 | 9.028 | 13.769 | 19.056 | 467.9 | 77 | 2.816 | 15.561 | 320.1 | 39.15 | 0 / 0 |
| 1,000 bots · Fixture view 2 | 4.460 | 4.060 | 5.817 | 9.535 | 30.410 | 35.680 | 861.3 | 74 | 2.379 | 19.002 | 670.7 | 40.69 | 0 / 0 |
| 400 bots · forceload ×10 | 4.072 | 3.506 | 5.707 | 13.792 | 15.087 | 15.509 | 521.0 | 80 | 2.014 | 7.414 | 489.5 | 50.85 | 0 / 0 |
| 400 bots · Fixture view 6 | 4.051 | 3.436 | 5.693 | 12.520 | 20.774 | 23.816 | 507.9 | 78 | 2.083 | 9.239 | 494.9 | 50.66 | 0 / 0 |
| 800 bots · standing still | 3.988 | 3.198 | 4.502 | 15.957 | 22.537 | 26.803 | 686.9 | 80 | 2.178 | 15.790 | 196.0 | 24.50 | 0 / 0 |
| 400 bots · 1 ms join storm | 2.309 | 1.922 | 3.416 | 9.474 | 14.051 | 23.593 | 370.8 | 88 | 2.194 | 9.838 | 417.9 | 37.57 | 0 / 0 |
| 400 bots · Fixture view 2 | 2.254 | 1.815 | 3.208 | 9.713 | 12.244 | 16.462 | 360.5 | 73 | 2.002 | 10.214 | 396.5 | 35.73 | 0 / 0 |
| 400 bots · Superflat | 1.183 | 0.881 | 1.583 | 7.130 | 9.413 | 25.527 | 277.2 | 84 | 1.944 | 6.591 | 392.8 | 33.17 | 0 / 0 |
| 100 bots · Fixture view 2 | 0.808 | 0.679 | 1.247 | 1.867 | 3.375 | 7.756 | 182.1 | 65 | 2.029 | 3.764 | 38.6 | 3.46 | 0 / 0 |
| 100 bots · Superflat | 0.353 | 0.263 | 0.524 | 1.196 | 2.704 | 8.546 | 140.2 | 65 | 1.901 | 3.269 | 31.1 | 2.19 | 0 / 0 |

Key rows: 800 bots/view 10 averaged **7.831 ms** with p99 **14.499 ms**, max 34.152 ms, 0 ticks over 50 ms and 0 over 100 ms, 870.5 MiB peak RSS (server + bots). 1,000 bots/view 2 averaged 4.460 ms with p99 9.535 ms and 861.3 MiB. 200 bots/view 16 averaged 5.029 ms with p99 9.028 ms.

Join p50/p99 is measured per bot from its staggered connect start to play-ready. Bots wait for the full join storm before walking, so the join tail is not mixed with walk load. Raw logs: `docs/perf/v1.2.17/raw/full/reps/<scenario>-r<rep>.log`. Matrix script: [`tools/bench_matrix_v1_2_17.sh`](../../../tools/bench_matrix_v1_2_17.sh).

### Top tick stages at 800 bots/view 10

| Stage | Self ms | Total ms | Calls | % of tick |
|---|---:|---:|---:|---:|
| `region-tick/players` | 513.9 | 716.8 | 741 | 1433.6% |
| `region-fluids/advance` | 301.1 | 301.1 | 701 | 602.1% |
| `global-tick/entity-tracking` | 216.7 | 216.7 | 741 | 433.5% |
| `region-tick/region/refresh` | 147.3 | 147.3 | 741 | 294.7% |
| `region-tick/fire` | 19.8 | 19.8 | 741 | 39.7% |
| `region-tick/hoppers` | 19.2 | 19.2 | 741 | 38.5% |
| `region-tick/entities` | 12.3 | 1619.7 | 741 | 3239.5% |
| `region-tick/finish` | 11.8 | 177.3 | 741 | 354.6% |
| `region-tick/track-entities` | 7.9 | 839.2 | 741 | 1678.5% |
| `region-fluids/updates` | 5.6 | 5.6 | 701 | 11.2% |
| `region-tick/gravity-redstone` | 2.1 | 227.6 | 741 | 455.3% |
| `region-tick/buttons-and-block-updates` | 1.4 | 231.2 | 741 | 462.4% |

Stage values are total over the median-average run; `% of tick` is per-call or per-run scaling as printed by Ferrite's profiler. Full report is in `raw/full/reps/fix800v10-r*.log`.

## Worldgen (`worldgen_bench`)

### Overworld thread scaling (256 chunks × 5 reps)

| Threads | Median cps | Min–max cps | Speedup | Efficiency | p50 ms | p99 ms |
|---:|---:|---:|---:|---:|---:|---:|
| 1 | 101.3 | 73.6–102.4 | 1.00× | 100.0% | 9.03 | 17.36 |
| 2 | 193.5 | 191.9–195.5 | 1.91× | 95.5% | 9.36 | 17.83 |
| 3 | 277.5 | 276.1–278.5 | 2.74× | 91.3% | 9.76 | 17.90 |
| 4 | 370.4 | 360.7–374.7 | 3.66× | 91.4% | 9.75 | 18.65 |
| 5 | 444.0 | 440.4–449.8 | 4.38× | 87.7% | 10.09 | 19.75 |
| 6 | 519.8 | 513.8–529.8 | 5.13× | 85.5% | 10.31 | 20.57 |
| 7 | 537.1 | 525.4–543.1 | 5.30× | 75.8% | 11.78 | 26.12 |
| 8 | 552.9 | 549.5–559.8 | 5.46× | 68.2% | 13.43 | 28.68 |
| 9 | 568.2 | 564.3–575.7 | 5.61× | 62.3% | 14.67 | 32.41 |
| 10 | 582.6 | 576.9–591.2 | 5.75× | 57.5% | 15.66 | 32.89 |
| 11 | 599.4 | 591.2–604.6 | 5.92× | 53.8% | 16.40 | 34.30 |
| 12 | 614.0 | 598.4–617.4 | 6.06× | 50.5% | 17.29 | 37.44 |

Overworld scaling reaches **614.0 cps** at 12 threads, **6.06×** over 1 thread at **50.5%** efficiency. The 1,000 cps target remains unreached.

### Dimensions (128 chunks × 3 reps)

| Dimension | Threads | Median cps | Min–max cps | ms/chunk | p99 ms |
|---|---:|---:|---:|---:|---:|
| Overworld | 1 | 100.5 | 93.0–102.2 | 9.953 | 14.97 |
| Overworld | 4 | 362.5 | 359.5–363.1 | 2.758 | 16.83 |
| Overworld | 12 | 595.5 | 595.1–602.9 | 1.679 | 38.55 |
| Nether | 1 | 145.8 | 72.8–146.6 | 6.860 | 9.73 |
| Nether | 4 | 560.5 | 544.2–560.8 | 1.784 | 10.15 |
| Nether | 12 | 890.3 | 887.5–892.6 | 1.123 | 24.09 |
| End | 1 | 617.0 | 584.7–626.7 | 1.621 | 2.34 |
| End | 4 | 2,370.8 | 2,255.0–2,479.1 | 0.422 | 2.64 |
| End | 12 | 4,030.0 | 3,482.6–4,061.3 | 0.248 | 4.20 |

Raw CSV: [`worldgen-1217.csv`](worldgen-1217.csv), log: [`worldgen-1217.log`](worldgen-1217.log).

## Terrain and output hashes

- `terrain_bench` 5 runs (µs/chunk): 1450.7, 1455.8, 1470.8, 1475.4, 1456.1; **median 1456.1 µs/chunk**; hash `7f1092f91dd440a0`.
- `worldgen_hash` md5: `cfa1b6d3c337f6f4e3f4da6f0afdd3de` ([worldgen-hash-1217.txt](worldgen-hash-1217.txt)).
- Terrain log: [`terrain-1217.log`](terrain-1217.log).

## Same-host external comparison (100 and 400 bots)

| Server | Bots | Status | Boot s | Wall s | Join p50 / p90 / p99 / max ms | Walk s | Recv MiB/s | RSS ready MiB | Peak RSS MiB | CPU % |
|---|---:|---|---:|---:|---|---:|---:|---:|---:|---:|
| ferrite | 100 | ok | 1.02 | 40.59 | 4.81 / 27.94 / 59.43 / 63.08 | 40.60 | 4.88 | 63.3 | 442.4 | 29.3 |
| ferrite | 400 | ok | 1.02 | 42.24 | 8.68 / 69.72 / 114.31 / 152.31 | 42.20 | 19.92 | 63.5 | 658.3 | 46.9 |
| paper | 100 | ok | 11.07 | 42.93 | 2222.28 / 2418.45 / 2458.90 / 2464.34 | 42.90 | 5.46 | 1448.0 | 1658.3 | 258.9 |
| paper | 400 | ok | 11.07 | 64.91 | 10525.30 / 18259.65 / 20257.46 / 20320.50 | 64.90 | 17.80 | 1429.9 | 2548.9 | 432.2 |
| folia | 100 | ok | 11.07 | 50.04 | 5375.36 / 8809.33 / 9376.55 / 9590.33 | 50.00 | 5.22 | 1421.9 | 1582.3 | 232.8 |
| folia | 400 | failed | 11.07 | 300.03 | 0.00 / 0.00 / 0.00 / 0.00 | 0.00 | 0.00 | 1406.5 | 1931.7 | 81.5 |
| purpur | 100 | ok | 11.06 | 42.85 | 2010.51 / 2443.89 / 2542.98 / 2581.36 | 42.80 | 5.62 | 1444.2 | 1624.2 | 268.6 |
| purpur | 400 | ok | 11.07 | 66.00 | 11077.37 / 20310.09 / 21031.57 / 21052.16 | 66.00 | 17.96 | 1437.4 | 2408.4 | 444.5 |
| leaf | 100 | ok | 11.07 | 42.68 | 2116.63 / 2200.91 / 2246.79 / 2259.56 | 42.70 | 5.45 | 1333.7 | 1621.2 | 257.7 |
| leaf | 400 | ok | 11.06 | 63.77 | 8667.57 / 18082.05 / 18656.94 / 18683.74 | 63.70 | 18.50 | 1364.6 | 3163.8 | 429.2 |

**Method.** Each server ran in `.depot/compare-v1.2.17/<server>` with a freshly deleted world/log directory before each run. Configuration: `online-mode=false`, `white-list=false`, `enforce-whitelist=false`, `view-distance=8`, `simulation-distance=8`, `level-seed=0`, `max-players=500`, `spawn-protection=0`, bind `127.0.0.1:25650`. JVMs: `java -Xms1G -Xmx4G -jar <jar> --nogui` (OpenJDK 25). Ferrite: `target/release/ferrite-server --headless` with `FERRITE_VANILLA_ROOT=vanilla/26.3/generated`.

The same release `ferrite-bench --cli N` external client connected `N=100` and `N=400` bots with `BOTS_ADDR=127.0.0.1:25650`, `BOTS_VIEW=8`, `BOTS_STAGGER_MS=5`, `BOTS_WALK_SECS=30`, `BOTS_SETTLE_SECS=10`. Each bot waits 10 s after joining, then walks for 30 s sending one small random position move per second. The external client also sends `client_tick_end` after each move: vanilla-family servers accept one position packet per client tick and reset that gate only on `client_tick_end`; without it Paper/Folia/Purpur/Leaf kick the bot with `Invalid move player packet received`. Ferrite ignores the packet. This change is in `crates/ferrite-bench/src/harness.rs` (`run_external` only).

**Definitions.** Join time is measured per bot by the client from TCP connect until the first play-ready state; boot time is time from server process launch until readiness (`Done (` or Ferrite listener line) and is recorded separately. Wall time is from bot client start to exit. RSS is read from `/proc/<pid>/status` (`VmRSS` ready, `VmHWM` peak). CPU is `/proc/<pid>/stat` utime+stime delta divided by wall time (boot excluded); process CPU can exceed 100% across threads. Throughput is bytes received by all bots divided by total elapsed bot-run time (join/settle plus walk). With 100 bots, p99 is the 99th of 100 samples (the second slowest bot), so it naturally sits close to max; with 400 bots it is the 396th of 400. Bot clients run in a separate process, so their CPU/RSS are not included in the server figures.

**Result notes.** Folia 400-bot run failed in the join phase: bots timed out / server closed connections and the harness aborted after the 300 s join barrier; its row records the failed run's boot, wall and peak RSS, with join/walk/throughput values zero. Paper 400-bot run completed with joins p50 10,525.30 ms, p99 20,257.46 ms and a 64.91 s wall because all bots must finish joining before the 30 s walk begins. Ferrite 400-bot p50 was 8.68 ms and p99 114.31 ms. External comparison is one fresh run per server per bot load on a shared host and is not a tuned A/B; no server-side TPS/MSPT probe is used for the JVM servers, and join time is not a real client loading-screen measurement. The external table keeps p90 and max next to p99 because a 100-bot p99 is the second-slowest bot and sits near max.

Raw outputs: `docs/perf/v1.2.17/raw/compare/<server>-<bots>.{meta,out}` and `server-<server>-<bots>.log`; script: [`tools/bench_compare_v1_2_17.sh`](../../../tools/bench_compare_v1_2_17.sh); metrics: [`metrics.json`](metrics.json); charts: [`latency-tail.png`](latency-tail.png), [`bench-join.png`](bench-join.png), [`bench-resources.png`](bench-resources.png), [`bench-stages.png`](bench-stages.png), [`bench-worldgen.png`](bench-worldgen.png), [`compare-bukkit.png`](compare-bukkit.png).

## Reproduce

```sh
source tools/env.sh
export FERRITE_VANILLA_ROOT=$PWD/vanilla/26.3/generated
cargo build --release -p ferrite-bench --bin ferrite-bench -p ferrite-server --bin ferrite-server
tools/bench_matrix_v1_2_17.sh docs/perf/v1.2.17/raw/full/reps
cargo run --release -p ferrite-server --example worldgen_bench -- docs/perf/v1.2.17/worldgen-1217.csv
tools/bench_compare_v1_2_17.sh docs/perf/v1.2.17/raw/compare
python3 tools/bench_metrics_v1_2_17.py
python3 tools/bench_charts_v1_2_17.py
python3 tools/write_perf_report_v1_2_17.py
```
