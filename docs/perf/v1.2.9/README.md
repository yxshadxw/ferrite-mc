# Ferrite v1.2.9 (MC 26.3 / Proto 777) — Release Benchmark Report

Measured on the 1.2.9 tree (Waves 26–31, 2026-12-14) on the shared 12-vCPU
`Intel(R) Xeon(R) Platinum 8358 CPU @ 2.60GHz`, 62 GiB RAM, Linux, Rust,
Edition 2024, `--release` (`lto = "fat"`, `codegen-units = 1`, `mimalloc`).

This release benchmark covers Waves 26–31 across entity store/AI/tracker, server tick caches,
networking/compression/NBT/item components, world/light/anvil, bit-exact worldgen pooling,
and command/loot/selector hot paths. It reruns the full 13-scenario bot matrix, Overworld/Nether/End
worldgen scaling, and the bit-exact terrain hash check (`7f1092f91dd440a0`). Storage, SLP,
pre-generation, and fan-out microbenchmarks are carried from 1.2.2 in [`metrics.json`](metrics.json).
Raw logs are in [`raw/full/`](raw/full/).

![Ferrite v1.2.9 full matrix](latency-tail.png)

> **Shared-host caveat.** Sampled 1-minute load at each scenario start ranged from `1.02` to `5.49`.
> Bot clients run in the same process as the server, so CPU, RSS, and timer lateness include them.
> Every row is a single run except `800/view 10` (two samples: `fix800v10` and `fix800v10b`).

## What changed in Waves 26–31 (`v1.2.5 → v1.2.9`)

| Wave | Area | Key optimizations |
|---|---|---|
| **Wave 26** | `ferrite-entity` | Zero-alloc reverse `take_crossing` / `take_crossing_outside` / `sweep_removed`; borrowed `check_despawn` (avoiding >1.6 KiB `MobState` copy); non-bow skeleton brightness skip; direct `data_slice()[dense]` in physics; single-probe `try_relax` in pathfinder; reusable `VisibilityCache` scratch buffers. |
| **Wave 27** | `ferrite-server` | `TickBlockEntityCache` extended to `creaking_hearts` & `sculk_blocks`; `FxSet` for `GlobalRegion.hidden` / `TickInput.hidden`; `OnceLock` hopper entity type ID; `block_props::get(id).is_air` in fluid tick. |
| **Wave 28** | Net / Protocol / NBT / Item | Per-level `[Option<Compressor>; 13]` cache in `ferrite-protocol`; TLS `ARC_SCRATCH` in `encode_to_arc`; `256`-byte initial buffer + zero-copy uncompressed read in `ferrite-nbt`; 16-shard `shared_linger_notify` in `ferrite-net`; single-lookup `ComponentPatch::get_entry` in `ferrite-item`. |
| **Wave 29** | World / Light / Anvil | Single-lock `open_sky_light` & `highest_block_y` + relaxed `clock.load` in `anvil.rs`; SIMD `row_is_all_u16` air-slice skip in `compute_heightmaps_from_u16`; 256-entry palette hash LUT; early `relax` skip in `ferrite-light`. |
| **Wave 30** | `ferrite-worldgen` | TLS-pooled `Aquifer` caches (`status_cache`, `location_cache`) and `JitterMemo::data`; guarded bedrock `GradientRandom::new`; bit-packed `CarvingMask` (`Vec<u64>`, 12 KiB vs 96 KiB + O(1) `is_empty()`). Terrain hash `7f1092f91dd440a0` preserved. |
| **Wave 31** | Command / Loot / Selectors | `OnceLock` `criteria_for_tick()` + zero-alloc `id_matches`; `ItemTags::clone` eliminating duplicate load in `LootTables::load`; zero-alloc `read_number` slice parse; `distance_squared` selector compare without `.sqrt()`. |

## Headline matrix (`v1.2.5 → v1.2.9`)

All **13 of 13 scenarios** improved on average tick time (`-9.4%` to `-29.3%`), and 12 of 13 improved `p99` tick time (`-1.3%` to `-36.4%`):

| Scenario | `v1.2.5` avg / `p99` (ms) | **`v1.2.9` avg / `p99`** | Delta avg / p99 | Peak RSS (`v1.2.9`) |
|---|---:|---:|---:|---:|
| 800 bots · fixture · view 10 | `12.545 / 24.16` | **`10.738 / 19.836`** | **-14.4% / -17.9%** | `1,352.8 MiB` |
| 1,000 bots · fixture · view 2 | `5.876 / 14.74` | **`4.738 / 10.264`** | **-19.4% / -30.4%** | `1,304.1 MiB` |
| 800 bots · fixture · view 6 | `8.209 / 19.75` | **`6.759 / 14.954`** | **-17.7% / -24.3%** | `1,240.9 MiB` |
| 400 bots · fixture · view 10 | `9.743 / 19.96` | **`8.275 / 16.993`** | **-15.1% / -14.9%** | `670.8 MiB` |
| 400 bots · fixture · view 6 | `5.756 / 16.26` | **`4.857 / 14.692`** | **-15.6% / -9.7%** | `571.1 MiB` |
| 200 bots · fixture · view 16 | `7.690 / 14.08` | **`6.654 / 11.400`** | **-13.5% / -19.0%** | `480.5 MiB` |
| 400 bots · forceload ×10 | `5.960 / 14.80` | **`4.988 / 14.427`** | **-16.3% / -2.5%** | `592.3 MiB` |
| 800 bots · standing still | `5.615 / 23.42` | **`5.085 / 17.499`** | **-9.4% / -25.3%** | `680.9 MiB` |
| 400 bots · 1 ms join storm | `2.700 / 10.76` | **`2.371 / 10.336`** | **-12.2% / -3.9%** | `424.4 MiB` |
| 400 bots · fixture · view 2 | `2.848 / 12.16` | **`2.324 / 11.995`** | **-18.4% / -1.3%** | `403.3 MiB` |
| 100 bots · fixture · view 2 | `1.005 / 2.44` | **`0.899 / 2.252`** | **-10.5% / -7.7%** | `172.1 MiB` |
| 400 bots · superflat | `1.659 / 8.79` | **`1.173 / 9.986`** | **-29.3% / +13.6%** | `297.9 MiB` |
| 100 bots · superflat | `0.461 / 0.85` | **`0.345 / 0.539`** | **-25.2% / -36.4%** | `134.7 MiB` |

## Worldgen (`v1.2.5 → v1.2.9`)

| Workload | `v1.2.5` | **`v1.2.9`** | Delta |
|---|---:|---:|---:|
| Overworld, 1 thread (256 ch × 5) | `25.6 cps` | **`28.0 cps`** | **+9.4%** |
| Overworld, 12 threads (256 ch × 5) | `138.9 cps` | **`169.1 cps`** | **+21.7%** (6.05× scaling) |
| Nether, 12 threads (128 ch × 3) | `244.0 cps` | **`293.2 cps`** | **+20.2%** |
| End, 12 threads (128 ch × 3) | `1,668.9 cps` | **`2,762.9 cps`** | **+65.5%** |
| Terrain + surface (`terrain_bench`, 64 ch) | `4.07 ms/chunk` | **`4.04 ms/chunk`** | Bit-exact hash `7f1092f91dd440a0` |
