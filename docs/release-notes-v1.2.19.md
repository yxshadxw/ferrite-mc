# Ferrite 1.2.19

Release date: 2026-12-21.

This is a focused tick-path follow-up to 1.2.18. It shrinks and speeds up the random-tick
action lookup, removes unnecessary per-entity viewer bitset scans in the tracker, makes
partial-visibility entity broadcasts copy whole 64-viewer words, and adds idle fast paths
around player effects. No gameplay or worldgen parity behavior is changed and the full
workspace test suite passes.

## Performance changes

- **Random ticks:** the per-state action table is packed into `u16` entries (handler index
  plus turtle-egg and lava flags) with a small shared handler array, instead of a
  `SampleAction` struct with an optional function pointer per state. The table shrinks from
  roughly 450 KiB to roughly 60 KiB. Section indices use the low 12 bits of `next_u64()`
  directly (the same value as `next_int(4096)`), and the RNG helpers are marked inline.
- **Entity tracking:** `send_changes_arc` now scans the viewer bitset only when a teleport,
  change interval, dirty metadata/equipment or head-rotation update needs it, instead of on
  every entity every tick. `track_slice_with` computes `has_any_seen()` once per entity.
  `FramedEmit::emit` hoists the per-viewer buffer slice out of the bit loop and copies a
  decoded frame into 64 contiguous viewer buffers when a full word is set, avoiding 64 bit
  extraction steps for partial-visibility broadcasts.
- **Player effects:** `tick_effects` skips the effects tick entirely when no effects are
  active, `ActiveEffects::tick` returns early for an empty store, and the survival tick
  reads the four effect flags through one emptiness check.

## Benchmarks (release LTO, short A/B)

No new full 13-scenario matrix, worldgen scaling, terrain run or external server comparison
was performed for 1.2.19. The latest full report remains the
[v1.2.17 performance report](perf/v1.2.17/README.md).

The table below is a short release-LTO alternating A/B on 800 bots (fixture world, server
and client view 10, 6 s workload, 2 runs each, shared 12-vCPU host, no load isolation):
v1.2.18 (`/tmp/ferrite-bench-v1218`) against v1.2.19, base then new in each repeat.

| Workload | v1.2.18 | **v1.2.19** |
|---|---:|---:|
| Standing still · avg tick | 7.106 ms (7.139 / 7.072) | **6.869 ms** (6.906 / 6.832) |
| Standing still · p50 / p90 | 6.924 / 8.688 ms | **6.743 / 8.378 ms** |
| Standing still · p99 / p99.9 | 9.941 / 10.180 ms | **9.578 / 9.712 ms** |
| Standing still · join p99 | 23.08 ms (18.80 / 27.37) | 16.58 ms (16.70 / 16.46) |
| Standing still · peak RSS | 757.6 MiB | 763.2 MiB |
| Walking · avg tick | 8.131 ms (8.283 / 7.979) | **7.905 ms** (7.797 / 8.012) |
| Walking · p50 / p90 | 7.417 / 10.014 ms | **7.155 / 9.602 ms** |
| Walking · p99 / p99.9 | 13.773 / 25.575 ms | 14.404 / 19.946 ms |
| Walking · join p99 | 14.21 ms | 17.87 ms |
| Walking · ticks > 50 ms per run | 0 / 0 | 0 / 0 |
| Walking · peak RSS | 825.3 MiB | 863.5 MiB |

The standing-still improvement repeats in both runs (average, p50, p90, p99 and p99.9 all
lower). The walking average and p50 improve, but the second new run (8.012 ms) overlaps the
second base run (7.979 ms), walking p99 was higher in both v1.2.19 runs, and walking join
p99 was higher as well; those tails are not claimed as improved. Peak RSS moved by +0.7%
(still) and +4.6% (walk) in these short shared-host samples and is not claimed as either a
regression or an improvement. The walking p99.9 reduction is driven by one high base run
(36.725 ms vs 14.425 ms).

Per-call stage timings from the same runs (mean of the two runs, built-in region profiler)
show where the targeted paths moved:

| Stage (per tick) | Still v1.2.18 → v1.2.19 | Walk v1.2.18 → v1.2.19 |
|---|---:|---:|
| Whole region tick | 6.756 → 6.313 ms (-6.6%) | 7.012 → 6.858 ms (-2.2%) |
| Tracker core | 2.021 → 1.946 ms (-3.7%) | 1.866 → 1.893 ms (+1.4%) |
| Players | 0.633 → 0.585 ms (-7.6%) | 1.033 → 1.010 ms (-2.2%) |
| Random ticks | 0.949 → 0.922 ms (-2.8%) | 0.941 → 0.929 ms (-1.3%) |
| Global entity tracking | 0.860 → 0.789 ms (-8.2%) | 0.801 → 0.852 ms (+6.4%) |

The global-tracking, gravity, falling and mob-AI stages were not changed in this release;
their per-run swings on the shared host are shown in the perf note as context, not claimed
as effects of this change.

## Verification

- `cargo fmt --all -- --check` — pass
- `cargo clippy --workspace --all-targets -- -D warnings` — pass
- `cargo test --workspace` — **3,297 passed, 0 failed, 16 ignored** (118 test suites)
- `cargo build --release -p ferrite-server -p ferrite-bench` — pass (5 min 16 s)
- Pinned checksum and parity tests in the workspace suite passed; worldgen files are untouched.

See the [v1.2.19 performance note](perf/v1.2.19/README.md) and the latest full report,
[v1.2.17](perf/v1.2.17/README.md), for measurements.
