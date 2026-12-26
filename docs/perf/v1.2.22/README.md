# Ferrite v1.2.22 performance report

Measured on 2026-12-26 on a shared 12 logical vCPU Xeon 8358 with 62 GiB RAM. Release LTO builds of v1.2.21 and v1.2.22.

| Part | How |
|---|---|
| Bot matrix | 13 scenarios, versions alternating, 2 repeats each (6 for 800 bots / view 10), server and bots in one process. `raw/full/reps` (1.2.22), `raw/full/reps-1221` |
| External comparison | Separate server process, fresh world, view 8, seed 0. Ferrite versions alternating, median of 3; Paper, Folia, Purpur, Leaf 1 run each. `raw/compare` |
| Tick p99 | Ferrite's `/metrics` (`ferrite_mspt_10s{stat="p99"}`) polled every second until 15 s after the bots left; the highest value of a run is kept (`*.mspt`) |
| Worldgen | `worldgen_bench`, one run per version, a new generator for every repetition, so no repetition reads an earlier one's cache. Same harness source for both versions |
| Block identity | `worldgen_hash <dimension> 8 12`: identical output for Overworld, Nether and End |

All numbers are in [`metrics.json`](metrics.json); `tools/bench_report_v1_2_22.py` builds it and `tools/readme_art.py` draws the charts.

Leaf exits on its first boot unless `config/leaf-loader.yml` exists, so that one file was copied from a previous Leaf run. Folia did not finish joining 400 bots.

![1.2.21 to 1.2.22](improvement.svg)

![Against the Java servers](compare.svg)

![World generation](worldgen.svg)

![Tick time](ticks.svg)

![Join latency](join.svg)

![Peak memory](resources.svg)
