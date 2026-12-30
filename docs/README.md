<div align="center">

<img src="assets/ferrite-hero.svg" width="100%" alt="Ferrite — a Minecraft Java 26.3 server written in Rust">

<p>
  <a href="release-notes-v1.3.1.md"><b>v1.3.1 release notes</b></a> ·
  <a href="release-notes-v1.3.0.md"><b>v1.3.0 release notes</b></a> ·
  <a href="perf/v1.3.0/README.md"><b>v1.3.0 performance report</b></a> ·
  <a href="release-notes-v1.2.23.md"><b>v1.2.23 release notes</b></a> ·
  <a href="perf/v1.2.23/README.md"><b>v1.2.23 perf note</b></a> ·
  <a href="release-notes-v1.2.22.md"><b>v1.2.22 release notes</b></a> ·
  <a href="release-notes-v1.2.21.md"><b>v1.2.21 release notes</b></a> ·
  <a href="release-notes-v1.2.20.md"><b>v1.2.20 release notes</b></a> ·
  <a href="release-notes-v1.2.19.md"><b>v1.2.19 release notes</b></a> ·
  <a href="perf/v1.2.22/README.md"><b>v1.2.22 performance report</b></a> ·
  <a href="release-notes-v1.2.18.md"><b>v1.2.18 release notes</b></a> ·
  <a href="perf/v1.2.18/README.md"><b>v1.2.18 perf note</b></a> ·
  <a href="release-notes-v1.2.17.md"><b>v1.2.17 release notes</b></a> ·
  <a href="perf/v1.2.17/README.md"><b>v1.2.17 perf note</b></a> ·
  <a href="release-notes-v1.2.16.md"><b>v1.2.16 release notes</b></a> ·
  <a href="perf/v1.2.16/README.md"><b>v1.2.16 perf note</b></a> ·
  <a href="release-notes-v1.2.15.md"><b>v1.2.15 release notes</b></a> ·
  <a href="perf/v1.2.15/README.md"><b>v1.2.15 perf note</b></a> ·
  <a href="perf/v1.2.14/README.md"><b>v1.2.14 benchmark report</b></a> ·
  <a href="BACKLOG.md">Open work queue</a> ·
  <a href="../README.md">README (EN)</a> ·
  <a href="../README.ko.md">README (KO)</a> ·
  <a href="COMMANDS-STATUS.md">Command parity</a>
</p>

</div>

# Documentation map

Current as of **2026-12-30 (`v1.3.1`)**.

Start with the [v1.3.1 release notes](release-notes-v1.3.1.md), the [v1.3.0 release notes](release-notes-v1.3.0.md) and its [performance report](perf/v1.3.0/README.md). The older entries below describe their own releases.

Earlier reports are archives;
use the tables below to find the document for a task. The only open work queue is
[`BACKLOG.md`](BACKLOG.md).

## Architecture at a glance

<img src="assets/ferrite-architecture.svg" width="100%" alt="Architecture: clients connect to ferrite-net, ferrite-server schedules Region A, B and C in parallel, simulation crates run inside each region, and storage writes .fworld v4 or Anvil alongside vanilla 26.3 data">

| Layer | Crates | Role |
|---|---|---|
| Network | `ferrite-net`, `ferrite-protocol` | tokio connections, AES/CFB8, framing, protocol-777 packets, `SharedFrame` fan-out |
| Scheduling | `ferrite-region` | Folia-style regionizer and per-region tick loops |
| Gameplay | `ferrite-server` | world loop, entities, redstone, fluids, commands, Tauri desktop UI |
| World | `ferrite-world`, `ferrite-nbt`, `ferrite-data` | chunks, paletted storage, lighting, `.fworld` / Anvil IO, vanilla tables |
| Runtime support | `ferrite-entity`, `ferrite-inventory`, `ferrite-command`, `ferrite-text`, … | entity store, inventories, command tree, text components |

## Start here

| Document | What it covers |
|---|---|
| [`perf/v1.2.17/README.md`](perf/v1.2.17/README.md) | **v1.2.17 full report (2026-12-20).** 13-scenario bot matrix (800/view 10: 7.83 ms avg / 14.50 ms p99, 870.5 MiB peak RSS; 1,000/view 2: 4.46 ms / 9.54 ms / 861 MiB; join p99 18.2 ms and 19.0 ms), worldgen 1–12T & dimensions (101.3 → 614.0 cps; Nether 890.3, End 4,030.0), terrain 1.46 ms/ch median (5 runs), same-host external comparison vs Paper/Folia/Purpur/Leaf at 100/400 bots, charts, raw logs and `metrics.json`. |
| [`perf/v1.2.16/README.md`](perf/v1.2.16/README.md) | v1.2.16 full report (archive, 2026-12-20): 13-scenario bot matrix (800/view 10: 7.68 ms / 13.60 ms, 903 MiB; 1,000/view 2: 4.20 ms / 903 MiB), worldgen 100.7 → 617.6 cps, terrain 1.48 ms/ch, external comparison. |
| [`perf/v1.2.15/README.md`](perf/v1.2.15/README.md) | v1.2.15 focused perf note (archive, 2026-12-19). |
| [`perf/v1.2.14/README.md`](perf/v1.2.14/README.md) | Previous full matrix (2026-12-18), archived baseline with its own 13-scenario table, worldgen scaling and comparison sections. |
| [`perf/v1.2.13/README.md`](perf/v1.2.13/README.md) | v1.2.13 baseline that v1.2.14 compares against. |
| [`../README.md`](../README.md) · [`../README.ko.md`](../README.ko.md) | Project overview: key results, quick start, highlights, architecture, vanilla parity, crate map. |
| [`BACKLOG.md`](BACKLOG.md) | The single open work queue, including optimization candidates. |
| [`COMMANDS-STATUS.md`](COMMANDS-STATUS.md) | Command-tree parity and remaining command blockers. |
| [`mechanics-oracle.md`](mechanics-oracle.md) | Redstone and physics compared with the official server: how, results, known differences. |
| [`manual-checklist.md`](manual-checklist.md) | Checks that need a real Minecraft 26.3 client. |

## Release notes

Only some releases have standalone notes. For `v1.2.6`–`v1.2.13` there are no separate
notes; use [`perf/`](perf/README.md), the release page, and `git log`. `v1.2.20`, `v1.2.19`, `v1.2.18`, `v1.2.17`, `v1.2.16`, `v1.2.15` and `v1.2.14` have standalone
notes in [`release-notes-v1.2.20.md`](release-notes-v1.2.20.md), [`release-notes-v1.2.19.md`](release-notes-v1.2.19.md), [`release-notes-v1.2.18.md`](release-notes-v1.2.18.md), [`release-notes-v1.2.17.md`](release-notes-v1.2.17.md), [`release-notes-v1.2.16.md`](release-notes-v1.2.16.md), [`release-notes-v1.2.15.md`](release-notes-v1.2.15.md) and [`release-notes-v1.2.14.md`](release-notes-v1.2.14.md).

| Release | Notes |
|---|---|
| [v1.2.20](release-notes-v1.2.20.md) | **Latest standalone release notes.** Vanilla-accurate worldgen blocks, fence/pane/wall and glass fixes, forceload with nobody online, once-per-tick redstone wire networks, lazy chunk-packet encoding and once-per-chunk Nether/End terrain; fresh full release-LTO matrix, worldgen scaling, terrain runs and same-host comparison. |
| [v1.2.19](release-notes-v1.2.19.md) | Standalone release notes. Tick-path optimizations: packed random-tick action tables, lazy viewer-bitset scans and whole-word tracker fan-out, player-effect idle fast paths; fresh full release-LTO 13-scenario matrix, worldgen scaling, terrain runs and same-host comparison, plus full workspace verification. |
| [v1.2.18](release-notes-v1.2.18.md) | Focused tick-path optimizations: player roster scans, spawn/census, traversal, tracking range and recipe tables; short release-LTO A/B measurements and full workspace verification. |
| [v1.2.17](release-notes-v1.2.17.md) | Crafting result and inventory sync fixes, fish air-tick fix, separate frozen `WORLD_SURFACE_WG` heightmaps, feature-terrain cache fix, locator source-frame cache, fresh release-LTO benchmarks and verification. |
| [v1.2.16](release-notes-v1.2.16.md) | Dense feature tiles, fused ore-vein tables, memoized density bounds/structure starts, batched climate/noise lookups, tick/entity/fluid tightening, release-LTO worldgen benchmarks and verification. |
| [v1.2.15](release-notes-v1.2.15.md) | CI zombie XP test fix, tick-path and worldgen micro-optimizations, release-dev measurements and verification. |
| [v1.2.14](release-notes-v1.2.14.md) | Waves 47–59: 800-bot tick/RSS cuts, worldgen ~2×, detailed benchmarks and comparison with Bukkit-family servers. |
| [v1.2.5](release-notes-v1.2.5.md) | Earlier standalone release notes. |
| [v1.2.4](release-notes-v1.2.4.md) | Batched fluid/gravity writes, viewer-major entity tracker, new outbound queue, waypoint pre-encoding, streaming chunk save, faster light engine and worldgen ore shortcuts; parity and RCON/console fixes. |
| [v1.2.3](release-notes-v1.2.3.md) | Region gamerule snapshots, scheduler timer leader, Fx mailboxes, 32-shard Anvil cache, plugin inbound fast path, reused configure timers, full 13-scenario rerun. |
| [v1.2.2](release-notes-v1.2.2.md) | `.fworld` v4 zstd storage, direct-to-disk pregen, worldgen hash/Arc/biome pass, zero-copy broadcast. |
| [v1.2.1](release-notes-v1.2.1.md) · [v1.2.0](release-notes-v1.2.0.md) | Earlier 1.2.x notes. |
| [v1.1.4](release-notes-v1.1.4.md) | Chunk-prefetch cap fast path, accepted-work watermark, next-tick retry, full rerun. |
| [v1.1.3](release-notes-v1.1.3.md) | Entity-tracking and publish-path tightening, redstone/fluid/inhabited hot-path cuts, app reload recovery. |
| [v1.1.2](release-notes-v1.1.2.md) | Plugin hot-swap/config/icon panel, live players and inventory edits, persistent pre-generation, full `ferrite.toml` controls. |
| [v1.1.1](release-notes-v1.1.1.md) | Portable path fixes, automatic vanilla setup, flat archives, bench progress/stop, integrity checks, dashboard. |
| [v1.1.0](release-notes-v1.1.0.md) | Granular bench items, world presets, upload/ranking, landing site, hub, release matrix. |
| [v1.1](release-notes-v1.1.md) · [v1.0.9](release-notes-v1.0.9.md) · [v1.0](release-notes-v1.0.md) | Historical notes: warm join, pipelined status replies, first packages. |
| [v0.5.0](release-notes-v0.5.0.md) · [v0.2.1](release-notes-v0.2.1.md) · [v0.1.6](release-notes-v0.1.6.md) | Pre-release notes: worldgen parity, simulation distance, plugins, first packages. |

## Benchmarks & performance

| Document | What it covers |
|---|---|
| [`perf/v1.2.20/README.md`](perf/v1.2.20/README.md) | **Latest full report (2026-12-26).** 13-scenario bot matrix (800/view 10: 9.08 ms avg / 17.89 ms p99, 973.8 MiB peak RSS; 1,000/view 2: 4.71 ms / 9.95 ms / 829 MiB; join p99 9.3 ms and 7.5 ms), worldgen 1–12T & dimensions (182.0 → 1071.7 cps; Nether 2,886.4, End 27,636.1), terrain 1.637 ms/ch median (5 runs), same-host external comparison vs Paper/Folia/Purpur/Leaf at 100/400 bots, charts, raw logs and `metrics.json`. |
| [`perf/v1.2.19/README.md`](perf/v1.2.19/README.md) | v1.2.19 full report (archive, 2026-12-21). 13-scenario bot matrix (800/view 10: 7.32 ms avg / 11.73 ms p99, 867.7 MiB peak RSS; 1,000/view 2: 4.33 ms / 8.92 ms / 885 MiB; join p99 9.6 ms and 7.2 ms), worldgen 1–12T & dimensions (99.9 → 611.7 cps; Nether 872.5, End 3,920.2), terrain 1.470 ms/ch median (5 runs), same-host external comparison vs Paper/Folia/Purpur/Leaf at 100/400 bots, charts, raw logs and `metrics.json`. |
| [`perf/v1.2.18/README.md`](perf/v1.2.18/README.md) | v1.2.18 focused perf note (archive, 2026-12-21). Release-LTO 800-bot still/walk A/B vs v1.2.17. |
| [`perf/v1.2.17/README.md`](perf/v1.2.17/README.md) | Previous full report (archive, 2026-12-20). 13-scenario bot matrix, 1–12-thread worldgen & dimensions, terrain 5-run median, Paper/Folia/Purpur/Leaf same-host 100/400-bot comparison, charts, raw logs and `metrics.json`. |
| [`perf/v1.2.16/README.md`](perf/v1.2.16/README.md) | v1.2.16 full report (archive, 2026-12-20). |
| [`perf/v1.2.15/README.md`](perf/v1.2.15/README.md) | v1.2.15 focused-release perf note (archive). |
| [`perf/v1.2.14/README.md`](perf/v1.2.14/README.md) | Previous full matrix (archive, 2026-12-18). |
| [`perf/v1.2.13/README.md`](perf/v1.2.13/README.md) | Previous v1.2.13 matrix and post-release Wave 47 notes. |
| [`perf/v1.2.12/README.md`](perf/v1.2.12/README.md) · [`perf/v1.2.10/README.md`](perf/v1.2.10/README.md) · [`perf/v1.2.9/README.md`](perf/v1.2.9/README.md) · [`perf/v1.2.5/README.md`](perf/v1.2.5/README.md) | 1.2.5–1.2.12 reports. |
| [`perf/v1.2.4/README.md`](perf/v1.2.4/README.md) | 1.2.4 rerun with worldgen scaling and terrain hash; storage, SLP and pregen carried over. |
| [`perf/v1.2.3/README.md`](perf/v1.2.3/README.md) · [`perf/v1.2.2/README.md`](perf/v1.2.2/README.md) · [`perf/v1.2.1/README.md`](perf/v1.2.1/README.md) · [`perf/v1.2.0/README.md`](perf/v1.2.0/README.md) | 1.2.0–1.2.3 reports (matrix, worldgen, pregen, storage, SLP; archives). |
| [`perf/v1.1.4/README.md`](perf/v1.1.4/README.md) · [`perf/v1.1.3/README.md`](perf/v1.1.3/README.md) | 1.1.3–1.1.4 archive reports with raw logs and charts. |
| [`perf/v1.1.2/README.md`](perf/v1.1.2/README.md) · [`perf/v1.1.1/README.md`](perf/v1.1.1/README.md) · [`perf/v1.1.0/README.md`](perf/v1.1.0/README.md) | Earlier 1.1.x matrices. |
| [`perf/v1.0.9/README.md`](perf/v1.0.9/README.md) · [`perf/v1.0.9-extreme/README.md`](perf/v1.0.9-extreme/README.md) | v1.0.9 full rerun and 100–1,000-bot extreme matrix. |
| [`perf/2026-12-07/README.md`](perf/2026-12-07/README.md) | Locator-bar sharding A/B (400/800 bots against v1.0.9). |
| [`perf/2026-12-05/README.md`](perf/2026-12-05/README.md) · [`perf/2026-12-02/README.md`](perf/2026-12-02/README.md) · [`perf/2026-12-01/README.md`](perf/2026-12-01/README.md) | Dated reruns: bots, worldgen, storage, hot paths, status, criterion. |
| [`perf/2026-11-28/800-bots.md`](perf/2026-11-28/800-bots.md) | 800-bot regression repair and per-stage breakdown. |
| [`perf/README.md`](perf/README.md) | Performance baseline and measurement history. |

## Handoffs & audit notes

| Document | What it covers |
|---|---|
| [`handoff/2026-12-03-remaining-work.md`](handoff/2026-12-03-remaining-work.md) | Open items after 2026-12-03: worldgen oracle gaps, mob/villager approximations, protocol, plugins, perf candidates. |
| [`handoff/2026-12-01-worldgen-complete.md`](handoff/2026-12-01-worldgen-complete.md) | Worldgen oracle parity: Overworld, Nether, End and 52 structures. |
| [`handoff/2026-11-29-current-state.md`](handoff/2026-11-29-current-state.md) | 800-bot baseline, mimalloc and PGO measurements. |
| [`end-dimension.md`](end-dimension.md) · [`world-interaction-audit.md`](world-interaction-audit.md) · [`pistons.md`](pistons.md) · [`worldgen-host.md`](worldgen-host.md) | Gameplay and world audits: End fight, fluids/gravity/crops, pistons, Java worldgen host. |

## Operations

| Document | What it covers |
|---|---|
| [`CONFIG.md`](CONFIG.md) · [`CONFIG-PAPER.md`](CONFIG-PAPER.md) | Server configuration and Paper-compatible settings. |
| [`windows-console.md`](windows-console.md) | Tauri 2 console and Windows GUI. |
| [`manual-checklist.md`](manual-checklist.md) | Checks that require a real Minecraft 26.3 client. |

## Historical notes

These record earlier branches or one-off sessions and are **not** the current work queue.
Check the source and [`BACKLOG.md`](BACKLOG.md) before acting on them.

- [`claude-lanes-2026-11-14.md`](claude-lanes-2026-11-14.md) — historical two-lane split; its plugin API lane was removed on 2026-11-18.
- [`coordinator/`](coordinator/) — coordinator remaining-work, cleanup and four-lane snapshots.
- [`handoff/`](handoff/) — older per-lane briefs and status notes (except the 2026-11-29 handover above).
- [`perf/2026-12-01/README.md`](perf/2026-12-01/README.md) — five-way comparison and 1.0.0 join/SLP measurements not repeated by the 2026-12-02 rerun.
- [`OPTIMIZATIONS.md`](OPTIMIZATIONS.md) · [`NET-WRITER-OFFLOAD.md`](NET-WRITER-OFFLOAD.md) — optimization surveys kept for provenance; current notes live in the release notes.

## Conventions

- Do not add a new "remaining work" list outside `BACKLOG.md`; link to it instead.
- Mark a handoff or coordinator note historical when a later lane supersedes it.
- Keep real-client-only checks in `manual-checklist.md` and label automated test results separately.
