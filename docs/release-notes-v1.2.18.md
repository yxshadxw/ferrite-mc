# Ferrite 1.2.18

Release date: 2026-12-21.

This is a focused tick-path follow-up to 1.2.17. It reduces per-tick work in the region
roster scans, natural spawning and census, entity tracking, falling blocks, gravity, mob AI
target grids, hoppers, inventory menu matching and recipe-unlock criteria. Worldgen output
is unchanged and the full workspace test suite passes.

## Performance changes

- **Player roster scans:** `tick_mobs_with_env` builds targets, held items, sleepers,
  untargetable UUIDs and the lead-candidate flag in one pass over local players. The
  `leads_mob` refresh runs only when leashes exist, `refresh_ticking` sorts and dedups once,
  and the `alive` list for XP orbs is built only when an orb exists.
- **Player data and commands:** `GameState` indexes players by UUID so `set_position`,
  `set_dimension` and `apply_vitals` resolve in O(1); only changed players are sent through
  `apply_vitals`, and inventory NBT is rebuilt only when the inventory revision changes.
- **Region tick paths:** chunk streaming runs only when the player queue is non-empty and
  not awaiting a batch; survival ticks reuse the block below the player; empty held/effect
  entries are removed from the 20-tick scan; recipe apply work is skipped when no held item
  changed; beehive and sculk player sweeps do less work; natural-spawn census is republished
  only when mobs were inserted.
- **Entity tracking:** the 64-viewer word path uses AVX2 where available, roster/viewer
  bounding boxes allow early all-in-range/all-out-of-range decisions with a safe margin, and
  the per-word pairing update is skipped when the stored `seen_bits` already match the
  target mask.
- **Spawning and entity updates:** `natural.rs` rejects distant queries from the player
  bounding box, aggregates stacked players, and skips position maps when everyone shares
  one position. `EntityStore` keeps a sparse `falling_keys` list so falling-block ticks no
  longer scan the whole store. `Gravity::tick` creates its fluid world lazily.
- **Mob AI and recipe unlock:** `TargetGrid::all_target_grid` rebuilds only when an
  untargetable player exists; biome recipe criteria are precomputed per biome.
- **Hopper and inventory:** hovers use an idle fast path keyed by scan epoch and mutation
  epoch; `Remote::matches` compares known stacks directly without extra allocations.

## Benchmarks (release LTO, short A/B)

No new full 13-scenario matrix, worldgen scaling, terrain run or external server comparison
was performed for 1.2.18. The latest full report remains the
[v1.2.17 performance report](perf/v1.2.17/README.md).

The table below is a short release-LTO alternating A/B on 800 bots (fixture, server/client
view 10, 6 s walk, 2 runs each, shared 12-vCPU host, no load isolation). Values are the mean
of the two runs, with individual runs in parentheses where useful.

| Workload | v1.2.17 | **v1.2.18** |
|---|---:|---:|
| Standing still · avg tick | 8.425 ms (8.525 / 8.325) | **7.008 ms** (7.001 / 7.015) |
| Standing still · p50 / p90 | 7.334 / 9.753 ms | **6.877 / 8.667 ms** |
| Standing still · p99 / p99.9 | 26.849 / 33.900 ms | **10.613 / 11.950 ms** |
| Standing still · peak RSS | 761.3 MiB | 761.5 MiB |
| Walking · avg tick | 8.372 ms (8.424 / 8.321) | **8.127 ms** (7.969 / 8.284) |
| Walking · p50 / p99 | 7.588 / 15.525 ms | **7.306 / 14.337 ms** |
| Walking · ticks > 50 ms per run | 1 / 1 | **0 / 0** |
| Walking · join p99 | 18.21 ms | **11.80 ms** |
| Walking · peak RSS | 824.2 MiB (816.5 / 831.9) | 863.1 MiB (881.4 / 844.7) |

The standing-still average and p99 improvements repeat in both runs; the walking average
improvement is small and overlaps between runs (new run 2 was 8.284 ms vs base 8.321 ms).
Walking peak RSS was 4.7% higher on average in these two runs; no memory regression or
improvement claim is made from this short sample. Shared-host drift applies to all values.

## Verification

- `cargo fmt --all -- --check` — pass
- `cargo clippy --workspace --all-targets -- -D warnings` — pass
- `cargo test --workspace` — **3,297 passed, 0 failed, 16 ignored** (118 test suites)
- `cargo build --release -p ferrite-server -p ferrite-bench` — pass
- Pinned checksum and parity tests in the workspace suite passed; worldgen files are untouched.

See the [v1.2.18 performance note](perf/v1.2.18/README.md) and the latest full report,
[v1.2.17](perf/v1.2.17/README.md), for measurements.
