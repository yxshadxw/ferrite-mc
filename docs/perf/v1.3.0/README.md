# Ferrite v1.3.0 performance report

Measured on 2026-12-30 on a shared 12 logical vCPU Xeon 8358 with 62 GiB RAM, Linux. Release LTO builds without PGO of v1.2.23 (`852fa749`) and of 1.3.0 (`03511189`; the release adds only a test and documents). Versions ran in turns.

| Part | How |
|---|---|
| Bot matrix | 13 scenarios, 2 runs each (6 for 800 bots / view 10), server and bots in one process |
| External comparison | Separate server process, fresh world, view 8, seed 0. Ferrite median of 3; Paper, Folia, Purpur and Leaf 1 run each |
| Large loads | `tools/external_load.py`, separate server process on the same 12 cores as the bots, 5 runs. Median (lowest–highest) |
| Start | A new server per run, one client that joins the moment the port opens, 10 runs |
| Worldgen | `worldgen_bench`, 2 runs, a new generator for every repetition |

The Java servers and worldgen were measured with an earlier 1.3.0 build of the same day (`348ce83b`); the change after it does not touch world generation. All parts: `tools/bench_v1_3_0.sh`. Numbers: [`metrics.json`](metrics.json), logs in `raw/`.

## Worse than 1.2.23

- Average and p99 tick in all 13 scenarios. The average is 20–45% longer.
- Join p99 in 9 of 13 scenarios by more than 8%; the join storm rose from 11 to 26 ms. With a separate server and 400 bots, p50 3.2 → 3.7 ms and p99 34 → 60 ms.
- CPU with 800 bots standing still (+29%) and 100 bots (+11%), and of a separate server process: +25% with 100 bots, +31% with 400, and in the group load below.
- p99 of the global tick, by less than 0.5 ms.
- Worldgen of the Nether on 1 and 4 threads and of the End on 12 threads, by 1–2%.

1.2.23 ran random ticks and fluids outside the measured region tick, 1.3.0 runs them inside. With 800 bots standing still on a 4-core machine that was about 0.5 ms of a tick. The remaining difference is spread over many small costs in the profile. The first build of 1.3.0 was slower still (45–100%), because every idle player was published to the command state in every tick; that is fixed in the figures here.

## Bot matrix, 1.2.23 → 1.3.0

| Scenario | Average ms | p99 ms | Join p50 ms | Join p99 ms | Peak RSS MiB | CPU % |
|---|---:|---:|---:|---:|---:|---:|
| 100 bots · superflat | 0.30 → 0.39 | 0.63 → 0.79 | 1.87 → 1.83 | 3.5 → 3.4 | 140 → 145 | 10 → 10 |
| 400 bots · superflat | 0.82 → 1.14 | 2.23 → 2.70 | 1.90 → 2.02 | 7.2 → 11.8 | 275 → 254 | 47 → 44 |
| 100 bots · fixture · view 2 | 0.77 → 1.02 | 1.88 → 2.30 | 1.82 → 1.87 | 3.9 → 3.8 | 180 → 171 | 14 → 16 |
| 400 bots · fixture · view 2 | 1.87 → 2.35 | 4.02 → 4.90 | 1.94 → 1.94 | 4.6 → 7.2 | 344 → 305 | 63 → 59 |
| 400 bots · fixture · view 6 | 3.40 → 4.82 | 8.61 → 9.04 | 2.06 → 2.14 | 5.5 → 6.2 | 496 → 378 | 86 → 91 |
| 800 bots · fixture · view 6 | 5.73 → 7.50 | 12.05 → 13.82 | 2.17 → 2.27 | 7.8 → 11.3 | 876 → 538 | 238 → 207 |
| 400 bots · fixture · view 10 | 5.47 → 7.62 | 9.77 → 12.06 | 2.21 → 2.21 | 6.6 → 7.3 | 549 → 419 | 120 → 119 |
| 800 bots · fixture · view 10 | 9.11 → 11.72 | 16.99 → 19.81 | 2.25 → 2.37 | 9.2 → 11.9 | 954 → 603 | 305 → 262 |
| 200 bots · fixture · view 16 | 4.69 → 6.48 | 8.03 → 10.50 | 2.19 → 2.27 | 12.2 → 12.5 | 459 → 407 | 67 → 70 |
| 1,000 bots · fixture · view 2 | 5.03 → 6.32 | 9.79 → 13.48 | 2.08 → 2.14 | 7.4 → 13.3 | 797 → 529 | 272 → 202 |
| 400 bots · 1 ms join storm | 1.89 → 2.27 | 4.47 → 4.63 | 2.21 → 2.32 | 11.1 → 26.4 | 353 → 305 | 66 → 58 |
| 800 bots · standing still | 3.45 → 4.99 | 5.82 → 8.09 | 2.16 → 2.32 | 7.6 → 11.4 | 706 → 487 | 88 → 113 |
| 400 bots · 10 forceloaded chunks | 3.40 → 4.72 | 7.72 → 8.82 | 2.13 → 2.19 | 6.5 → 6.5 | 524 → 394 | 86 → 90 |

## Large loads, 1.3.0

The slowest region. 20 ticks per second is full speed.

| Load, bots | Average ms | p99 ms | Ticks/s | Peak RSS MiB | CPU cores |
|---|---:|---:|---:|---:|---:|
| group, 800 | 10.7 (10.3–10.8) | 15.5 (13.9–15.8) | 20.0 (20.0–20.0) | 684 (670–710) | 0.72 (0.69–0.74) |
| group, 2,000 | 20.7 (20.0–21.4) | 37.1 (34.7–44.9) | 20.0 (20.0–20.0) | 1071 (1053–1099) | 1.61 (1.57–1.63) |
| spread, 800 | 16.2 (15.2–16.5) | 42.8 (39.1–50.4) | 20.0 (20.0–20.0) | 876 (867–899) | 0.80 (0.78–0.84) |
| spread, 2,000 | 54.2 (51.0–56.2) | 161.6 (142.8–182.6) | 18.3 (17.0–19.6) | 1333 (1292–1362) | 3.97 (3.87–4.12) |
| combat, 800 | 15.9 (15.1–16.9) | 34.6 (32.9–48.1) | 20.0 (20.0–20.0) | 772 (754–776) | 1.23 (1.13–1.27) |
| combat, 2,000 | 46.4 (46.0–50.0) | 382.9 (338.7–607.6) | 19.1 (17.8–19.4) | 1238 (1232–1266) | 4.52 (4.48–4.60) |

1.2.23 does not report region ticks, so only memory and CPU can be compared, in the group load:

| Bots | RSS MiB, 1.2.23 | RSS MiB, 1.3.0 | CPU cores, 1.2.23 | CPU cores, 1.3.0 |
|---|---:|---:|---:|---:|
| 800 | 1007 (993–1023) | 684 (670–710) | 0.50 (0.50–0.54) | 0.72 (0.69–0.74) |
| 2,000 | 2046 (2026–2064) | 1071 (1053–1099) | 1.27 (1.25–1.30) | 1.61 (1.57–1.63) |

## Start of a new server

| | 1.2.23 | 1.3.0 |
|---|---:|---:|
| First chunk | 535 ms | 488 ms |
| 25 chunks | 699 ms | 640 ms |
| 169 chunks | 1,042 ms | 1,040 ms |
| Peak RSS | 303 MiB | 280 MiB |

[`start.csv`](start.csv)

## Worldgen, chunks per second, 1.2.23 → 1.3.0

| Dimension | 1 thread | 4 threads | 12 threads |
|---|---:|---:|---:|
| Overworld | 35 → 38 | 113 → 122 | 198 → 208 |
| Nether | 83 → 82 | 280 → 274 | 486 → 497 |
| End | 698 → 709 | 2,205 → 2,268 | 3,541 → 3,484 |

## Notes

- Folia did not finish joining 400 bots in two attempts.
- In the comparison with 400 bots, the highest region p99 of 1.3.0 differed widely between the three runs: 125, 52 and 22 ms.
- 40 of the 60 matrix logs, 20 of each version, end with a panic of the bot side while the server closes, after the results are printed.

![1.2.23 to 1.3.0](improvement.svg)

![Against the Java servers](compare.svg)

![World generation](worldgen.svg)

![Tick time](ticks.svg)

![Join latency](join.svg)

![Peak memory](resources.svg)
