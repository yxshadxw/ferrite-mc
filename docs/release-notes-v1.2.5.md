# Ferrite 1.2.5

> Across-the-board tick-path optimization, AVX2 worldgen vectorization, and vanilla gameplay
> parity. Every single one of the **13 benchmark scenarios** improved on average tick time,
> `p99` tick time, and peak RSS simultaneously: `800 bots · view 10` dropped from `19.72` to
> **`12.55 ms`** average (`-36.4%`, `p99` `36.25 → 24.16 ms`, `-33.4%`, and `-60.0%` cumulative
> since v1.2.3), while `1,000 bots · view 2` dropped to **`5.88 / 14.74 ms`** (`-21.5% / -29.2%`)
> with **184 MiB lower peak RSS**. Worldgen terrain generation is bit-identical
> (`7f1092f91dd440a0`) and faster (`4.27 → 4.07 ms/chunk`, Overworld 12T `133.4 → 138.9 cps`).

## What's New

### Performance

- **Entity tracker (`region-tick/track-entities`, -52.2%).**
  - Replaced per-entity `Vec<Pairing>` (~25 KiB/entity at 800 viewers) with a dense `seen_bits`
    bitset + shared `Arc<[ViewerKey]>` roster + `absent` list (~104 B/entity, 246× smaller).
  - Added mathematically exact triangle-inequality `safe_margin` pairing skip, O(delta)
    `LoadedChunks` incremental visibility updates, and pre-framed `track_framed_cached`.
  - Eliminated redundant `Signal::Transfer` / `Signal::EntityTransfer` round-trips when the
    destination chunk is already held by the same region.
- **Region players & containers (`players` -28.6%, `containers` -35.5%).**
  - Updated `Region::tick` to iterate `players` in place with deferred rare broadcasts instead of
    removing and re-inserting 800 × ~3 KiB `Player` structs every tick.
  - Added `AnvilChunkSource::block_entity_rev()` and `Region::TickBlockEntityCache` so campfires,
    beehives, beacons, conduits, and mob spawners skip held-chunk shard scans when unchanged.
  - Switched `held_chunks` and `TickingChunks` from SipHash to `FxMap`/`FxSet`.
- **Fluids, random ticks, gravity, and block updates (`buttons-and-block-updates` -58.0%, `fluids/advance` -46.4%).**
  - Precomputed flat `[u8; STATE_COUNT]` LUTs for fluid-holding checks, gravity/free checks, and
    random-tick dispatch.
  - Upgraded `ChunkReadCache` from 4 to 64 slots, replaced per-tick 512 KiB seam tables with
    `OnceLock`, and added zero-copy `SharedFramedBytes` per-chunk fan-out.
  - Specialized 9..=15-bit `PalettedContainer` lane read/write (eliminating runtime division on
    15-bit global palettes) and added a 2-instruction 4-bit fast path.
- **Entities & finish (`entities` -17.4%, `finish` -45.7%).**
  - Precomputed `MobKind::meta()` lookup table, chunk-aggregated `SpawnState` cap checks,
    `target_grid` `look_at_within` spatial queries, and zero-allocation `EntityIndex::sync_store`.
- **Global player tracking & networking (`100-bot join p50` `3.72 → 1.82 ms`, -51.1%).**
  - Lock-free `AtomicUsize` outbound sender refcounts, `parking_lot::Mutex` outbound queues, and
    a shared `LingerClock` replacing per-connection `tokio::time::Sleep::reset()`.
  - Added zero-copy `SharedFramedExclude` (`writev`) for dense-cluster moving observers, SoA
    coordinates + cell-sorted observer/target passes, and inline dense tracking.
  - Offloaded dirty-chunk re-encoding in `AnvilChunkSource::get_frames_batch` to background
    workers and named region worker threads `ferrite-region-{i}`.
- **Worldgen (`terrain_bench` `4.27 → 4.07 ms/chunk`, Overworld 12T `133.4 → 138.9 cps`, End 12T `2,077.1 cps`).**
  - Added runtime-detected AVX2 8-wide octave `FloatPerlin` evaluation (`FloatBlended::stack_avx2`
    and `LegacyNetherNoise::get_avx2`, IEEE-754 exact without FMA) and AVX2 12-candidate
    `Aquifer` squared-distance evaluation while keeping the terrain hash bit-identical
    (`7f1092f91dd440a0`).

### Vanilla Parity & Tests

- **Tamed wolf owner kill credit.** Tamed wolf bites (`ai.rs`) now credit the wolf's owner
  (`mob::credit`), matching vanilla `LivingEntity.hurtServer` for XP, `killed_by_player` loot,
  and advancements.
- **Explosion kill credit & damage source.** `tick_tnt_with_owners` preserves `PrimedTnt.owner`
  and `queued_explosions` preserves player-deflected fireball owners; explosion mob damage now
  records `minecraft:player_explosion` / `minecraft:explosion` damage sources.
- **Console `/setblock` golem & wither hook.** Non-strict `/setblock` and `/fill` placing a
  carved pumpkin, jack o' lantern, or wither skeleton skull now triggers vanilla golem/wither
  construction on the next region tick.
- **Item remainders.** Burning a lava bucket in a furnace now leaves an empty `minecraft:bucket`
  in the fuel slot, brewing with dragon's breath leaves `minecraft:glass_bottle` in the
  ingredient slot, and `craft_remainder` covers all vanilla bucket/stew/bottle remainders.
- **Regression tests.** Added unit tests for tamed wolf owner credit, TNT igniter owner
  preservation, furnace/brewing item remainders, and `/setblock` snow golem construction.

## Benchmark

Full report: [`docs/perf/v1.2.5/README.md`](perf/v1.2.5/README.md) — 13-scenario bot matrix,
tick stages, join/RSS/CPU, worldgen scaling, and terrain hash verification.

| Metric | v1.2.3 | v1.2.4 | **v1.2.5** | vs v1.2.4 |
|---|---:|---:|---:|---:|
| 800 bots · fixture · view 10 (avg / p99) | 31.38 / 57.20 ms | 19.72 / 36.25 ms | **12.55 / 24.16 ms** | **-36.4% / -33.4%** |
| 800 bots · fixture · view 6 (avg / p99) | 16.43 / 40.00 ms | 12.61 / 27.50 ms | **8.21 / 19.75 ms** | **-34.9% / -28.2%** |
| 1,000 bots · fixture · view 2 (avg / p99) | 10.06 / 28.68 ms | 7.49 / 20.81 ms | **5.88 / 14.74 ms** | **-21.5% / -29.2%** |
| 400 bots · superflat (avg / p99) | 1.81 / 10.49 ms | 1.98 / 10.05 ms | **1.66 / 8.79 ms** | **-16.2% / -12.5%** |
| 100 bots · superflat join p50 / peak RSS | 3.65 ms / 134.8 MiB | 3.72 ms / 135.9 MiB | **1.82 ms / 132.4 MiB** | **-51.1% / -2.6%** |
| Overworld worldgen · 12 threads | 104.7 cps | 133.4 cps | **138.9 cps** | **+4.1%** |
| Terrain only (`terrain_bench`) | 4.37 ms/chunk | 4.27 ms/chunk | **4.07 ms/chunk** | **-4.7%** (`7f1092f91dd440a0`) |
