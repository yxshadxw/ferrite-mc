# Ferrite v1.2.15 — Release Performance Note

Release date: 2026-12-19. Focused follow-up to
[`v1.2.14`](../v1.2.14/README.md): fixes the flaky CI hard-mode zombie XP test and adds
tick-path and worldgen micro-optimizations.

## Benchmark status

**No new full release-binary 13-scenario matrix was run for v1.2.15.** The latest full
`--release` (`lto = "fat"`) matrix, charts and raw logs remain the
[`v1.2.14` report](../v1.2.14/README.md). The site leaderboard baseline therefore remains
v1.2.14.

The profile runs below used the fast `release-dev` profile (no LTO) on the shared
12-vCPU Xeon 8358 host. They are single runs compared with an earlier profile run of the
previous commit, not a matched-load or alternating A/B.

| Workload (`release-dev`) | Previous profile run | **v1.2.15 profile run** | Notes |
|---|---:|---:|---|
| 800 bots · fixture · view 10 average tick | 8.856 ms | **8.474 ms** | 30 s walk, repo fixture settings |
| 800 bots · view 10 p99 tick | 16.414 ms | **14.467 ms** | p50 8.283 ms, p90 10.343 ms |
| 800 bots · view 10 max / >50 ms | 59.333 ms / 1 | **37.307 ms / 0** | shared-host drift applies |
| `terrain_bench` (64 chunks) | 2,334.4 µs/chunk | **2,321.1–2,322.7 µs/chunk** | hash `7f1092f91dd440a0` |
| `worldgen_1t` 64 chunks, steady reps | 39.49–40.83 cps | **38.76–40.28 cps** | within shared-host noise |

The tick path changes are entity category scan lookup flattening, command snapshot sync
fast paths, `PalettedContainer::get_in_bounds` random-tick sampling, and parking
out-of-range gravity checks by chunk. The worldgen changes are chunk-local feature block
access inlining, unrolled biome-corner distance selection, and reused vegetation-patch
scratch vectors.

Output parity was preserved: `terrain_bench` hash `7f1092f91dd440a0` and the pinned
overworld full-generation checksum `1953490932214804893` pass unchanged.

## Details

- Full release notes: [`docs/release-notes-v1.2.15.md`](../../release-notes-v1.2.15.md)
- Latest full benchmark matrix: [`docs/perf/v1.2.14/README.md`](../v1.2.14/README.md)
- Verification in the release session: `cargo fmt --all -- --check`,
  `cargo clippy --workspace --all-targets -- -D warnings`, targeted tick/worldgen test
  modules, pinned checksum tests and the terrain hash. Full `--release` LTO benchmarks
  were not rerun.
