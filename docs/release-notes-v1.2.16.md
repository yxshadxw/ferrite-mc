# Ferrite 1.2.16

Release date: 2026-12-20.

This release lands the worldgen optimization batch on top of the 1.2.15
follow-up: dense feature tiles, fused ore-vein density tables, memoized density bounds and
structure starts, batched climate/noise lookups, and the remaining tick/entity/fluid hot-path
tightening. Worldgen output stays bit-identical to 26.3.

## Benchmarks (release LTO, 2026-12-20)

The full v1.2.16 suite was rerun on the shipped `--release` profile (`lto = "fat"`,
`codegen-units = 1`) on the same shared 12-vCPU Xeon 8358 host; no earlier release values are
carried into these results. Full tables, raw logs and charts are in the
[v1.2.16 performance report](perf/v1.2.16/README.md).

| Workload | **v1.2.16 measurement** | Notes |
|---|---:|---|
| 13-scenario bot matrix (27 runs, bots wait for the full join storm before walking) | **7.68 ms avg / 13.60 ms p99** at 800 bots/view 10 | max 31.8 ms, 0 ticks > 50 ms, 903.2 MiB peak RSS; 1,000 bots/view 2: 4.20 ms / 9.40 ms, 903 MiB; join p99 18.7 ms (800/view 10) and 19.9 ms (1,000/view 2); medians of 2 runs (3 for 800/view 10) |
| `worldgen_bench` Overworld, 1 / 12 threads | **100.7 / 617.6 cps** | 6.13× at 12T, 51.1% efficiency; 1–12 thread scaling in the report |
| `worldgen_bench` Nether / End at 12 threads | **861.7 / 3,906.9 cps** | 1T/4T/12T: Nether 142.9 / 559.9 / 861.7; End 624.7 / 2,466.3 / 3,906.9 |
| `terrain_bench` (64 chunks, best of 5) | **median 1.478 ms/ch** | 5 runs 1.453–1.500 ms/ch; hash `7f1092f91dd440a0` |
| `worldgen_hash` (8 seed/origin configs) | **md5 `cfa1b6d3c337f6f4e3f4da6f0afdd3de`** | matches the pinned multi-seed checksum table |
| Same-host external comparison, 100 bots | **4.88 ms join p50, 437 MiB peak RSS** | Paper 2,149 ms / 1,662 MiB, Folia 5,583 ms / 1,602 MiB, Purpur 2,324 ms / 1,619 MiB, Leaf 2,316 ms / 1,632 MiB |
| Same-host external comparison, 400 bots | **10.48 ms join p50, 655 MiB peak RSS** | Paper 10,830 ms, Purpur 11,762 ms, Leaf 6,592 ms; Folia did not complete the join phase |

The `terrain_bench` hash `7f1092f91dd440a0`, the pinned full-generation features hash
`1953490932214804893`, and the multi-seed and rare-biome checksum tests all pass unchanged.
The 1,000 cps worldgen goal remains unreached.

### Surface climate candidate A/B

The surface climate change (reusing the chunk's 4×4 batched climate columns and pre-warming the
6×6 outer ring through a pure base-column cache, with the biome R-tree lookup kept lazy) was
compared with the pre-change release binary in the earlier A/B session; the ranges overlapped,
so the A/B showed **no clear throughput gain** from the climate change. It is kept because it is
bit-identical and neutral in those runs. An earlier attempt to precompute the biome R-tree
`col_zero` result broke `overworld_surface_rare_biomes_checksum_is_stable` because the R-tree
tie-break depends on call order; the shipped version resolves that lookup lazily in the original
order. A separate legacy-noise tail-batching experiment in `noise.rs` was reverted after showing
no gain. See the [v1.2.16 performance report](perf/v1.2.16/README.md) for the fresh 2026-12-20
measurements.

## Worldgen changes

- **Dense feature tile:** feature steps run against a 3×3-chunk dense tile
  (`[chunk][z][y][x]`) filled once from raw terrain, with AVX2 row copy/fill for neighbour
  chunks, compact bit overlays, per-state bitsets and inline environment-scan predicates. Ore
  candidates whose inputs are context-free are cached and replayed directly into the target
  chunk/tile. Common ore rules use a per-state target table; biome checks use 64/128-bit masks;
  nearby-chunk biome masks and `WORLD_SURFACE_WG` heights are cached.
- **Ore veins:** canonical per-noise interpolation buffers are shared across vein trees, and
  vanilla-shaped vein trees fuse into dense per-block density tables (scalar or AVX2, same
  operation order). Per-height vein eligibility masks and pre-warming skip work outside the
  vein's accepted range.
- **Density and noise:** conservative node bounds are memoized per evaluation generation;
  noise pair bounds and batched 2D/3D evaluation avoid repeated bounds work; legacy noise adds
  paired permutation loads, shared-register two-layer AVX2 kernels and uniform-`x` 8-wide
  surface kernels. Absolute-value bounds skip unaffected evaluation branches.
- **Surface rules:** per-height specialized material rules fold deterministic gradient branches
  and dead veins, use fast below-surface paths, test biome sets with cell masks, and skip
  impossible biome branches before corner selection. The unrolled 8-corner biome-distance
  selection matches the scalar operation order bit-for-bit.
- **Structures and placement:** beardifier pieces/junctions are bucketed per chunk column with
  tight influence boxes; structure start and potential-chunk computations are memoized per
  `(seed, spec, cell)` and bounded by distance; placement ring biome searches run in 16-column
  batches.
- **Surface climate columns:** `ClimateSampler::sample_batch_2d_cached_n` generalizes the
  16-column batch wrapper; the chunk's 4×4 climate columns are reused by the surface pass and
  the outer ring is pre-warmed through a pure base-column cache. Biome R-tree lookups remain lazy
  so tie-breaking is unchanged.

## Tick and entity changes

These changes are part of the release tree. The fresh v1.2.16 full 13-scenario matrix is in the
[v1.2.16 performance report](perf/v1.2.16/README.md); no isolated per-change tick-speedup claim
is made.

- **AI and natural spawning:** clustered-player target grid uses dense cells for O(1) lookup;
  natural spawn distance checks use per-chunk player lists instead of scanning the full roster.
- **Physics and tracking:** `fluid_heights` scans the bounding box once for both water and lava;
  viewer distance masks in the entity tracker use AVX2 over full 64-viewer words with a scalar
  reference test.
- **Fluids, gravity and random ticks:** fluid tick queues skip idle advance and scan parked
  chunks only when the ticking-set generation changes; gravity parked-check scans use the same
  generation; random-tick chunk access uses a direct-mapped weak cache of chunk, section mask and
  immutability.
- **Server paths:** fluid block updates batch encoding and shared framing per chunk; waypoint
  sync skips unchanged source/receiver pairs and uses a dot-product azimuth threshold;
  ticking-section masks are cached for immutable chunks; `block_tags` caches loaded tag files;
  `SharedFrame` hot fields are placed on one cache line.
- Minor: entity item/RNG cleanups and structure block helpers.

## Verification

- `cargo fmt --all -- --check` — pass
- `cargo clippy --workspace --all-targets -- -D warnings` — pass
- `cargo test -p ferrite-worldgen` — pass (unit, `batch_noise`, `vanilla_parity`)
- `cargo test -p ferrite-server --lib checksum` — 5 passed, 1 ignored:
  - `overworld_full_generation_checksum_is_stable` (features hash `1953490932214804893`)
  - `overworld_multi_seed_checksums_are_stable`
  - `overworld_surface_rare_biomes_checksum_is_stable`
  - 2 chat checksum tests
  - `overworld_surface_sweep_checksums_are_stable` is `#[ignore]` (slow in debug builds) and
    was not run
- `worldgen_hash | md5sum` — `cfa1b6d3c337f6f4e3f4da6f0afdd3de`
- `terrain_bench` — hash `7f1092f91dd440a0`

Not run: full `cargo test --workspace` and the ignored surface-sweep checksum. The full release
bot matrix, worldgen scaling, terrain runs and same-host Paper/Folia/Purpur/Leaf comparison were
rerun on 2026-12-20 and are recorded in the [v1.2.16 performance report](perf/v1.2.16/README.md).

See the [v1.2.16 perf note](perf/v1.2.16/README.md) for benchmark details and links.
