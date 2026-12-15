# Ferrite v1.2.12 (MC 26.3 / Proto 777) — Waves 42–45 Report

Measured on the 1.2.12 tree (Waves 42–45, 2026-12-15) on the shared 12-vCPU
`Intel(R) Xeon(R) Platinum 8358 CPU @ 2.60GHz`, 62 GiB RAM, Linux, Rust,
Edition 2024, `--release` (`lto = "fat"`, `codegen-units = 1`, `mimalloc`).

![Ferrite v1.2.9 13-scenario baseline](https://raw.githubusercontent.com/yxshadxw/ferrite-mc/v1.2.9/docs/perf/v1.2.9/latency-tail.png)

## What changed in Waves 42–45 (`v1.2.10 → v1.2.12`)

| Wave | Area | Key optimizations |
|---|---|---|
| **Wave 41** | `ferrite-worldgen` | Thread-local pooled `Ctx` `noise_2d`/`noise_3d`; 16-wide batched `surface_noise`; `RangeChoice` `compute_batch_xz` batching. |
| **Wave 42** | `ferrite-entity` | Swapped `track_slice_with` pairing loops (`for pkt` outer, `while sm` inner) so `track_framed_cached`'s `last_key` hits 100% across multi-packet spawns; reused `main_buf` when merging worker framed buffers; guarded `take_dirty_wire_slots()` with `is_dirty()`; early `break` in `physics::fluid_height` after highest fluid cell. |
| **Wave 43** | `ferrite-region` | Added `queued_immediate: bool` on `Region<D>` to prevent duplicate `RegionId` pushes into `immediate_ready`; moved `period_nanos.load` + `SchedulerConfig` below `if deadline > now`. |
| **Wave 44** | `ferrite-protocol` & `ferrite-net` | Pure-ASCII fast path in `encode_mutf8_str`, zero-alloc `Translatable::encode` & `NetworkText::encode`; skipped `spawn_blocking` offload in `QueuedBody::work_bytes` when `!encrypted && uncompressed`. |
| **Wave 45** | `ferrite-fluid` & `Cargo.toml` | Single `self.pending.entry(pos)` lookup in `FluidTicks::run_until`; added `debug = "line-tables-only"` (`[profile.dev]`) and `debug = 0` (`[profile.dev.package."*"]`) for faster dev linking & smaller `target/debug`. |

## Measured `v1.2.12` Results

| Workload | `v1.2.10` | **`v1.2.12`** | Delta |
|---|---:|---:|---:|
| 800 bots · fixture · view 10 (`fix800v10b`) | `9.028 / 19.542 ms` (`151` threads) | **`10.033 / 19.481 ms`** (`99` threads, load `7.22`) | **-34.4% threads**, `0` ticks > 50 ms |
| 1,000 bots · fixture · view 2 (`fix1000v2`) | `4.703 ms` (`1,240.1 MiB`, `201` threads) | **`4.642 ms` (`1,055.4 MiB`, `104` threads)** | **-14.9% peak RSS**, **-48.3% threads** |
| 100 bots · superflat (`sf100`) | `0.364 ms` (`133.1 MiB`) | **`0.420 ms` (`128.4 MiB`)** | **-3.5% peak RSS** |
