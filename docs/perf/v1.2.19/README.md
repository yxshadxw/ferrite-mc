# Ferrite v1.2.19 — Release Performance Note

Release date: 2026-12-21. Focused follow-up to
[`v1.2.18`](../v1.2.18/README.md): packed random-tick action tables, lazy viewer-bitset
and whole-word framing work in entity tracking, and idle fast paths for player effects.

## Benchmark status

**No new full release-binary 13-scenario matrix, worldgen scaling, terrain run or external
comparison was run for v1.2.19.** The latest full `--release` (`lto = "fat"`) matrix, charts
and raw logs remain the [`v1.2.17` report](../v1.2.17/README.md). The site leaderboard
baseline therefore remains v1.2.17.

The measurements below are a short release-LTO alternating A/B on the shared 12-vCPU Xeon
8358: the v1.2.18 release binary (`/tmp/ferrite-bench-v1218`) vs the v1.2.19 release binary,
800 bots, fixture world, server/client view 10, stagger 5 ms, 6 s workload, 2 runs each,
base then new on each repeat. They are not a quiet-host or matched-load A/B; shared-host
drift applies, especially to RSS and tails.

## Tick results

| Workload (release LTO) | v1.2.18 runs | **v1.2.19 runs** | Notes |
|---|---:|---:|---|
| Standing still · avg tick | 7.139, 7.072 ms (mean 7.106) | **6.906, 6.832 ms (mean 6.869)** | -3.3% mean; both runs lower |
| Standing still · p50 / p90 | 6.953 / 8.526 and 6.895 / 8.850 | **6.813 / 8.534 and 6.673 / 8.222** | mean 6.924 / 8.688 → 6.743 / 8.378 ms |
| Standing still · p99 | 9.655, 10.226 ms (mean 9.941) | **9.550, 9.606 ms (mean 9.578)** | both runs lower |
| Standing still · p99.9 | 9.677, 10.682 ms | **9.763, 9.660 ms** | mean 10.180 → 9.712 ms |
| Standing still · join p99 | 18.796, 27.369 ms | **16.695, 16.458 ms** | short join sample; base spread is large |
| Standing still · peak RSS | 758.0, 757.1 MiB | **762.4, 763.9 MiB** | mean 757.6 → 763.2 MiB (+0.7%) |
| Walking · avg tick | 8.283, 7.979 ms (mean 8.131) | **7.797, 8.012 ms (mean 7.905)** | -2.8% mean; run 2 overlaps base run 2 |
| Walking · p50 / p90 | 7.352 / 10.313 and 7.482 / 9.714 | **7.053 / 9.197 and 7.257 / 10.008** | mean 7.417 / 10.014 → 7.155 / 9.602 ms |
| Walking · p99 | 13.719, 13.828 ms (mean 13.773) | **14.595, 14.212 ms (mean 14.404)** | both runs higher; not claimed as an improvement |
| Walking · p99.9 | 36.725, 14.425 ms | **21.219, 18.672 ms** | base run 1 outlier drives the mean drop |
| Walking · join p99 | 13.719, 14.698 ms | **18.231, 17.501 ms** | mean 14.21 → 17.87 ms; not claimed as an improvement |
| Walking · ticks > 50 ms | 0, 0 | **0, 0** | 120 samples per run |
| Walking · peak RSS | 840.4, 810.1 MiB | **897.6, 829.4 MiB** | mean 825.3 → 863.5 MiB (+4.6%); not claimed |

The standing-still average, p50, p90, p99 and p99.9 all improve in the mean and both p99
runs are lower. Walking average and p50 are lower, but one new average run overlaps the
base and both walking p99 runs and join p99 runs are higher; no walking tail improvement is
claimed from this short sample. Shared-host drift applies to all values.

## Per-stage timing (same runs)

Mean per call over the two runs, from the built-in region stage profiler:

| Stage (ms per tick) | Still v1.2.18 | Still v1.2.19 | Walk v1.2.18 | Walk v1.2.19 |
|---|---:|---:|---:|---:|
| `region-tick` | 6.756 | **6.313** (-6.6%) | 7.012 | **6.858** (-2.2%) |
| `track/core` | 2.021 | **1.946** (-3.7%) | 1.866 | 1.893 (+1.4%) |
| `players` | 0.633 | **0.585** (-7.6%) | 1.033 | **1.010** (-2.2%) |
| `region-random` | 0.949 | **0.922** (-2.8%) | 0.941 | **0.929** (-1.3%) |
| `global-tick/entity-tracking` | 0.860 | **0.789** (-8.2%) | 0.801 | 0.852 (+6.4%) |
| `containers/players` | 0.226 | 0.221 | 0.224 | 0.226 |
| `command-sync` | 0.199 | 0.204 | 0.203 | 0.202 |
| `region/refresh` | 0.123 | 0.153 | 0.168 | 0.142 |
| `after/falling` | 0.542 | 0.479 | 0.456 | 0.443 |
| `gravity` | 0.578 | 0.528 | 0.491 | 0.486 |
| `mobs/ai` | 0.579 | 0.562 | 0.717 | 0.621 |

The global-tracking, gravity, falling and mob-AI stages were not changed in this release;
their per-run swings are shared-host variation. Random-tick, tracker-core and player-effect
work were changed and move in the expected direction in the still runs; walk shows smaller
random/player movement and no tracker-core improvement between runs.

## Changes in this release

- **Random ticks (`random_tick.rs`):** packed `u16` action entries (12-bit handler index + 1,
  egg flag, lava flag) instead of a 16-byte `SampleAction` struct per state, with shared
  handler pointers; direct low-12-bit section index RNG; inline RNG helpers.
- **Tracker (`tracker.rs`):** lazy viewer-bitset `has_present` checks in
  `send_changes_arc`; single `has_any_seen()` per entity; `FramedEmit` hoists per-viewer
  buffers and copies full 64-bit viewer words in one contiguous loop.
- **Player effects (`region.rs`, `effect.rs`):** skip `ActiveEffects::tick` when empty, skip
  `tick_effects` with no active effects, and combine the four effect checks into one empty
  branch.

Output parity and tests are unchanged: the full workspace suite passed (3,297 passed,
0 failed, 16 ignored), including pinned checksum tests, and worldgen files were not
modified.

## Details

- Full release notes: [`docs/release-notes-v1.2.19.md`](../../release-notes-v1.2.19.md)
- Previous focused note: [`docs/perf/v1.2.18/README.md`](../v1.2.18/README.md)
- Latest full benchmark matrix: [`docs/perf/v1.2.17/README.md`](../v1.2.17/README.md)
- Verification in the release session: `cargo fmt --all -- --check`,
  `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`,
  and `cargo build --release -p ferrite-server -p ferrite-bench`.
