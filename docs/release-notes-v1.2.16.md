# Ferrite 1.2.16

Release date: 2026-12-20.

This release lands the worldgen optimization batch on top of the 1.2.15
follow-up: dense feature tiles, fused ore-vein density tables, memoized density bounds and
structure starts, batched climate/noise lookups, and the remaining tick/entity/fluid hot-path
tightening. Worldgen output stays bit-identical to 26.3.

## Benchmarks (release LTO, 2026-12-20)

Measured with the shipped `--release` profile (`lto = "fat"`, `codegen-units = 1`) on the same
shared 12-vCPU Xeon 8358 host. Values move with host load; runs are listed instead of a single
point. Full 13-scenario bot matrix and tick rows remain the
[v1.2.14 report](perf/v1.2.14/README.md); they were not rerun for 1.2.16.

| Workload | Previous reference | **v1.2.16 runs** | Notes |
|---|---:|---:|---|
| `terrain_bench` (64 chunks, best of 5) | 2.27 ms/ch (v1.2.14) | **1.4595 / 1.4786 / 1.4793 ms/ch** | median 1.4786 ms/ch, −34.9% vs 2.27 ms/ch; hash `7f1092f91dd440a0` |
| `worldgen_1t` 256 chunks × 5 reps, 1 thread | 55.6 cps (v1.2.14 report) | **89.17 / 91.46**, **88.86 / 91.11**, **89.27 / 91.42 cps** (last two reps) | first rep after warmup 79.69–81.79 cps; harness/session differ from v1.2.14, read the delta as approximate |
| `worldgen_1t` 2048 chunks × 2 reps, 12 threads | 351.3 cps (v1.2.14 report) | **511.79 / 506.12 / 510.84 cps** (second rep) | first rep 419.96 / 424.52 / 420.46 cps; warmup/lazy tables finish in rep 0 |
| `worldgen_hash` (8 seed/origin configs) | md5 `cfa1b6d3c337f6f4e3f4da6f0afdd3de` | **md5 `cfa1b6d3c337f6f4e3f4da6f0afdd3de`** | matches the pinned multi-seed checksum table |

The `terrain_bench` hash `7f1092f91dd440a0`, the pinned full-generation features hash
`1953490932214804893`, and the multi-seed and rare-biome checksum tests all pass unchanged.

### Surface climate candidate A/B

The surface climate change (reusing the chunk's 4×4 batched climate columns and pre-warming the
6×6 outer ring through a pure base-column cache, with the biome R-tree lookup kept lazy) was
compared with the pre-change release binary on the same host:

- `worldgen_1t` 256×5, 1 thread: steady last rep median 91.42 cps after vs 91.47 cps before.
- `terrain_bench`: 1.4595–1.4793 ms/ch after vs 1.4441–1.4864 ms/ch before.

The ranges overlap; this A/B shows **no clear throughput gain** from the climate change. It is
kept because it is bit-identical and neutral in these runs. An earlier attempt to precompute the
biome R-tree `col_zero` result broke `overworld_surface_rare_biomes_checksum_is_stable` because
the R-tree tie-break depends on call order; the shipped version resolves that lookup lazily in
the original order. A separate legacy-noise tail-batching experiment in `noise.rs` was reverted
after showing no gain.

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

These changes are part of the release tree but were **not** benchmarked with a new full tick
run in this session; no tick-speedup claim is made.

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

Not run in this session: full `cargo test --workspace`, the ignored surface-sweep checksum, and
a full release bot/tick benchmark matrix.

See the [v1.2.16 perf note](perf/v1.2.16/README.md) for benchmark details and links.
