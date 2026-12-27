# Ferrite 1.2.23

A chunk loading release. Generated worlds, protocol (Minecraft Java 26.3, 777) and configuration are the same as 1.2.22.

## Changes

- The chunks around the spawn are prepared when the server starts, so the first player on a new world does not wait for them.
- Linux: chunk threads keep normal priority. In 1.2.22 they were lowered, and a joining player waited much longer for chunks when other programs used every core. Windows is unchanged.
- Chunk threads that would wait for each other now build the terrain and decorations that are still missing.
- `ferrite-bench` bots unpack only the part of a chunk packet they read, so they no longer slow down the server they measure on the same machine.

## Measured

Shared 12-vCPU Xeon 8358, Linux. The join rows ran on the same host with the same bot client. The worldgen figures of 1.2.22 are from its own report, so differences of a few percent mean nothing.

| Metric | 1.2.22 | 1.2.23 |
|---|---:|---:|
| First chunk on a new world, join 1 s after start | 360 ms | 55 ms |
| All 169 chunks, every core busy with other programs | 5.0 s | 2.1 s |
| The same with three times as many busy programs | 12.8 s | 4.2 s |
| Overworld chunks/s, 12 threads | 252 | 292 |
| Nether chunks/s, 12 threads | 402 | 486 |
| Join p50, 400 bots | 3.1 ms | 3.0 ms |
| Join p90, 400 bots | 13.6 ms | **16.8 ms (worse)** |
| Join p99, 400 bots | 40 ms | 40 ms |

A player who joins the moment the port opens still waits about 0.5 s for the first chunk. Worldgen on one thread is unchanged. The full 13-scenario matrix and the comparison with the Java servers were not run again; the latest are those of 1.2.22.

Full report: [`perf/v1.2.23`](https://github.com/yxshadxw/ferrite-mc/blob/v1.2.23/docs/perf/v1.2.23/README.md).
