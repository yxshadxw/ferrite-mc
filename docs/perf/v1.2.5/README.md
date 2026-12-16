# Ferrite v1.2.5 (MC 26.3 / Proto 777) — Release Benchmark Report

Measured on the 1.2.5 tree (2026-12-14) on the shared 12-vCPU
`Intel(R) Xeon(R) Platinum 8358 CPU @ 2.60GHz`, 62 GiB RAM, Linux, Rust 1.100.0,
Edition 2024, `--release` (`lto = "fat"`, `codegen-units = 1`, `mimalloc`).

This is the release benchmark for **v1.2.5**, focused on deep tick-path optimization across
entity tracking, region scheduling, fluid/random/block-entity loops, networking, AVX2 worldgen
vectorization, and vanilla gameplay parity. It reruns the full 13-scenario bot matrix, the
Overworld/Nether/End worldgen scaling, and the bit-exact terrain hash check. Storage, SLP,
pre-generation, and fan-out microbenchmarks were not re-measured and are carried unchanged from
1.2.2 in [`metrics.json`](metrics.json). Raw logs are in [`raw/full/`](raw/full/).

![Ferrite v1.2.5 full matrix](latency-tail.png)

> **Shared-host caveat.** The host was not quiet. Sampled 1-minute load at each scenario start
> ranged from `5.41` to `10.70` (v1.2.4 ran at `4.43–9.92`). The bot clients run in the same
> process as the server, so CPU, RSS, and timer lateness include them. Every row is a single run
> except `800/view 10` (two samples).

## What changed in 1.2.5

| Area | Change | Measured here |
|---|---|---|
| Entity tracker | Dense bitset `seen_bits` (246× smaller), triangle-inequality `safe_margin` skip, `LoadedChunks` O(delta) visibility updates, pre-framed `track_framed_cached`, and eliminating redundant same-region `Signal::Transfer`. | `region-tick/track-entities` `4.789 → 2.287 ms/tick` (**-52.2%**). |
| Fluids & block updates | Flat `[u8; STATE_COUNT]` fluid/gravity/random-tick LUTs, 64-slot `ChunkReadCache`, zero-copy `SharedFramedBytes` fan-out, `OnceLock` chunk-load seam table, and `FxMap`/`FxSet` for `held_chunks`/`TickingChunks`. | `region-fluids/advance` `1.817 → 0.974 ms/tick` (**-46.4%**); `buttons-and-block-updates` `1.345 → 0.565 ms/tick` (**-58.0%**). |
| Region players & containers | In-place `players` tick loop (eliminating 800× per-tick remove/re-insert of 3 KiB `Player` structs) and `block_entity_rev`-cached `TickBlockEntityCache` for campfires, beehives, beacons, conduits, and mob spawners. | `region-tick/players` `1.725 → 1.231 ms/tick` (**-28.6%**); `containers` `0.251 → 0.162 ms/tick` (**-35.5%**). |
| Entities & finish | Precomputed `MobKind::meta()` table, `SpawnState` chunk-aggregated fast path, `target_grid` `look_at_within`, `take_crossing_outside`, and zero-alloc `EntityIndex::sync_store`. | `region-tick/entities` `3.697 → 3.053 ms/tick` (**-17.4%**); `finish` `0.601 → 0.326 ms/tick` (**-45.7%**). |
| Global tracking & net | Lock-free `AtomicUsize` outbound refcounts, `parking_lot::Mutex`, shared `LingerClock`, `SharedFramedExclude` dense-cluster fast path, SoA coordinates + cell-sorted `global.rs` tracking, and inline dense tracking. | `global-tick/entity-tracking` `3.037 → 2.886 ms/tick` (**-5.0%**); `100-bot join p50` `3.72 → 1.82 ms` (**-51.1%**). |
| Worldgen | Runtime-detected AVX2 8-wide octave `FloatPerlin` evaluation (`FloatBlended::stack_avx2` + `LegacyNetherNoise::get_avx2`) and AVX2 12-candidate `Aquifer` squared distances. | Terrain `4.27 → 4.07 ms/chunk` (**-4.7%**), bit-exact hash `7f1092f91dd440a0`; Overworld 12T `133.4 → 138.9 cps` (**+4.1%**). |

Details and vanilla parity fixes are in [`../../release-notes-v1.2.5.md`](../../release-notes-v1.2.5.md).

## Headline matrix (`v1.2.4 → v1.2.5`)

Every single one of the **13 scenarios** improved on average tick time, `p99` tick time, **and**
peak RSS simultaneously:

| Scenario | `v1.2.4` avg / `p99` (ms) | **`v1.2.5` avg / `p99`** | Delta avg / p99 | Peak RSS (`v1.2.4 → v1.2.5`) |
|---|---:|---:|---:|---:|
| 800 bots · fixture · view 10 | `19.722 / 36.25` | **`12.545 / 24.16`** | **-36.4% / -33.4%** | `1,320.5 → 1,252.6 MiB` |
| 1,000 bots · fixture · view 2 | `7.488 / 20.81` | **`5.876 / 14.74`** | **-21.5% / -29.2%** | `1,444.8 → 1,260.5 MiB` |
| 800 bots · fixture · view 6 | `12.609 / 27.50` | **`8.209 / 19.75`** | **-34.9% / -28.2%** | `1,400.9 → 1,347.6 MiB` |
| 400 bots · fixture · view 10 | `15.527 / 29.96` | **`9.743 / 19.96`** | **-37.3% / -33.4%** | `668.7 → 646.1 MiB` |
| 400 bots · fixture · view 6 | `8.476 / 17.89` | **`5.756 / 16.26`** | **-32.1% / -9.1%** | `640.3 → 557.0 MiB` |
| 200 bots · fixture · view 16 | `10.705 / 20.80` | **`7.693 / 14.08`** | **-28.1% / -32.3%** | `495.8 → 481.6 MiB` |
| 400 bots · 10 forceloaded chunks | `8.799 / 17.76` | **`5.956 / 14.80`** | **-32.3% / -16.7%** | `637.8 → 598.2 MiB` |
| 800 bots · standing still | `7.373 / 26.34` | **`5.615 / 23.42`** | **-23.8% / -11.1%** | `724.4 → 683.7 MiB` |
| 400 bots · 1 ms join storm | `3.643 / 14.61` | **`2.699 / 10.76`** | **-25.9% / -26.4%** | `481.3 → 425.6 MiB` |
| 400 bots · fixture · view 2 | `3.785 / 13.27` | **`2.849 / 12.16`** | **-24.7% / -8.4%** | `433.1 → 426.5 MiB` |
| 100 bots · fixture · view 2 | `1.401 / 4.20` | **`1.005 / 2.44`** | **-28.3% / -41.9%** | `185.9 → 177.8 MiB` |
| 400 bots · superflat | `1.982 / 10.05` | **`1.660 / 8.79`** | **-16.2% / -12.5%** | `305.9 → 296.0 MiB` |
| 100 bots · superflat | `0.531 / 0.85` | **`0.461 / 0.85`** | **-13.2% / -0.1%** | `135.9 → 132.4 MiB` |

![v1.2.5 vs v1.2.4](delta-v124.png)

## Tick-stage breakdown (`800 bots · view 10`)

Per region tick (`totalMs / calls`):

| Scope | `v1.2.4` ms/tick | **`v1.2.5` ms/tick** | Delta |
|---|---:|---:|---:|
| `region-tick/buttons-and-block-updates` | 1.345 | **0.565** | **-58.0%** |
| `region-tick/track-entities` | 4.789 | **2.287** | **-52.2%** |
| `region-fluids/advance` | 1.817 | **0.974** | **-46.4%** |
| `region-tick/finish` | 0.601 | **0.326** | **-45.7%** |
| `region-tick/containers` | 0.251 | **0.162** | **-35.5%** |
| `region-tick/players` | 1.725 | **1.231** | **-28.6%** |
| `region-tick/entities` | 3.697 | **3.053** | **-17.4%** |
| `global-tick/entity-tracking` | 3.037 | **2.886** | **-5.0%** |
| `region-tick/gravity-redstone` | 0.810 | **0.791** | **-2.3%** |

![Tick stages](bench-stages.png)

## Worldgen & terrain

| Benchmark | `v1.2.4` | **`v1.2.5`** | Notes |
|---|---:|---:|---|
| Terrain + surface (`terrain_bench`, 64 chunks) | `4.27 ms/chunk` | **`4.07 ms/chunk`** (-4.7%) | Bit-exact hash `7f1092f91dd440a0` |
| Overworld (12 threads, 256 chunks × 5) | `133.4 cps` | **`138.9 cps`** (+4.1%) | Peak `143.9 cps` at 10 threads |
| Nether (12 threads, 128 chunks × 3) | `223.8 cps` | **`224.8 cps`** | `4.45 ms/chunk` |
| End (12 threads, 128 chunks × 3) | `1,843.2 cps` | **`2,077.1 cps`** (+12.7%) | `0.48 ms/chunk` |

![Worldgen](bench-worldgen.png)

## Release trend & resources

![Version trend](bench-version-delta.png)
![Resources](bench-resources.png)
