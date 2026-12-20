# Ferrite 1.2.17

Release date: 2026-12-20.

This release is a follow-up to 1.2.16. It fixes crafting-result and inventory sync,
water-animal air ticks, frozen `WORLD_SURFACE_WG` heightmaps, the feature terrain cache
overwrite and locator waypoint frame overhead. It also makes the external benchmark
client compatible with Paper-family regression servers. Worldgen output stays bit-identical
to 26.3.

## Benchmarks (release LTO, 2026-12-20)

The full v1.2.17 suite was rerun on the shipped `--release` profile (`lto = "fat"`,
`codegen-units = 1`) on the same shared 12-vCPU Xeon 8358 host; no earlier release values are
carried into these results. Full tables, raw logs and charts are in the
[v1.2.17 performance report](perf/v1.2.17/README.md).

| Workload | **v1.2.17 measurement** | Notes |
|---|---:|---|
| 13-scenario bot matrix (27 runs, bots wait for the full join storm before walking) | **7.83 ms avg / 14.50 ms p99** at 800 bots/view 10 | max 34.2 ms, 0 ticks > 50 ms, 870.5 MiB peak RSS; 1,000 bots/view 2: 4.46 ms / 9.54 ms, 861 MiB; join p99 18.2 ms (800/view 10) and 19.0 ms (1,000/view 2); medians of 2 runs (3 for 800/view 10); 1-minute load at run start 1.4–9.8 |
| `worldgen_bench` Overworld, 1 / 12 threads | **101.3 / 614.0 cps** | 6.06× at 12T, 50.5% efficiency; 1–12 thread scaling in the report |
| `worldgen_bench` Nether / End at 12 threads | **890.3 / 4,030.0 cps** | 1T/4T/12T: Nether 145.8 / 560.5 / 890.3; End 617.0 / 2,370.8 / 4,030.0 |
| `terrain_bench` (64 chunks, best of 5) | **median 1.456 ms/ch** | 5 runs 1.451–1.475 ms/ch; hash `7f1092f91dd440a0` |
| `worldgen_hash` (8 seed/origin configs) | **md5 `cfa1b6d3c337f6f4e3f4da6f0afdd3de`** | matches the pinned multi-seed checksum table |
| Same-host external comparison, 100 bots | **4.81 ms join p50, 442 MiB peak RSS** | Paper 2,222 ms / 1,658 MiB, Folia 5,375 ms / 1,582 MiB, Purpur 2,011 ms / 1,624 MiB, Leaf 2,117 ms / 1,621 MiB |
| Same-host external comparison, 400 bots | **8.68 ms join p50, 658 MiB peak RSS** | Paper 10,525 ms / 2,549 MiB, Purpur 11,077 ms / 2,408 MiB, Leaf 8,668 ms / 3,164 MiB; Folia failed the join phase (300 s barrier, 0 joined) |

The tick matrix values are within a few percent of the v1.2.16 rerun (+2.0% average at
800 bots/view 10, +6.1% at 1,000 bots/view 2) on the shared host; this release makes no
isolated tick-speedup claim. The `terrain_bench` hash `7f1092f91dd440a0`, the pinned
full-generation features hash `1953490932214804893`, and the multi-seed and rare-biome
checksum tests all pass unchanged. The 1,000 cps worldgen goal remains unreached.

The external comparison uses one fresh run per server per load point (100 and 400 bots)
with clean worlds, `view-distance=8`, seed 0 and the same external bot client; see the
[v1.2.17 report](perf/v1.2.17/README.md) for method, raw outputs and caveats.

## Fixes

- **Crafting result sync:** the plain inventory menu now broadcasts crafting result slot
  changes when the inventory fast path is in sync, so the result slot no longer stays stale
  after a craft.
- **Inventory sync fast path:** `inventory_in_sync` skips clean remote-backed slots when the
  revision is unchanged, uses a dirty flag after client predictions or external remote writes,
  and compares only the result and crafting grid when the fast path applies. Hashed remote
  stack matching checks lengths and membership without allocating or sorting a `Vec`.
- **Fish air ticks:** water animals count air loss once per full tick instead of twice.
  A stranded salmon loses 1 air per tick, keeps its 300-tick air supply, and drowns on its
  320th dry tick.
- **Worldgen frozen heightmap:** `WORLD_SURFACE_WG` stays the bare terrain height after
  structures and ruined-portal spills are laid into the neighbour snapshot; only the live
  `WORLD_SURFACE` rises. Worldgen surface queries read the frozen map.
- **Feature terrain cache:** generating a chunk no longer replaces the shared `terrain_of`
  neighbour snapshot with `own_terrain`; later neighbours still see structures and portals.
  `own_terrain` stays in the current chunk's ore host seen cache.
- **Locator waypoints:** cache per-source position/chunk frames across syncs and share
  dead-source removal frames, so unchanged sources reuse cached frames.
- **Benchmark client:** the external bot walk now sends `client_tick_end` after each move.
  Paper, Folia, Purpur and Leaf accept one position packet per client tick and reset that gate
  only on `client_tick_end`; without it they kick the bot with `Invalid move player packet
  received`. Ferrite ignores the packet. The in-process matrix also waits for all bots to
  finish joining before walking, so join p99 is not mixed with walk load.
- **Bench UI:** official v1.2.17 baselines, version labels and Korean/English preset
  descriptions updated; the translation test covers `data-i18n-aria`, `data-i18n-title` and
  `data-i18n-placeholder` labels as well as `data-i18n`.

## Verification

- `cargo fmt --all -- --check` — pass
- `cargo clippy --workspace --all-targets -- -D warnings` — pass
- `cargo test -p ferrite-inventory --lib` — 82 passed
- `cargo test -p ferrite-bench --bin ferrite-bench ui_tests` — 2 passed
- `cargo test -p ferrite-server --lib -- checksum` — 5 passed, 1 ignored:
  - `overworld_full_generation_checksum_is_stable` (features hash `1953490932214804893`)
  - `overworld_multi_seed_checksums_are_stable`
  - `overworld_surface_rare_biomes_checksum_is_stable`
  - 2 chat checksum tests
  - `overworld_surface_sweep_checksums_are_stable` is `#[ignore]` (slow in debug builds) and
    was not run
- `cargo test -p ferrite-server --lib -- world_surface_wg` — 1 passed
  (`world_surface_wg_ignores_structures_and_portals`)
- `cargo test -p ferrite-server --lib -- waypoints::` — 15 passed, 1 ignored
  (`bench_locator_sync_800_players`)
- `cargo test -p ferrite-server --lib -- inventory` — 18 passed
- `worldgen_hash | md5sum` — `cfa1b6d3c337f6f4e3f4da6f0afdd3de`
- `terrain_bench` — hash `7f1092f91dd440a0`

Not run: full `cargo test --workspace`, the ignored surface-sweep checksum and the ignored
waypoint benchmark. The full release bot matrix, worldgen scaling, terrain runs and same-host
Paper/Folia/Purpur/Leaf comparison were rerun on 2026-12-20 and are recorded in the
[v1.2.17 performance report](perf/v1.2.17/README.md).

See the [v1.2.17 perf note](perf/v1.2.17/README.md) for benchmark details and links.
