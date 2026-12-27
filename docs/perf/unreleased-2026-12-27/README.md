# After 1.2.22 (unreleased), 2026-12-27

Same host as the 1.2.22 report (shared 12-vCPU Xeon 8358, Linux). Release builds of the `v1.2.22` server and of commit `9818e8e4`.

| Measurement | 1.2.22 | After | Runs |
|---|---:|---:|---|
| One player, view 6, all 169 chunks, idle machine | 0.9, 0.9, 0.9 s | 0.9, 0.9, 0.9 s | 3 each |
| The same next to 12 busy processes | 4.8, 5.2, 5.2 s | 2.5, 2.5, 2.6 s | 3 each |
| The same next to 36 busy processes | 11.7, 13.0, 13.1 s | 4.9, 5.0, 5.1 s | 3 each |
| 400 bots, join p50 / p90 / p99 (median) | 3.1 / 15.3 / 42.5 ms | 3.2 / 18.5 / 49.1 ms | 10 each, alternating |
| Worldgen | [`worldgen-1222-1.log`](../v1.2.22/worldgen-1222-1.log) | [`worldgen.log`](worldgen.log), [`worldgen.csv`](worldgen.csv) | 5 (scaling), 3 (dimensions) |

- Join p99 scatters widely between runs ([`join-400.log`](join-400.log): label, p50, p90, p99, max in ms), so its 7 ms are within the noise. The p90 is higher in 9 of 10 pairs: a small cost, probably of chunk threads at normal priority competing with logins. The bots inflate only the part of a chunk packet they read; do not compare with the join figures of earlier reports.
- The worldgen figures of 1.2.22 are those of its report, not a new run.
- Load test: `python3 tools/join_under_load.py SERVER_BIN vanilla/26.3/generated RUNS BUSY_PROCESSES`
