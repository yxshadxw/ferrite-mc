# Ferrite 1.2.7 benchmark baseline (2026-12-13)

This is the new measurement baseline. The earlier benchmark documents were removed with it,
because the baseline changed (new machine state, new build, new bench harness output).

## How to reproduce

```sh
source tools/env.sh
cargo run -q -p ferrite-bench -- --cli > docs/perf/2026-12-13/200-bots-superflat.log 2>&1
```

The run uses the built-in CLI suite: a superflat server, 200 bots that join and walk for 30 s,
the default view distances and a 2 MiB send queue. Raw output: [`200-bots-superflat.log`](200-bots-superflat.log).

## Result

| Metric | Value |
|---|---|
| Bots joined / walked | 200 / 200 |
| Average MSPT | 3.490 ms |
| MSPT p50 / p90 / p99 / p99.9 | 2.669 / 5.041 / 15.439 / 47.020 ms |
| Ticks over 50 ms / 100 ms | 1 / 0 |
| Tick budget used | 7.0 % |
| Join time p90 / max | 45.526 / 53.824 ms |
| Bot join rate | 2760.1 joins/s |
| Throughput | 257.65 MiB in 30.1 s (8.56 MiB/s, 43.8 KiB/s per bot) |
| Chunk cache hit rate | 99.0 % |
| RSS peak / growth | 275.3 MB / 148.0 MB |
| CPU | 221.8 % (66.7 s, 0.3 s per bot) |
| Keep-alive RTT p99 | 1 ms |

Coordinator cost during the same run: events 107 ms (0.4 %), signals 335 ms (1.1 %),
clock 1117 ms (3.7 %) of the 30 s run.

## What this does not measure

- World generation throughput and ore placement: the old numbers came from a different
  harness and are no longer comparable, so they are not carried over.
- PGO builds: no PGO build was measured for this baseline.

Record the hardware and the exact command with every future run; a run on another machine is a
new baseline, not a comparison.
