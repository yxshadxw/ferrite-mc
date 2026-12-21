# Ferrite 1.2.19

Release date: 2026-12-21.

This is a tick-path follow-up to 1.2.18. It shrinks and speeds up the random-tick
action lookup, removes unnecessary per-entity viewer bitset scans in the tracker, makes
partial-visibility entity broadcasts copy whole 64-viewer words, and adds idle fast paths
around player effects. It also includes the v1.2.18 tick-path work: single-pass player
roster scans, cached or skipped per-player work, reduced spawn/census work, sparse
falling-block iteration, faster entity-tracking range checks and recipe-unlock biome
tables. No gameplay or worldgen parity behavior is changed and the full workspace test
suite passes.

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
- **Included from 1.2.18:** single-pass region player roster scans, cached or skipped
  per-player work, reduced spawn/census work, sparse falling-block iteration, faster
  entity-tracking range checks and recipe-unlock biome tables. See the
  [v1.2.18 release notes](release-notes-v1.2.18.md).

## Benchmarks (release LTO, full rerun on 2026-12-21)

The full v1.2.19 suite was rerun on the shipped `--release` profile (`lto = "fat"`,
`codegen-units = 1`) on the same shared 12-vCPU Xeon 8358 host; no earlier release values
are carried into these results. Full tables, raw logs and charts are in the
[v1.2.19 performance report](perf/v1.2.19/README.md).

| Workload | **v1.2.19 measurement** | Notes |
|---|---:|---|
| 13-scenario bot matrix (27 runs, bots wait for the full join storm before walking) | **7.32 ms avg / 11.73 ms p99** at 800 bots/view 10 | max 29.6 ms, 0 ticks > 50 ms, 867.7 MiB peak RSS; 1,000 bots/view 2: 4.34 ms / 8.92 ms, 885 MiB; join p99 9.6 ms (800/view 10) and 7.2 ms (1,000/view 2); medians of 2 runs (3 for 800/view 10); 1-minute load at run start 0.74–10.02 |
| `worldgen_bench` Overworld, 1 / 12 threads | **99.9 / 611.7 cps** | 6.12× at 12T, 51.0% efficiency; 1–12 thread scaling in the report |
| `worldgen_bench` Nether / End at 12 threads | **872.5 / 3,920.2 cps** | 1T/4T/12T: Nether 142.0 / 551.5 / 872.5; End 623.4 / 2,464.7 / 3,920.2 |
| `terrain_bench` (64 chunks, best of 5) | **median 1.470 ms/ch** | 5 runs 1.466–1.481 ms/ch; hash `7f1092f91dd440a0` |
| `worldgen_hash` (8 seed/origin configs) | **md5 `cfa1b6d3c337f6f4e3f4da6f0afdd3de`** | matches the pinned multi-seed checksum table |
| Same-host external comparison, 100 bots | **4.77 ms join p50, 459 MiB peak RSS** | Paper 2,044 ms / 1,626 MiB, Folia 5,327 ms / 1,576 MiB, Purpur 2,213 ms / 1,702 MiB, Leaf 2,098 ms / 1,641 MiB |
| Same-host external comparison, 400 bots | **9.43 ms join p50, 703 MiB peak RSS** | Paper 9,871 ms / 2,681 MiB, Purpur 11,449 ms / 2,905 MiB, Leaf 8,421 ms / 3,209 MiB; Folia failed the join phase (300 s barrier, 0 joined) |

Compared with the v1.2.17 full rerun, the 800/view 10 median average fell from 7.83 to
7.32 ms (-6.6%) and p99 from 14.50 to 11.73 ms (-19.1%); 1,000/view 2 was 4.46 → 4.34 ms
(-2.8%) with p99 9.54 → 8.92 ms (-6.4%); 200/view 16 was 5.03 → 4.75 ms (-5.6%) with p99
9.03 → 9.09 ms (+0.7%). Not every scenario moved down: 800/view 6 was 5.48 → 5.56 ms
(+1.5%) and p99 10.77 → 12.05 ms (+12.0%). Worldgen and terrain are slightly lower than
v1.2.17 (99.9 vs 101.3 cps at 1T, 611.7 vs 614.0 at 12T, terrain 1.470 vs 1.456 ms/ch) on
the shared host; worldgen files were not modified and the terrain hash is unchanged. The
external comparison is one fresh run per load point: Ferrite 100-bot join p50 is
essentially unchanged (4.81 → 4.77 ms) while 400-bot join p50 and peak RSS are higher than
v1.2.17 (8.68 → 9.43 ms, 658 → 703 MiB); no external-comparison improvement is claimed.
The tick matrix and worldgen scaling are medians of repeated runs on a shared host whose
1-minute load at run start ranged 0.74–10.02; read them with that caveat.

## Verification

- `cargo fmt --all -- --check` — pass
- `cargo clippy --workspace --all-targets -- -D warnings` — pass
- `cargo test --workspace` — **3,297 passed, 0 failed, 16 ignored** (118 test suites)
- `cargo build --release -p ferrite-server -p ferrite-bench` and release example
  binaries (`worldgen_bench`, `worldgen_hash`, `terrain_bench`) — pass
- Pinned checksum and parity tests in the workspace suite passed; worldgen files are
  untouched. The full release-LTO matrix, worldgen scaling, terrain runs and same-host
  external comparison were rerun on 2026-12-21 and are recorded in the
  [v1.2.19 performance report](perf/v1.2.19/README.md).

See the [v1.2.19 performance report](perf/v1.2.19/README.md) for benchmark details, raw
logs and charts.
