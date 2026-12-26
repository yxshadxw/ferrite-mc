# Ferrite 1.2.20

Release date: 2026-12-26.

A parity and performance follow-up to 1.2.19: vanilla-accurate worldgen blocks, fence/pane/wall
connections, glass handling for redstone wires and attached blocks, forceload with nobody online,
and a set of worldgen, redstone and chunk-packet optimizations.

The full benchmark matrix was not re-run for this release; the latest full measured report remains
[v1.2.19](perf/v1.2.19/README.md).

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
