# 2,000 bots, 2026-12-30

Before is commit `69be079e` with only the region metrics added, after is `0135dad0` for the 2,000-bot runs and
`f979564b` (the same plus the per-connection limits) for the others. Five runs of each,
alternating, on a 4-core cloud machine that also ran the bots (at niceness 15). View distance 10, 22 s of
load after 4 s of settling. Values are the median of the five runs, with the lowest and highest in brackets.

**What the figures cover.** `ferrite_mspt_10s`, on which earlier 2,000-player reports are based, covers only the
global tick: chat, tab list, tracking. Players and mobs run in region ticks, reported since this change as
`ferrite_region_mspt_10s` and `ferrite_region_tps_5s`. The tables show the slowest region, so do not compare
them with earlier reports.

**Not reached.** With 2,000 bots the p99 is above the 50 ms aimed for in every scenario on this machine, and
outside combat the mean tick and the memory with 800 bots did not fall by the 30 % aimed for. At 400 and
100 bots outside combat the differences are within the spread of the runs. Combat is where it helped: with
800 bots the slowest region went from 6 to 20 ticks per second.

## 2000 bots

| Scenario | Build | Region average ms | Region p99 ms | Region TPS | Server CPU, cores | Peak memory MiB |
|---|---|---:|---:|---:|---:|---:|
| group | before | 40.2 (37.0 to 51.3) | 124.2 (93.0 to 130.7) | 20.0 (20.0 to 20.0) | 2.05 (1.80 to 2.37) | 3178 (3104 to 3347) |
| group | after | 35.7 (32.6 to 39.7) | 105.0 (81.8 to 145.5) | 20.0 (20.0 to 20.0) | 1.72 (1.52 to 1.83) | 2670 (2324 to 2962) |
| spread | before | 52.8 (49.7 to 54.9) | 160.0 (145.6 to 176.9) | 19.8 (19.2 to 20.0) | 2.86 (2.82 to 2.89) | 3468 (3301 to 3522) |
| spread | after | 47.0 (43.5 to 49.0) | 127.6 (109.9 to 142.0) | 20.0 (20.0 to 20.0) | 2.60 (2.53 to 2.64) | 2713 (2635 to 2960) |
| explore | before | 51.3 (48.3 to 60.4) | 172.8 (142.2 to 237.0) | 20.0 (18.6 to 20.0) | 2.86 (2.82 to 2.92) | 3461 (3192 to 3560) |
| explore | after | 52.2 (44.7 to 54.1) | 137.6 (108.8 to 162.2) | 20.0 (19.3 to 20.0) | 2.63 (2.57 to 2.72) | 2726 (2391 to 3051) |
| combat | before | — | — | — | 2.50 (2.45 to 2.54) | 3236 (2901 to 3410) |
| combat | after | 58.2 (53.7 to 61.6) | 136.8 (109.9 to 139.7) | 18.3 (16.5 to 19.4) | 1.80 (1.77 to 1.81) | 2659 (2546 to 2807) |
| redstone | before | 44.7 (42.1 to 52.5) | 138.8 (126.4 to 152.6) | 20.0 (20.0 to 20.0) | 2.24 (2.14 to 2.51) | 2853 (2750 to 2984) |
| redstone | after | 38.6 (32.9 to 41.5) | 108.1 (100.2 to 129.6) | 20.0 (20.0 to 20.0) | 1.92 (1.65 to 1.97) | 2329 (2298 to 2751) |

## 800 bots

| Scenario | Build | Region average ms | Region p99 ms | Region TPS | Server CPU, cores | Peak memory MiB |
|---|---|---:|---:|---:|---:|---:|
| group | before | 18.2 (17.0 to 19.8) | 48.1 (37.3 to 50.4) | 20.0 (20.0 to 20.0) | 0.81 (0.75 to 0.85) | 1661 (1602 to 1730) |
| group | after | 17.9 (15.8 to 19.5) | 43.2 (34.8 to 48.3) | 20.0 (20.0 to 20.0) | 0.79 (0.74 to 0.80) | 1568 (1492 to 1671) |
| spread | before | 31.9 (29.2 to 33.4) | 90.4 (81.7 to 97.0) | 20.0 (20.0 to 20.0) | 1.74 (1.59 to 1.98) | 1799 (1706 to 1878) |
| spread | after | 29.5 (27.9 to 30.1) | 93.6 (83.7 to 111.0) | 20.0 (20.0 to 20.0) | 1.18 (1.09 to 1.36) | 1576 (1510 to 1838) |
| explore | before | 30.4 (26.2 to 32.8) | 82.5 (57.6 to 104.6) | 20.0 (20.0 to 20.0) | 2.60 (2.60 to 2.74) | 1697 (1476 to 1830) |
| explore | after | 28.9 (25.4 to 33.7) | 80.6 (63.8 to 86.0) | 20.0 (20.0 to 20.0) | 2.10 (2.07 to 2.28) | 1579 (1432 to 1691) |
| combat | before | 94.4 (92.4 to 96.9) | 976.6 (736.8 to 1014.6) | 6.2 (6.0 to 6.4) | 2.52 (2.51 to 2.64) | 1784 (1460 to 1840) |
| combat | after | 25.5 (23.7 to 29.6) | 164.4 (152.8 to 177.0) | 20.0 (20.0 to 20.0) | 1.22 (1.10 to 1.37) | 1671 (1436 to 1824) |
| redstone | before | 18.0 (16.6 to 18.8) | 44.2 (30.5 to 53.3) | 20.0 (20.0 to 20.0) | 0.85 (0.76 to 0.88) | 1371 (1349 to 1588) |
| redstone | after | 17.5 (16.4 to 19.3) | 39.4 (30.3 to 44.3) | 20.0 (20.0 to 20.0) | 0.81 (0.78 to 0.85) | 1400 (1302 to 1446) |

## 400 bots

| Scenario | Build | Region average ms | Region p99 ms | Region TPS | Server CPU, cores | Peak memory MiB |
|---|---|---:|---:|---:|---:|---:|
| group | before | 10.0 (9.9 to 10.5) | 16.2 (14.7 to 32.6) | 20.0 (20.0 to 20.0) | 0.43 (0.42 to 0.46) | 1172 (1093 to 1243) |
| group | after | 10.4 (9.6 to 10.5) | 18.7 (14.7 to 25.0) | 20.0 (20.0 to 20.0) | 0.43 (0.41 to 0.47) | 1190 (1028 to 1281) |
| combat | before | 24.4 (21.8 to 26.3) | 107.9 (89.0 to 171.8) | 20.0 (20.0 to 20.0) | 0.98 (0.87 to 1.05) | 1307 (1146 to 1615) |
| combat | after | 12.9 (12.3 to 14.6) | 52.5 (47.1 to 63.1) | 20.0 (20.0 to 20.0) | 0.66 (0.63 to 0.75) | 1298 (1232 to 1380) |

## 100 bots

| Scenario | Build | Region average ms | Region p99 ms | Region TPS | Server CPU, cores | Peak memory MiB |
|---|---|---:|---:|---:|---:|---:|
| group | before | 5.9 (5.6 to 6.1) | 10.0 (8.9 to 11.0) | 20.0 (20.0 to 20.0) | 0.22 (0.22 to 0.22) | 709 (701 to 766) |
| group | after | 6.0 (5.8 to 6.3) | 10.3 (9.8 to 13.8) | 20.0 (20.0 to 20.0) | 0.23 (0.21 to 0.24) | 688 (681 to 721) |
| combat | before | 8.3 (7.1 to 8.6) | 22.9 (19.8 to 25.9) | 20.0 (20.0 to 20.0) | 0.35 (0.29 to 0.37) | 911 (851 to 1032) |
| combat | after | 7.4 (6.9 to 7.6) | 22.0 (15.0 to 27.3) | 20.0 (20.0 to 20.0) | 0.33 (0.28 to 0.34) | 883 (796 to 995) |

"—" means that no region completed a full 10 s window of ticks in any run, so there is nothing to report.

## What changed

- Locator bar: 12 bytes are kept per pair of players, and each receiver gets one framed message per tick.
- Combat: hits, sounds, swings, health and gear of a tick are framed once and shared by everyone who sees them.
- Packet listeners of plugins are asked for through a counter instead of a lock per packet.

No view distance, update rate or entity was reduced. Tests replay the packets of the old and the new way and
compare what the client ends up with (`a_client_replaying_the_packets_ends_with_the_right_waypoints`,
`a_shared_message_carries_what_single_sends_would`).

Tried and dropped: a lower priority for the network threads (contradicts the measurements noted in
`chunk_pool.rs`) and gathering packets for 10 ms before sending (no gain).

## Repeating it

```
python3 tools/external_load.py OUT --scenario combat --loads 2000 --seconds 22 --settle 4 --reps 5 \
  --bots-nice 15 --baseline-server OLD --server NEW --bots FERRITE_BENCH
```

`--hostile 50` adds clients that misbehave (`tools/hostile_load.py`, this machine only) beside the normal bots.
