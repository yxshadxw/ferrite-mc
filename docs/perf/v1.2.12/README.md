# Ferrite v1.2.12 (MC 26.3 / Proto 777) — Release Benchmark Report

Measured on the 1.2.12 tree (Waves 42–45, 2026-12-15) on the shared 12-vCPU
`Intel(R) Xeon(R) Platinum 8358 CPU @ 2.60GHz`, 62 GiB RAM, Linux, Rust,
Edition 2024, `--release` (`lto = "fat"`, `codegen-units = 1`, `mimalloc`).

This report reruns the full 13-scenario bot matrix against the v1.2.9 baseline and the
Overworld/Nether/End worldgen scaling, and keeps the bit-exact terrain hash check
(`7f1092f91dd440a0`). Storage, SLP, pre-generation and fan-out microbenchmarks are carried
from 1.2.2 in [`metrics.json`](metrics.json). Raw logs are in [`raw/full/reps/`](raw/full/reps/).

![Ferrite v1.2.12 full matrix](latency-tail.png)

> **Host and method.** The host was otherwise idle. The recorded 1-minute load at each run start
> ranged from `0.49` to `10.45` because the previous in-process bot run (up to ~7.5 cores) decays
> into the next 1-minute average; it is not external contention. Every scenario was run 3 times
> (800/view 10: 5 times). Each numeric metric is the per-metric median across those runs; stage
> breakdowns and the raw link come from the median-average run. Bot clients run in the same process
> as the server, so CPU, RSS, and timer lateness include them.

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
Peak RSS fell in 12 of 13 scenarios, and process thread count fell in all 13 by `3–42%`:

| Scenario | `v1.2.9` avg / `p99` (ms) | **`v1.2.12` avg / `p99`** | Delta avg / p99 | Peak RSS (`v1.2.12`) | Threads |
|---|---:|---:|---:|---:|---:|
| 800 bots · fixture · view 10 | `10.74 / 19.84` | **`10.64 / 19.58`** | `-0.9% / -1.3%` | `1,293.8 MiB` | 172 → 100 |
| 400 bots · fixture · view 10 | `8.28 / 16.99` | **`8.40 / 17.16`** | `+1.6% / +1.0%` | `606.2 MiB` | 151 → 95 |
| 200 bots · fixture · view 16 | `6.65 / 11.40` | **`6.77 / 11.92`** | `+1.7% / +4.5%` | `454.4 MiB` | 136 → 91 |
| 800 bots · fixture · view 6 | `6.76 / 14.95` | **`6.75 / 15.63`** | `-0.1% / +4.6%` | `1,121.5 MiB` | 139 → 106 |
| 800 bots · standing still | `5.08 / 17.50` | **`5.16 / 18.21`** | `+1.5% / +4.1%` | `681.8 MiB` | 100 → 95 |
| 400 bots · 10 forceloaded chunks | `4.99 / 14.43` | **`4.92 / 13.64`** | `-1.3% / -5.5%` | `524.1 MiB` | 148 → 94 |
| 400 bots · fixture · view 6 | `4.86 / 14.69` | **`4.84 / 15.30`** | `-0.4% / +4.1%` | `502.0 MiB` | 153 → 91 |
| 1,000 bots · fixture · view 2 | `4.74 / 10.26` | **`4.31 / 10.66`** | `-9.0% / +3.9%` | `1,047.7 MiB` | 160 → 93 |
| 400 bots · 1 ms join storm | `2.37 / 10.34` | **`2.36 / 9.92`** | `-0.5% / -4.0%` | `361.8 MiB` | 145 → 112 |
| 400 bots · fixture · view 2 | `2.32 / 11.99` | **`2.28 / 11.69`** | `-1.9% / -2.6%` | `368.8 MiB` | 143 → 83 |
| 400 bots · superflat | `1.17 / 9.99` | **`1.16 / 10.63`** | `-1.3% / +6.4%` | `265.9 MiB` | 140 → 97 |
| 100 bots · fixture · view 2 | `0.90 / 2.25` | **`0.93 / 2.33`** | `+3.1% / +3.5%` | `171.1 MiB` | 107 → 93 |
| 100 bots · superflat | `0.34 / 0.54` | **`0.35 / 0.51`** | `+0.3% / -5.9%` | `127.5 MiB` | 96 → 93 |

- **800 bots · view 10:** per-metric medians of 5 runs are `10.64 / 19.58 ms`, with peak RSS
  `1,293.8 MiB` (`-4.4%` vs v1.2.9 `1,352.8 MiB`) and `172 → 100` threads (`-42%`), `0` ticks
  over `50 ms`. Individual runs spread `8.73–11.00 ms` average, `19.10–25.67 ms` p99 and
  `1,271.7–1,810.5 MiB` peak RSS; this is the largest spread in the matrix, so treat sub-5% moves
  as noise.
- **1,000 bots · view 2:** median average `4.31 ms` (`-9.0%`), peak RSS `1,047.7 MiB`
  (`-19.7%` vs v1.2.9 `1,304.1 MiB`, `-27.5%` vs v1.2.4 `1,444.8 MiB`), threads `160 → 93`.
- **Tick time is mostly flat within host drift:** average tick time fell in 8 of 13 scenarios
  and p99 in 5 of 13; peak RSS fell in 12 of 13 (the remaining one is flat at `+0.1%`) and thread
  count fell by `3–42%` in all 13. The 13/13 scenarios stayed at `0` ticks over `50 ms`.

## Worldgen (`v1.2.9 → v1.2.12`)

| Workload | `v1.2.9` | **`v1.2.12`** | Delta |
|---|---:|---:|---:|
| Overworld, 1 thread (256 ch × 5) | `28.0 cps` | **`28.0 cps`** | `0.0%` |
| Overworld, 12 threads (256 ch × 5) | `169.1 cps` | **`170.1 cps`** (peak at 12) | **`+0.6%`** (6.07× scaling, 50.6% efficiency) |
| Overworld, 12 threads (128 ch × 3) | `151.3 cps` | **`152.7 cps`** (`6.55 ms/ch`) | **`+0.9%`** |
| Nether, 12 threads (128 ch × 3) | `293.2 cps` | **`300.3 cps`** (`3.33 ms/ch`) | **`+2.4%`** |
| End, 12 threads (128 ch × 3) | `2,762.9 cps` | **`2,795.6 cps`** (`0.358 ms/ch`) | **`+1.2%`** |
| Terrain + surface (`terrain_bench`, 64 ch) | `4.04 ms/chunk` | **`3.95–3.99 ms/chunk`** (3 runs) | Bit-exact hash `7f1092f91dd440a0` |

The 1,000 chunks/s worldgen stretch goal was **not** reached; output remains bit-identical to
vanilla. Raw worldgen rows are in [`worldgen-1212-full.csv`](worldgen-1212-full.csv).

> **Host topology note (checked 2026-12-16).** The 12 logical CPUs are 6 physical Xeon 8358
> cores with 2 SMT threads each (`/sys/devices/system/cpu/cpu*/topology/thread_siblings_list`
> pairs `0-1` … `10-11`). The 12-thread result of `6.07×` is therefore about `100%` of the
> physical-core scaling (`6` cores), not a `50.6%` parallel-efficiency shortfall. More threads
> cannot raise this number on this host; only single-thread speedups can.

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

Raw scenario logs: [`raw/full/reps/`](raw/full/reps/). Worldgen: [`worldgen-1212-full.csv`](worldgen-1212-full.csv).
Microbenchmark logs: [`slp-122.log`](slp-122.log), [`flush-122.log`](flush-122.log).
