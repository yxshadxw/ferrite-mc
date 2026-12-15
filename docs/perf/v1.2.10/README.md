# Ferrite v1.2.10 (MC 26.3 / Proto 777) — Waves 32–40 Report

Measured on the 1.2.10 tree (Waves 32–40, 2026-12-15) on the shared 12-vCPU
`Intel(R) Xeon(R) Platinum 8358 CPU @ 2.60GHz`, 62 GiB RAM, Linux, Rust,
Edition 2024, `--release` (`lto = "fat"`, `codegen-units = 1`, `mimalloc`).

![Ferrite v1.2.9 13-scenario baseline](https://raw.githubusercontent.com/yxshadxw/ferrite-mc/v1.2.9/docs/perf/v1.2.9/latency-tail.png)

## What changed in Waves 32–40 (`v1.2.9 → v1.2.10`)

| Wave | Area | Key optimizations |
|---|---|---|
| **Wave 32** | `ferrite-worldgen` | Multi-slot `EVAL_CACHE_POOL` (`Vec<EvalCache>`) fixing double-borrow misses in `finish_chunk_surface_and_biomes`; `BIOMES_GRID_POOL` reusing `13.8 KiB` per chunk; L1-sequential `heights` scan in `MaterialSystem::build_surface` + stack `[bool; 512]` `below_may_apply`; borrow `&self.nodes[idx]` & `&self.leaves[start..end]` in `FlatRTree::search_node`. |
| **Wave 33** | `ferrite-entity` | Extended `MobKind::meta()` `OnceLock` table to `follow_range`, `attack_damage`, `jump_strength`; single `store.dense(key)` lookup in `mob::is_mob`; `#[inline]` on `EntityStore` hot accessors + zero-alloc `query_any`; zero-clone `SulfurCube`, `Strider` single `block_state` + `block_props`, `flee_ground` `OnceLock` LUT, stack `[Uuid; 10]` caravan checks, `killer_bunny` guard. |
| **Wave 34** | `ferrite-server` | `Outbound::SharedFramedBytes` + `.clear()` keeping `WorkerScratch::framed_buf` & `SINGLE_BATCH.per_viewer_framed` capacities warm; `RemoveEntities` encoded via `shared_encoder`; skip `positions.lock()` on rotation-only `Player::update`. |
| **Wave 35** | `ferrite-worldgen` | Hoisted `cell_dens`/`cell_sec`/`cell_nodes` (20 KiB/cell) out of `fill_base_terrain` cell loop; dense `Box<[Option<(f32, bool)>]>` for `TemperatureModel::biomes`; hoisted `is_x86_feature_detected!("avx2")` in `PerlinNoise::get_value_2d_4x`. |
| **Wave 36** | `ferrite-server` | Folded global `min`/`max`/`first_world` into `GlobalRegion::tick` cell loop (`O(cells)`); `self.source.as_ref()` avoiding `Arc` refcount bump in `chunks_tick`. |
| **Wave 37** | `ferrite-worldgen` | `FloatBlendedColCache` (`stack_avx2_with_xz`) caching `(x, z)` octave prep across all 49 `y` samples per column; reused `min_exact` in `chunk_gen.rs`. |
| **Wave 38** | `ferrite-entity` | Added `pos_at`/`vel_at`/`bbox_at`/`flags_at`/`data_at` on `EntityStore`; single `store.dense(key)` resolution at the top of `tick_full_with_scratch`. |
| **Wave 39** | `ferrite-server` | Single `ctx.positions.lock()` in `Region::track_entities`; `dirty_targets` `O(dirty)` fast path for static observers in `GlobalRegion::run_tracking_chunk` when `<= 32` targets moved. |

## Measured `v1.2.10` Results

| Workload | `v1.2.9` | **`v1.2.10`** | Delta |
|---|---:|---:|---:|
| 800 bots · fixture · view 10 (`fix800v10b`) | `10.738 / 19.836 ms` | **`9.028 / 19.542 ms`** | **-15.9% avg** (`0` ticks > 50 ms) |
| 1,000 bots · fixture · view 2 (`fix1000v2`) | `4.738 ms` (`1,304 MiB`) | **`4.703 ms` (`1,240.1 MiB`)** | **-4.9% peak RSS** (`0` ticks > 50 ms) |
| 100 bots · superflat (`sf100`) | `0.345 ms` (`134.7 MiB`) | **`0.364 ms` (`133.1 MiB`)** | **-1.2% peak RSS** |
| Terrain + surface (`terrain_bench`, 64 ch) | `4.04 ms/chunk` | **`3.89 ms/chunk`** | **-3.7%** (`7f1092f91dd440a0`) |
| Overworld worldgen, 1 / 12 threads | `28.0 / 169.1 cps` | **`28.3 / 169.2 cps`** (11T `169.8`) | Bit-exact vanilla parity |
| Nether worldgen, 12 threads | `293.2 cps` | **`297.7 cps`** | **+1.5%** |
| End worldgen, 12 threads | `2,762.9 cps` | **`3,019.8 cps`** (`0.331 ms/ch`) | **+9.3%** |
