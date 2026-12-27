# Ferrite 1.2.23, 2026-12-27

Same host as the 1.2.22 report (shared 12-vCPU Xeon 8358, Linux). Release builds of the `v1.2.22` server and of the code released as 1.2.23, before the version number changed. The 13-scenario matrix and the comparison with other servers were not run again; see [v1.2.22](../v1.2.22/README.md).

| Measurement | 1.2.22 | 1.2.23 | Runs |
|---|---:|---:|---|
| One player, view 6, all 169 chunks, idle machine | 0.9, 0.9, 0.9 s | 0.8, 0.9, 0.9 s | 3 each |
| First chunk on a fresh world, join 1 s after the port opens (median) | 360 ms | 55 ms | 5 each |
| The same, all 169 chunks | 901 ms | 547 ms | 5 each |
| First chunk, join the moment the port opens (median) | 517 ms | 531 ms | 5 each |
| All 169 chunks next to 12 busy processes | 4.3, 5.0, 5.4 s | 2.1, 2.1, 2.5 s | 3 each |
| All 169 chunks next to 36 busy processes | 12.5, 12.8, 13.3 s | 4.0, 4.2, 4.3 s | 3 each |
| 400 bots, join p50 / p90 / p99 (median) | 3.1 / 13.6 / 40.3 ms | 3.0 / 16.8 / 40.4 ms | 10 each, alternating |
| Worldgen | [`worldgen-1222-1.log`](../v1.2.22/worldgen-1222-1.log) | [`worldgen.log`](worldgen.log), [`worldgen.csv`](worldgen.csv) | 5 (scaling), 3 (dimensions) |

- 400 bots ([`join-400.log`](join-400.log): label, p50, p90, p99, max in ms): the p90 is higher in 8 of 10 pairs, a small cost, probably of chunk threads at normal priority competing with logins. The p99 scatters widely between runs. The bots inflate only the part of a chunk packet they read; do not compare with the join figures of earlier reports.
- First chunk ([`first-join.log`](first-join.log)): a new world for every run, view distance 6, one client that joins 0, 1 or 4 s after the port opens. The gain is the 25 chunks around the spawn, which the server now prepares when it starts.
- Overworld throughput rose because workers help each other instead of waiting. The slowest chunks did not get faster (p99 at 12 threads 280 ms in 1.2.22, 301 ms now).
- The worldgen figures of 1.2.22 are those of its report, not a new run, so differences of a few percent mean nothing.
- Load test: `python3 tools/join_under_load.py SERVER_BIN vanilla/26.3/generated RUNS BUSY_PROCESSES`
