# Ferrite 1.2.21

A memory fix release. Generated worlds, protocol (Minecraft Java 26.3, 777) and configuration are the same as 1.2.20.

## Lower server memory

- Cached overworld terrain no longer keeps the unused top of the full-height generation buffer.
- Freed memory is returned to the OS at once (mimalloc purge delay 0). Set `MIMALLOC_PURGE_DELAY` to override.

Server peak RSS, median of 3 runs on a shared 12-vCPU Xeon 8358, external server with a bot client:

| Bots | 1.2.19 | 1.2.20 | 1.2.21 |
|---:|---:|---:|---:|
| 100 | 457 MiB | 656 MiB | 524 MiB |
| 400 | 695 MiB | 877 MiB | 734 MiB |

At 800 bots, peak RSS, CPU and tick time show no difference from the delayed purge beyond run-to-run noise.

## Known issue

Join p50 at 400 bots is slower than in 1.2.19 (about 10-14 ms against 4 ms; p99 is better). Chunk generation uses every core and competes with logins. Fewer generation threads fix the latency but slow down exploration by 30-45%, so the thread count is unchanged.

The benchmark reports under `docs/perf/v1.2.20/` were measured with 1.2.20 and were not re-run for this release.
