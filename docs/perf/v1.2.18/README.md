# Ferrite v1.2.18 — Release Performance Note

Release date: 2026-12-21. Focused follow-up to
[`v1.2.17`](../v1.2.17/README.md): tick-path optimizations across region player scans,
natural spawning and census, entity tracking, falling blocks, gravity, mob AI target grids,
hoppers, inventory matching and recipe-unlock tables.

## Benchmark status

**No new full release-binary 13-scenario matrix, worldgen scaling, terrain run or external
comparison was run for v1.2.18.** The latest full `--release` (`lto = "fat"`) matrix, charts
and raw logs remain the [`v1.2.17` report](../v1.2.17/README.md). The site leaderboard
baseline therefore remains v1.2.17.

The measurements below are a short release-LTO alternating A/B on the shared 12-vCPU Xeon
8358: the v1.2.17 release binary (`/tmp/ferrite-bench-v1217`) vs the v1.2.18 release binary,
800 bots, fixture world, server/client view 10, stagger 5 ms, 6 s walk, 2 runs each, base
then new on each repeat. They are not a quiet-host or matched-load A/B; shared-host drift
applies, especially to RSS.

| Workload (release LTO) | v1.2.17 runs | **v1.2.18 runs** | Notes |
|---|---:|---:|---|
| Standing still · avg tick | 8.525, 8.325 ms (mean 8.425) | **7.001, 7.015 ms (mean 7.008)** | -16.8% mean |
| Standing still · p50 / p90 | 7.651 / 9.718 and 7.017 / 9.788 | **6.929 / 8.570 and 6.825 / 8.764** | mean 7.334 / 9.753 → 6.877 / 8.667 ms |
| Standing still · p99 | 26.419, 27.280 ms (mean 26.849) | **10.760, 10.465 ms (mean 10.613)** | both runs lower |
| Standing still · p99.9 | 33.016, 34.785 ms | **11.212, 12.687 ms** | both runs lower |
| Standing still · join p99 | 18.561, 18.458 ms | **12.586, 11.035 ms** | mean 18.509 → 11.811 ms |
| Standing still · peak RSS | 765.9, 756.6 MiB | **760.3, 762.7 MiB** | mean 761.3 → 761.5 MiB |
| Walking · avg tick | 8.424, 8.321 ms (mean 8.372) | **7.969, 8.284 ms (mean 8.127)** | -2.9% mean; run 2 overlaps base |
| Walking · p50 / p99 | 7.649 / 14.678 and 7.527 / 16.372 | **7.179 / 14.260 and 7.434 / 14.413** | mean p99 15.525 → 14.337 ms |
| Walking · join p99 | 18.619, 17.796 ms | **11.732, 11.872 ms** | mean 18.207 → 11.802 ms |
| Walking · ticks > 50 ms | 1, 1 | **0, 0** | 120 samples per run |
| Walking · peak RSS | 816.5, 831.9 MiB | 881.4, 844.7 MiB | mean 824.2 → 863.1 MiB (+4.7%); not claimed as either direction |

## Tick-path changes

- **Region roster scans:** one local-player pass for mob targets, held items, sleepers,
  untargetable UUIDs and lead-candidate tracking; `leads_mob` refresh skipped without
  leashes; single sort/dedup for ticking centers; XP-orb `alive` list built only when orbs
  exist; reduced beehive/sculk player sweeps; natural-spawn census republished only after an
  actual insert.
- **Commands and player data:** UUID-indexed `GameState` lookups, changed-only vitals
  updates, revision-gated inventory NBT, and no chunk-stream work while awaiting a batch.
- **Tracking:** AVX2 64-viewer word path, viewer bounding-box all-in/all-out decisions with
  a safe margin, and a steady-bitset shortcut when pairing bits are already at target.
- **Spawning and traversal:** player bounding-box early rejection, stacked-player
  aggregation and all-same-position fast paths in `natural.rs`; sparse `falling_keys` in
  `EntityStore`; lazy gravity fluid world; target-grid rebuild gated on untargetable
  players.
- **Other hot paths:** hopper idle fast path keyed by scan/mutation epochs, direct
  `Remote::matches` comparisons, precomputed biome recipe criteria, re-used below-block
  state in survival ticks, and reduced 20-tick scan work.

Output parity and tests are unchanged: the full workspace suite passed (3,297 passed,
0 failed, 16 ignored), including pinned checksum tests, and worldgen files were not
modified.

## Details

- Full release notes: [`docs/release-notes-v1.2.18.md`](../../release-notes-v1.2.18.md)
- Latest full benchmark matrix: [`docs/perf/v1.2.17/README.md`](../v1.2.17/README.md)
- Verification in the release session: `cargo fmt --all -- --check`,
  `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`,
  and `cargo build --release -p ferrite-server -p ferrite-bench`.
