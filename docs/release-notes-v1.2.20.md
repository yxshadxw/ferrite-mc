# Ferrite 1.2.20

Release date: 2026-12-26.

A parity and performance follow-up to 1.2.19: vanilla-accurate worldgen blocks, fence/pane/wall
connections, glass handling for redstone wires and attached blocks, forceload with nobody online,
and a set of worldgen, redstone and chunk-packet optimizations.

The whole benchmark suite was re-run for this release on a shared 12-vCPU Xeon 8358 (release LTO): 800 bots/view 10 averaged 9.08 ms (p99 17.89 ms, 0 ticks over 50 ms, 973.8 MiB peak RSS); Overworld worldgen 182.0 cps at 1 thread and 1071.7 cps at 12 threads (Nether 2,886.4, End 27,636.1); terrain+surface 1.637 ms/chunk. The worldgen hashes changed on purpose (vanilla block parity). In interleaved same-host runs against 1.2.19 with the same bot client, tick time is unchanged and worldgen is much faster; server peak RSS went from 457 to 656 MiB at 100 bots and 400-bot join p50 from 3.85 to 9.92 ms. About half of the memory increase is fixed on `main` after this release. Full report: [v1.2.20](perf/v1.2.20/README.md).

## Fixes

- **Worldgen:** generates the same blocks as vanilla 26.3.
- **Blocks:** fences, panes and walls connect like vanilla; attached blocks can stand on glass.
- **Redstone:** wires are powered on glass and stay powered.
- **Forceload:** forced chunks load when nobody is online.
- **CI/tests:** clippy 1.101 clean; server logs are read lossily in tests; armored-zombie XP orb test.

## Performance

- **Redstone:** each wire network is computed once per tick.
- **Chunks:** chunk packets are encoded only when a viewer asks.
- **Worldgen:** Nether and End terrain built once per chunk; less wasted work in Nether features and
  fossils; allocation-free structure lookup and memoised structure boxes for natural spawning.
- **Release CI:** Linux servers are built with PGO by default.
- **Bench tooling:** BOTS_EXPLORE mode, Nether/End generation timing and hashing, cheaper bot clients.
