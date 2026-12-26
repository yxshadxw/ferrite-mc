# Ferrite 1.2.22

A latency and worldgen release. Generated worlds, protocol (Minecraft Java 26.3, 777) and configuration are the same as 1.2.21.

## Changes

- Player files are saved on their own thread. Many players leaving at once no longer blocks a tick. A player who rejoins reads the newest data, and shutdown waits for pending saves.
- Chunks that already exist and chunks next to players are generated first, and chunk threads run below the tick threads.
- Overworld generation is faster, and temporary data is dropped once a chunk's surroundings are finished.
- The desktop app's dashboard labels are back on their own cards.
- Linux builds no longer contain the Windows-only chunk thread watchdog.

## Measured

Shared 12-vCPU Xeon 8358, 1.2.21 and 1.2.22 on the same host with the same bot client. External-server rows are medians of 3 runs.

| Metric | 1.2.21 | 1.2.22 |
|---|---:|---:|
| Worst tick p99, 400 bots | 4.2 ms | 2.3 ms |
| Join p50, 400 bots | 12.6 ms | 5.6 ms |
| Join p99, 100 bots | 17.3 ms | 12.9 ms |
| Join p99, 400 bots | 161 ms | **207 ms (worse)** |
| Overworld chunks/s, 1 thread | 45 | 54 |
| Overworld chunks/s, 12 threads | 211 | 252 |

Server peak memory, average tick and p99 tick at 800 bots are unchanged within run-to-run noise.

`worldgen_bench` now starts every repetition with an empty generator. Earlier reports mostly measured cached chunks, so their worldgen figures are not comparable.

Full report: [`perf/v1.2.22`](perf/v1.2.22/README.md).
