# Ferrite v1.2.16 — Release Performance Note

Release date: 2026-12-20. Worldgen optimization release on top of
[`v1.2.15`](../v1.2.15/README.md): dense feature tiles, fused ore-vein tables, memoized
density bounds and structure starts, batched climate/noise lookups, and tick/entity/fluid
hot-path tightening.

## Benchmark status

**No new full release-binary 13-scenario bot matrix was run for v1.2.16.** The latest full
`--release` (`lto = "fat"`) matrix, charts and raw logs remain the
[`v1.2.14` report](../v1.2.14/README.md). The site leaderboard baseline therefore remains
v1.2.14.

Worldgen benchmarks below were rerun with the shipped `--release` LTO build on 2026-12-20 on
the same shared 12-vCPU Xeon 8358 host. These are worldgen-only runs; they do not measure the
tick changes in the tree.

| Workload (`--release`, LTO) | Previous reference | **v1.2.16 runs** | Notes |
|---|---:|---:|---|
| `terrain_bench` (64 chunks, best of 5, 3 runs) | 2.27 ms/ch (v1.2.14) | **1.4595 / 1.4786 / 1.4793 ms/ch** | median 1.4786 ms/ch (−34.9% vs 2.27 ms/ch); hash `7f1092f91dd440a0` |
| `worldgen_1t` 256 chunks × 5 reps, 1 thread | 55.6 cps (v1.2.14 report) | **89.17 / 91.46**, **88.86 / 91.11**, **89.27 / 91.42 cps** | steady-state last two reps; first rep after warmup 79.69–81.79 cps |
| `worldgen_1t` 2048 chunks × 2 reps, 12 threads | 351.3 cps (v1.2.14 report) | **511.79 / 506.12 / 510.84 cps** | second rep; first rep 419.96 / 424.52 / 420.46 cps |
| `worldgen_hash` (8 seed/origin configs) | md5 `cfa1b6d3c337f6f4e3f4da6f0afdd3de` | **md5 `cfa1b6d3c337f6f4e3f4da6f0afdd3de`** | matches the pinned multi-seed checksum table |

The v1.2.14 worldgen numbers come from a different run/session and harness path; treat the
computed deltas as approximate, not as a controlled A/B. The `worldgen_1t` first rep includes
lazy table/cache warm-up, so steady-state numbers are the last two reps.

### Surface climate A/B

The climate change reuses the chunk's batched 4×4 climate columns in the surface pass and
pre-warms the 6×6 ring via a pure base-column cache; biome R-tree lookups stay lazy to preserve
tie-break order. Compared with the pre-change release binary on the same host:

| Workload | Before | After |
|---|---:|---:|
| `worldgen_1t` 256×5, 1 thread (last rep median) | 91.47 cps | 91.42 cps |
| `terrain_bench` (3 runs) | 1.4441 / 1.4864 / 1.4456 ms/ch | 1.4595 / 1.4786 / 1.4793 ms/ch |

Ranges overlap and the change shows **no clear throughput gain** in this A/B. It is included
because it is bit-identical and neutral in these runs. The earlier precomputed-biome lookup
version failed `overworld_surface_rare_biomes_checksum_is_stable`; the lazy-R-tree version
passes. A legacy-noise tail-batching experiment was reverted after showing no gain.

## Parity checks

- `worldgen_hash | md5sum`: `cfa1b6d3c337f6f4e3f4da6f0afdd3de`
- `terrain_bench` hash: `7f1092f91dd440a0`
- Pinned full-generation features hash: `1953490932214804893`
- `overworld_multi_seed_checksums_are_stable` and
  `overworld_surface_rare_biomes_checksum_is_stable`: pass
- `overworld_surface_sweep_checksums_are_stable`: ignored in debug builds, not run
- `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo test -p ferrite-worldgen`, and the server checksum test set pass

## Details

- Full release notes: [`docs/release-notes-v1.2.16.md`](../../release-notes-v1.2.16.md)
- Latest full benchmark matrix: [`docs/perf/v1.2.14/README.md`](../v1.2.14/README.md)
- Previous focused note: [`docs/perf/v1.2.15/README.md`](../v1.2.15/README.md)
