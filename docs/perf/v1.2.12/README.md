# Ferrite v1.2.12 (MC 26.3 / Proto 777) — Release Benchmark Report

Measured on the 1.2.12 tree (Waves 42–45, 2026-12-15) on the shared 12-vCPU
`Intel(R) Xeon(R) Platinum 8358 CPU @ 2.60GHz`, 62 GiB RAM, Linux, Rust,
Edition 2024, `--release` (`lto = "fat"`, `codegen-units = 1`, `mimalloc`).

This report reruns the full 13-scenario bot matrix against the v1.2.9 baseline and the
Overworld/Nether/End worldgen scaling, and keeps the bit-exact terrain hash check
(`7f1092f91dd440a0`). Storage, SLP, pre-generation and fan-out microbenchmarks are carried
from 1.2.2 in [`metrics.json`](metrics.json). Raw logs are in [`raw/full/`](raw/full/).

![Ferrite v1.2.12 full matrix](latency-tail.png)

> **Shared-host caveat.** Sampled 1-minute load at each scenario start ranged from `0.52` to
> `4.79`. Bot clients run in the same process as the server, so CPU, RSS, and timer lateness
> include them. Every row is a single run except `800/view 10` (two samples: `fix800v10`
> and `fix800v10b`).

## What changed in Waves 41–45 (`v1.2.10 → v1.2.12`)

| Wave | Area | Key optimizations |
|---|---|---|
| **Wave 41** | `ferrite-worldgen` | Thread-local pooled `Ctx` `noise_2d`/`noise_3d`; 16-wide batched `surface_noise`; `RangeChoice` `compute_batch_xz` batching. |
| **Wave 42** | `ferrite-entity` | Swapped `track_slice_with` pairing loops (`for pkt` outer, `while sm` inner) so `track_framed_cached`'s `last_key` hits 100% across multi-packet spawns; reused `main_buf` when merging worker framed buffers; guarded `take_dirty_wire_slots()` with `is_dirty()`; early `break` in `physics::fluid_height` after highest fluid cell. |
| **Wave 43** | `ferrite-region` | Added `queued_immediate: bool` on `Region<D>` to prevent duplicate `RegionId` pushes into `immediate_ready`; moved `period_nanos.load` + `SchedulerConfig` below `if deadline > now`. |
| **Wave 44** | `ferrite-protocol` & `ferrite-net` | Pure-ASCII fast path in `encode_mutf8_str`, zero-alloc `Translatable::encode` & `NetworkText::encode`; skipped `spawn_blocking` offload in `QueuedBody::work_bytes` when `!encrypted && uncompressed`. |
| **Wave 45** | `ferrite-fluid` & `Cargo.toml` | Single `self.pending.entry(pos)` lookup in `FluidTicks::run_until`; added `debug = "line-tables-only"` (`[profile.dev]`) and `debug = 0` (`[profile.dev.package."*"]`) for faster dev linking & smaller `target/debug`. |

Waves 32–40 (the v1.2.10 changes) are documented in the
[v1.2.10 report](../v1.2.10/README.md).

## Headline matrix (`v1.2.9 → v1.2.12`)

All **13 of 13 scenarios** stayed under the tick budget with `0` ticks over `50 ms` or `100 ms`.
Process thread count fell `27–44%` in 10 of 13 scenarios, and peak RSS fell in 10 of 13:

| Scenario | `v1.2.9` avg / `p99` (ms) | **`v1.2.12` avg / `p99`** | Delta avg / p99 | Peak RSS (`v1.2.12`) | Threads |
|---|---:|---:|---:|---:|---:|
| 800 bots · fixture · view 10 | `10.74 / 19.84` | **`10.74 / 20.46`** | `-0.0% / +3.1%` | `1,520.5 MiB` | 172 → 97 |
| 400 bots · fixture · view 10 | `8.28 / 16.99` | **`8.21 / 17.58`** | `-0.7% / +3.5%` | `618.3 MiB` | 151 → 95 |
| 800 bots · fixture · view 6 | `6.76 / 14.95` | **`7.34 / 14.84`** | `+8.6% / -0.8%` | `1,154.3 MiB` | 139 → 100 |
| 200 bots · fixture · view 16 | `6.65 / 11.40` | **`6.87 / 11.98`** | `+3.2% / +5.1%` | `449.1 MiB` | 136 → 93 |
| 800 bots · standing still | `5.08 / 17.50` | **`5.25 / 18.34`** | `+3.3% / +4.8%` | `678.9 MiB` | 100 → 95 |
| 400 bots · fixture · view 6 | `4.86 / 14.69` | **`4.94 / 14.76`** | `+1.6% / +0.4%` | `517.3 MiB` | 153 → 90 |
| 400 bots · 10 forceloaded chunks | `4.99 / 14.43` | **`4.80 / 14.65`** | `-3.7% / +1.5%` | `511.6 MiB` | 148 → 96 |
| 1,000 bots · fixture · view 2 | `4.74 / 10.26` | **`4.47 / 10.44`** | `-5.7% / +1.7%` | `1,030.1 MiB` | 160 → 99 |
| 400 bots · 1 ms join storm | `2.37 / 10.34` | **`2.40 / 11.04`** | `+1.2% / +6.8%` | `373.7 MiB` | 145 → 106 |
| 400 bots · fixture · view 2 | `2.32 / 11.99` | **`2.39 / 5.46`** | `+2.9% / -54.5%` | `358.4 MiB` | 143 → 84 |
| 400 bots · superflat | `1.17 / 9.99` | **`1.02 / 1.61`** | `-13.0% / -83.9%` | `256.9 MiB` | 140 → 96 |
| 100 bots · fixture · view 2 | `0.90 / 2.25` | **`0.91 / 2.20`** | `+0.7% / -2.4%` | `174.4 MiB` | 107 → 96 |
| 100 bots · superflat | `0.34 / 0.54` | **`0.37 / 1.17`** | `+6.4% / +117.1%` | `135.3 MiB` | 96 → 97 |

- **800 bots · view 10:** two samples (`10.916 / 20.273 ms` and `10.737 / 20.458 ms`); the
  lower-average sample is shown. Threads fell `172 → 97` (`-44%`), with `0` ticks > `50 ms`.
  Peak RSS was `12%` higher than the v1.2.9 run.
- **1,000 bots · view 2:** average `4.47 ms` (`-5.7%`), peak RSS `1,030.1 MiB`
  (`-21.0%` vs v1.2.9 `1,304.1 MiB`, `-28.7%` vs v1.2.4 `1,444.8 MiB`), threads `160 → 99`.
- **Tick time is mostly flat within host drift:** average tick time fell in 5 of 13 scenarios
  and p99 in 4 of 13. The large superflat p99 moves (`-83.9%`, `+117.1%`) are single-run noise
  on a shared host, not a claimed regression or speedup. The 13/13 scenarios stayed at
  `0` ticks over `50 ms`.

## Worldgen (`v1.2.9 → v1.2.12`)

| Workload | `v1.2.9` | **`v1.2.12`** | Delta |
|---|---:|---:|---:|
| Overworld, 1 thread (256 ch × 5) | `28.0 cps` | **`28.3 cps`** | **+1.1%** |
| Overworld, 12 threads (256 ch × 5) | `169.1 cps` | **`169.2 cps`** (peak `169.8` at 11) | **+0.1%** (5.98× scaling) |
| Overworld, 12 threads (128 ch × 3) | `151.3 cps` | **`154.8 cps`** (`6.46 ms/ch`) | **+2.3%** |
| Nether, 12 threads (128 ch × 3) | `293.2 cps` | **`297.7 cps`** (`3.36 ms/ch`) | **+1.5%** |
| End, 12 threads (128 ch × 3) | `2,762.9 cps` | **`3,019.8 cps`** (`0.331 ms/ch`) | **+9.3%** |
| Terrain + surface (`terrain_bench`, 64 ch) | `4.04 ms/chunk` | **`3.89–3.92 ms/chunk`** | Bit-exact hash `7f1092f91dd440a0` |

The 1,000 chunks/s worldgen stretch goal was **not** reached; output remains bit-identical to
vanilla. Raw worldgen rows are in [`worldgen-1212-full.csv`](worldgen-1212-full.csv).

## Microbenchmarks (carried from 1.2.2, unchanged)

| Workload | Result |
|---|---:|
| `.fworld` FWRD zstd full save, 64 chunks | `45.68 ms` (`1.78 ms` incremental, `0.15 ms` cold load) |
| Anvil 4-region parallel (LZ4) | `35.59 ms` (`1.81×` vs serial Zlib) |
| SLP sequential / pipelined | `8,881.5 / 12,218.7 req/s` |
| Pre-generation 512 / 1,024 / 2,048 chunks | `118.2 / 106.7 / 113.8 ch/s` (`1.86× / 1.49× / 1.41×`) |
| 200-player chunk fan-out | `69.34 ms → 0.36 ms` (`195.2×`, SharedFrame) |
| Heightmaps / raycasts | `15.3 µs/chunk` / `41.0 ns/ray` |

## Charts and raw data

- [`latency-tail.png`](latency-tail.png) — avg and p99 tick time, v1.2.9 vs v1.2.12
- [`delta-v129.png`](delta-v129.png) — percent change per scenario
- [`bench-version-delta.png`](bench-version-delta.png) — tick-time trend across releases
- [`bench-stages.png`](bench-stages.png) — per-region-tick stage breakdown
- [`bench-worldgen.png`](bench-worldgen.png) — worldgen thread scaling and dimensions
- [`bench-join.png`](bench-join.png) / [`bench-resources.png`](bench-resources.png) — join time, RSS and CPU
- [`compare-join-memory.png`](compare-join-memory.png), [`compare-same-run.png`](compare-same-run.png),
  [`compare-mechanisms.png`](compare-mechanisms.png) — comparison and mechanism charts

Raw scenario logs: [`raw/full/`](raw/full/). Worldgen: [`worldgen-1212-full.csv`](worldgen-1212-full.csv).
Microbenchmark logs: [`slp-122.log`](slp-122.log), [`flush-122.log`](flush-122.log).
