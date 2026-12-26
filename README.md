<div align="center">

<img src="docs/assets/ferrite-hero.svg" width="100%" alt="Ferrite — a Minecraft Java 26.3 server written in Rust">

<p>
  <a href="https://github.com/yxshadxw/ferrite-mc/releases"><img src="https://img.shields.io/badge/release-v1.2.20-e11d48?style=flat-square" alt="v1.2.20"></a>
  <a href="https://www.rust-lang.org"><img src="https://img.shields.io/badge/Rust-Edition%202024-3f3f46?style=flat-square&logo=rust&logoColor=white" alt="Rust Edition 2024"></a>
  <a href="https://minecraft.net"><img src="https://img.shields.io/badge/Minecraft-26.3%20%C2%B7%20Proto%20777-3f3f46?style=flat-square" alt="Minecraft 26.3, protocol 777"></a>
  <a href="#workspace-28-crates"><img src="https://img.shields.io/badge/workspace-28%20crates-3f3f46?style=flat-square" alt="28 workspace crates"></a>
  <a href="crates/ferrite-server/ui"><img src="https://img.shields.io/badge/Windows-Tauri%202-3f3f46?style=flat-square" alt="Windows desktop app"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0--or--later-3f3f46?style=flat-square" alt="GPL-3.0-or-later"></a>
</p>

<p>
  <a href="#key-results">Key results</a> ·
  <a href="#quick-start--deployment">Quick Start</a> ·
  <a href="#highlights">Highlights</a> ·
  <a href="#performance">Performance</a> ·
  <a href="#why-ferrite-is-faster">Why faster</a> ·
  <a href="#the-windows-app">Windows App</a> ·
  <a href="#architecture">Architecture</a> ·
  <a href="#vanilla-parity">Vanilla Parity</a> ·
  <a href="#workspace-28-crates">Crates</a> ·
  <a href="docs/README.md">Docs</a> ·
  <a href="README.ko.md">한국어</a>
</p>

</div>

> [!NOTE]
> **Ferrite** is an unofficial **Minecraft Java 26.3 (protocol 777)** server written from scratch in Rust.
> It splits the world into independent regions that tick in parallel (Folia-style).
> Vanilla behavior is reproduced from data extracted out of the official 26.3 server jar.

## Key results

Every row below is a fresh **v1.2.20** measurement taken on 2026-12-26 on the shared 12-vCPU Xeon 8358. Bot rows are the release-LTO 13-scenario matrix (per-metric median of 2 runs; 3 for 800/view 10); worldgen and terrain rows are release-LTO runs on the same host. Lower is better except worldgen.

| Metric | **v1.2.20** | Notes |
|---|---:|---|
| 800 bots · view 10, average tick | **9.08 ms** | p99 **17.89 ms** · max 30.2 ms · peak RSS **973.8 MiB** · 81 threads |
| 800 bots · view 10, slow ticks | **0 ticks > 50 ms** | 0 > 100 ms across 601 median-run samples |
| 1,000 bots · view 2, average / peak RSS | **4.71 ms / 829 MiB** | p99 9.95 ms · max 16.4 ms |
| Worldgen, 1 / 12 threads (`worldgen_bench`, Overworld) | **182.0 / 1,071.7 cps** | 5.89× at 12 threads (49.1% efficiency) · Nether 2,886.4, End 27,636.1 cps at 12T |
| Terrain+surface (`terrain_bench`) | **1.64 ms/chunk** (median) | 5 runs 1.622–1.669 ms · hash `33a9ff429848d85d` |
| 100 bots · superflat join p50 (in-process harness) | **1.76 ms** | join p99 3.33 ms · 135.9 MiB peak RSS (server + bots) |
| External 100-bot join p50 / peak RSS | **2.76 ms / 676 MiB** | same host, normal world, view 8 (others: join p50/p99): Paper 2,278 / 2,456 ms · Folia 5,363 / 9,466 ms · Purpur 2,293 / 2,507 ms · Leaf 2,212 / 2,408 ms |
| External 400-bot join p50 | **10.81 ms** | Paper 11,498 / 21,389 ms · Folia DNF · Purpur 10,853 / 18,553 ms · Leaf 6,357 / 17,231 ms (400-bot results below) |

v1.2.20 (release LTO) follows v1.2.19 with vanilla-accurate worldgen blocks, fence/pane/wall and glass connection fixes, a once-per-tick redstone wire network, chunk packets encoded only when a viewer asks, and Nether/End terrain built once per chunk. The whole suite was re-run instead of carrying earlier numbers forward: the 13-scenario bot matrix (27 runs), 1–12-thread worldgen scaling with all three dimensions, five terrain+surface runs, and a same-host 100/400-bot external comparison against Paper 26.3, Folia 26.3, Purpur 26.3 and Leaf 26.3. The 800-bot/view-10 scenario averaged 9.08 ms (p99 17.89 ms, max 30.2 ms, 0 ticks over 50 ms) at 973.8 MiB peak RSS; 1,000 bots at view 2 averaged 4.71 ms (p99 9.95 ms, 829 MiB); 200 bots at view 16 averaged 4.58 ms (p99 8.25 ms, 455 MiB). Pure-Rust worldgen reaches 1,071.7 cps at 12 threads (5.89× over one thread); terrain+surface is 1.64 ms/chunk with hash `33a9ff429848d85d`, and the `worldgen_hash` md5 is `d6066ba9b363437855e3f96cc4832be3`. The worldgen output intentionally changed in this release (vanilla block parity), so the terrain and worldgen hashes differ from v1.2.19. The 800-bot/view-10 average is higher than in the v1.2.19 report (7.32 ms there) and terrain+surface is slower per chunk (1.47 ms there); the host load differed between the two sessions, so read release-to-release deltas with that caveat. The matrix ran on a shared host whose 1-minute load ranged from 0.5–5.39; values are medians of repeated runs.

Latest release notes: [v1.2.20 release notes](docs/release-notes-v1.2.20.md) · Full report: [v1.2.20 performance report](docs/perf/v1.2.20/README.md) · Raw data: [metrics.json](docs/perf/v1.2.20/metrics.json). Earlier reports are linked under Previous benchmarks; their numbers are not mixed into this page.

**Same-host comparison with Paper, Folia, Purpur and Leaf** (fresh 2026-12-26; clean worlds, view-distance 8, seed 0, same external bot client; details below):

| Metric | Ferrite | Paper 26.3 | Folia 26.3 | Purpur 26.3 | Leaf 26.3 |
|---|---:|---:|---:|---:|---:|
| 100 bots · join p50 (ms) | **2.76** | 2,278.31 | 5,363.13 | 2,293.43 | 2,211.59 |
| 100 bots · peak RSS (MiB) | **676** | 1,654 | 1,635 | 1,693 | 1,674 |
| 400 bots · join p50 (ms) | **10.81** | 11,498.08 | DNF | 10,852.96 | 6,356.52 |
| 400 bots · peak RSS (MiB) | **904** | 2,443 | DNF | 3,200 | 3,382 |

JVM servers ran `-Xms1G -Xmx4G`; Ferrite is the release LTO binary. CPU/RSS are per server process from `/proc` (bot clients run in a separate process). One run per load point on a shared host, not a tuned A/B; join time is defined by the harness (connect to play-ready), and Folia 400 did not finish the join phase. With 100 bots, p99 is the 99th of 100 samples (the second slowest bot), so it naturally sits near max; with 400 bots it is the 396th of 400. The full report lists p50/p90/p99/max.

---

## Quick Start & Deployment

```sh
source tools/env.sh                          # Linux / Git Bash  (PowerShell: . .\tools\env.ps1)
cargo run -p ferrite-fetch                   # first-build bootstrap: extract 26.3 data locally
cargo run --release -p ferrite-server -- fetch  # refresh vanilla data through the unified server CLI
cargo run --release -p ferrite-server -- --headless --storage fworld --lighting-pool
```

On first run, Ferrite creates `eula.txt` and exits. Read the
[Minecraft EULA](https://aka.ms/MinecraftEULA), set `eula=true`, and start again.

`fetch`, `convert`, and `plugin-convert` are subcommands of `ferrite-server`. The standalone
`ferrite-fetch` binary remains only as a first-build bootstrap: the server crate reads `vanilla/`
at compile time, so a fresh checkout must extract the data before `ferrite-server` can build.

**Prerequisites:** Rust stable (Edition 2024); Java 25 JDK (fresh source checkout: one-time extraction of vanilla 26.3 data into `vanilla/` before `ferrite-server` builds; release packages extract it automatically on first launch); WebView2 (Windows GUI only, not required for `--headless` or Linux).

**Docker:** the bundled [`Dockerfile`](Dockerfile) builds `ferrite-server` (including the `fetch`,
`convert`, and `plugin-convert` subcommands) into a minimal `debian:bookworm-slim` runtime exposing `:25565` (Minecraft), `:25575` (RCON), and `:9100`
(Prometheus `/metrics`). For bare-metal Linux, a hardened unit file is in [`deploy/ferrite.service`](deploy/ferrite.service).

```sh
docker build -t ferrite-mc .
docker run -d --name ferrite \
  -p 25565:25565 -p 25575:25575 -p 9100:9100 \
  -v ferrite-data:/data \
  ferrite-mc
```

<details>
<summary><b>Verification, PGO build and Windows from source</b></summary>

<br>

```sh
# Verification & PGO release build
cargo test --workspace --release
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
bash tools/pgo-release.sh                    # Windows: pwsh -File tools/pgo-release.ps1
```

```powershell
# From source on Windows (requires WebView2 for GUI; add --headless for plain console)
cargo run --release -p ferrite-server
cargo run --release -p ferrite-server -- --headless --storage fworld --lighting-pool
```

</details>

<details>
<summary><b>Key <code>ferrite.toml</code> options</b> — full reference in <a href="docs/CONFIG.md">docs/CONFIG.md</a></summary>

<br>

Copy [`ferrite.toml.example`](ferrite.toml.example) to `ferrite.toml` in your working directory (every key is optional):

| Key | Default | Description |
|---|---|---|
| `bind-address` | `"0.0.0.0:25565"` | Game listen address |
| `online-mode` / `enforce-secure-profile` | `true` / `true` | Mojang authentication and signed chat enforcement |
| `storage` / `compression` | `"fworld"` / `"auto"` | `"fworld"` (zstd/LZ4 + xxh32) or `"anvil"` (`.mca`) |
| `generator` | `"rust"` | `"rust"` (pure-Rust 26.3 worldgen) or `"superflat"` |
| `threads` / `lighting-pool` | `0` / `false` | Worker threads (`0` = auto) and parallel lighting pool |
| `forwarding` | `"none"` | `"none"`, `"velocity"`, or `"bungee"` proxy forwarding |
| `network.send-queue-bytes` | `2097152` | Per-connection send queue budget (`16–32 MiB` for high-view stress) |
| `network.writer-offload-bytes` | `4096` | Offload compression/encryption for batches ≥ threshold |
| `plugins.enabled` / `plugins.auto-convert-native` | `false` / `false` | Embedded JVM host and automatic `.jar` → Rust C-ABI v2 transpilation |

</details>

---

## Highlights

| Pillar | What Ferrite does differently |
|---|---|
| **Folia-style region multithreading** | Active chunks belong to independent regions that own their entities, fluids, redstone, and block updates. Each region ticks on its own scheduler thread; cross-region movement, fluids, redstone, and portals use a handoff protocol instead of a global tick lock. |
| **Vanilla 26.3 as the executable spec** | Terrain, biomes, 52 structures, loot tables, recipes, item components, and block rules are driven by the official 26.3 data reports. Worldgen is verified block-by-block against a seed-`777` vanilla oracle. |
| **Pure-Rust engine & storage** | Protocol 777 codec, AES/CFB8 encryption, SIMD-batched worldgen with 2D cache pre-warming, ScalableLux-style parallel lighting (`--lighting-pool`), and `.fworld` v4 incremental zstd storage all run natively in one static binary. |
| **Dual-path plugin ecosystem** | Run Paper/Spigot/Folia `.jar` plugins via an embedded JVM host (**100%** non-NMS coverage across 10 core Bukkit/Paper API classes) **or** auto-transpile compatible plugins into dependency-free Rust C-ABI v2 native `cdylib`s with hot-reload. |
| **Operations & desktop UX built in** | Ships a frameless **Tauri 2 Windows app** (live dashboard, console, safe settings, 5 languages), Docker & `systemd` manifests, Velocity/BungeeCord forwarding, RCON (`25575`), Prometheus `/metrics` (`9100`), and `/profile` HTML flamegraphs. |

---

## Performance

All charts and tables in this section are **v1.2.20 only**, measured 2026-12-26 on the shared 12-vCPU Xeon 8358. Source data: [metrics.json](docs/perf/v1.2.20/metrics.json); detailed tables: [v1.2.20 report](docs/perf/v1.2.20/README.md); raw logs: `docs/perf/v1.2.20/raw/`. No earlier release values are carried into these tables.

### Tick time per scenario

<p align="center">
  <img src="docs/perf/v1.2.20/latency-tail.png" alt="v1.2.20 average and p99 tick time for all 13 scenarios: 800 bots at view 10 averaged 9.08 ms with 17.89 ms p99" width="100%">
</p>

*All 13 scenarios, medians of 2 runs (3 for 800/view 10). The 800-bot/view-10 run had 0 ticks over 50 ms and 0 over 100 ms (max 30.2 ms); 1,000 bots/view 2 max 16.4 ms; 200 bots/view 16 averaged 4.58 ms with 8.25 ms p99. Load at run start ranged 0.5–5.39 on the shared host.*

### Bot join latency

<p align="center">
  <img src="docs/perf/v1.2.20/bench-join.png" alt="v1.2.20 join latency p50 and p99 across all 13 scenarios" width="100%">
</p>

*Join latency from connect to play-ready per bot across the 13 scenarios (in-process harness; superflat 100-bot p50 1.76 ms, p99 3.33 ms). Every bot drains the join storm and waits for all bots to join before walking, so join p99 is not mixed with walk load; at high bot counts it reflects admission load during the staggered connect window (800/view 10: 2.2 ms p50, 9.3 ms p99).*

### Peak RSS and CPU

<p align="center">
  <img src="docs/perf/v1.2.20/bench-resources.png" alt="v1.2.20 peak RSS and CPU percentage across all 13 scenarios" width="100%">
</p>

*Server and in-process bot clients share one process, so these RSS and CPU figures include the bot clients. The highest peak is 974 MiB at 800 bots / Fixture view 10; 800/view 10 is 974 MiB. The external comparison below isolates the server process.*

### Where the time goes

<p align="center">
  <img src="docs/perf/v1.2.20/bench-stages.png" alt="v1.2.20 top tick-stage self time at 800 bots view 10" width="100%">
</p>

*Top tick-stage self times from the median-average 800/view-10 run: `region-tick/players` 646.7 ms, `global-tick/entity-tracking` 327.2 ms, `region-fluids/advance` 291.2 ms, `region-tick/region/refresh` 79.1 ms. Full stage table is in the raw logs.*

### Worldgen

<p align="center">
  <img src="docs/perf/v1.2.20/bench-worldgen.png" alt="v1.2.20 Overworld worldgen thread scaling and per-dimension chunks per second" width="100%">
</p>

*`worldgen_bench` v1.2.20 (seed 12345, full terrain+structures+decoration): Overworld 1T 182.0, 2T 344.5, 3T 502.8, 4T 635.1, 5T 797.5, 6T 922.1, 7T 931.1, 8T 954.6, 9T 1,007.1, 10T 1,040.6, 11T 1,013.8, 12T 1,071.7 cps; Nether 442.4 / 1,746.8 / 2,886.4 cps (1T/4T/12T); End 5,094.9 / 18,593.3 / 27,636.1 cps. Terrain+surface median 1.637 ms/chunk over five runs (1.622–1.669 ms), hash `33a9ff429848d85d`; `worldgen_hash` md5 `d6066ba9b363437855e3f96cc4832be3`. The 1,000 cps goal is reached at 12 threads (first crossed at 9 threads); the 1-thread minimum of 42.7 cps is one slow rep on the shared host, the median is 182.0.*

### Compared with Paper, Folia, Purpur and Leaf

<p align="center">
  <img src="docs/perf/v1.2.20/compare-bukkit.png" alt="Same-host external comparison: Ferrite v1.2.20 against Paper, Folia, Purpur and Leaf at 100 and 400 bots" width="100%">
</p>

| Server | 100 bots: join p50 / p99 (ms) | 100 bots: peak RSS (MiB) | 100 bots: CPU (%) | 400 bots: join p50 / p99 (ms) | 400 bots: peak RSS (MiB) | 400 bots: CPU (%) | 400 bots: result |
|---|---:|---:|---:|---:|---:|---:|---|
| **Ferrite v1.2.20** | 2.8 / 18.1 | 676 | 40 | 10.8 / 164.8 | 904 | 59 | ok · 23.32 MiB/s |
| Paper 26.3 (26.3-251) | 2,278 / 2,456 | 1,654 | 264 | 11,498 / 21,389 | 2,443 | 452 | ok · 18.43 MiB/s |
| Folia 26.3 (26.3-26) | 5,363 / 9,466 | 1,635 | 229 | DNF | DNF | DNF | DNF (join timeout) |
| Purpur 26.3 | 2,293 / 2,507 | 1,693 | 268 | 10,853 / 18,553 | 3,200 | 438 | ok · 18.71 MiB/s |
| Leaf 26.3 | 2,212 / 2,408 | 1,674 | 258 | 6,357 / 17,231 | 3,382 | 430 | ok · 19.31 MiB/s |

#### Comparison method and limits

- **Same host and fresh worlds.** Each server ran in its own cleaned directory under `.depot/compare-v1.2.20/` with `online-mode=false`, `white-list=false`, `enforce-whitelist=false`, `view-distance=8`, `simulation-distance=8`, `level-seed=0`, `max-players=500`, `spawn-protection=0`, on `127.0.0.1:25650`. JVMs: `-Xms1G -Xmx4G` (OpenJDK 25); Ferrite: release LTO `ferrite-server --headless`.
- **Same client, two loads.** The release `ferrite-bench --cli N` external client ran `N=100` and `N=400` bots with 5 ms stagger, 10 s settle and a 30 s walk (one small random movement and `client_tick_end` per second). The `client_tick_end` packet was added to the external client path so vanilla-family servers accept repeated movement; Ferrite ignores it.
- **What is measured.** Join time is per bot from TCP connect to play-ready as seen by the client harness. Peak RSS is `VmHWM` and CPU is `/proc/<pid>/stat` utime+stime divided by wall time (boot excluded from CPU; boot time recorded separately). Throughput is bytes received by all bots divided by total elapsed bot-run time (join/settle plus walk). Bot processes run outside the measured server process.
- **Not measured / limits.** One run per server per load point on a shared host; JVM startup/JIT warmup is not included in join time (boot happens first), but JIT warmup during the 100/400-bot run is. No server-side TPS/MSPT probe is used for non-Ferrite servers. Join latency is not identical to a real client's loading screen: JVM servers generate/send more chunks before the play-ready packet. Folia 400-bot run did not finish joining: connections timed out and the harness aborted. These are fresh 2026-12-26 numbers, not tuned best-case configs. With 100 bots, p99 is the 99th of 100 samples (the second slowest bot), so it sits close to max; with 400 bots it is the 396th of 400. The full report lists p50/p90/p99/max.

#### Architecture & Feature Comparison

| Dimension | **Ferrite v1.2.20** | Paper 26.3 | Folia 26.3 | Purpur 26.3 | Leaf 26.3 |
|---|---|---|---|---|---|
| **Language & Runtime** | **Pure Rust** (`mimalloc`, zero GC) | Java (HotSpot JVM) | Java (HotSpot JVM) | Java (HotSpot JVM) | Java (HotSpot JVM) |
| **Tick Threading** | **Folia-style parallel regions** + lock-free handoff | Single main tick thread | Regionized multithreading | Single main tick thread | Single main tick thread |
| **External 100-bot join p50 / peak RSS** | **2.8 ms / 676 MiB** | 2,278 ms / 1,654 MiB | 5,363 ms / 1,635 MiB | 2,293 ms / 1,693 MiB | 2,212 ms / 1,674 MiB |
| **External 400-bot join p50 / peak RSS** | **10.8 ms / 904 MiB** | 11,498 ms / 2,443 MiB | DNF | 10,853 ms / 3,200 MiB | 6,357 ms / 3,382 MiB |
| **Worldgen Parity** | **Bit-exact 26.3** (`33a9ff429848d85d`), pure Rust (**1,071.7 ch/s** at 12T) | Vanilla JVM | Vanilla JVM | Vanilla JVM | Vanilla JVM |
| **Chunk Fan-out** | **Zero-copy `SharedFramedBytes`** + TLS `encode_to_arc` | Per-connection / netty | Per-connection / netty | Per-connection / netty | Per-connection / netty |
| **Storage Format** | **`.fworld` v4** (incremental zstd/LZ4 + xxh32) & Anvil | Anvil (`.mca`) | Anvil (`.mca`) | Anvil (`.mca`) | Anvil (`.mca`) |
| **Plugin Ecosystem** | **Dual-path**: Embedded JVM (`.jar`) + auto `.jar` → **Rust C-ABI v2** | Bukkit / Spigot / Paper `.jar` | Folia-compatible `.jar` | Bukkit / Spigot / Paper `.jar` | Paper-compatible `.jar` |
| **Operations & UI** | **Tauri 2 Windows App**, Prometheus `/metrics`, RCON, `/profile` | CLI + Spark | CLI + Spark | CLI + Spark | CLI + Spark |

The like-for-like numbers are from the fresh 2026-12-26 same-host external run (clean worlds, view-distance 8, seed 0, same bot client, one run per load point); see [Performance](#compared-with-paper-folia-purpur-and-leaf) for method and limits. JVM servers ran `-Xms1G -Xmx4G`.

<details>
<summary><b>Full release matrix</b> — all 13 bot scenarios, v1.2.20</summary>

<br>

| Scenario | Average | p99 | Peak RSS | Threads | Join p50 / p99 | CPU |
|---|---:|---:|---:|---:|---:|---:|
| **800 bots · Fixture view 10** | 9.08 ms | 17.89 ms | 974 MiB | 81 | 2.2 / 9 ms | 333% |
| 800 bots · Fixture view 6 | 5.77 ms | 13.09 ms | 906 MiB | 80 | 2.1 / 8 ms | 250% |
| 400 bots · Fixture view 10 | 5.46 ms | 10.56 ms | 551 MiB | 80 | 2.1 / 7 ms | 136% |
| 1,000 bots · Fixture view 2 | 4.71 ms | 9.95 ms | 829 MiB | 74 | 2.5 / 8 ms | 275% |
| 200 bots · Fixture view 16 | 4.58 ms | 8.25 ms | 455 MiB | 80 | 2.9 / 11 ms | 81% |
| 400 bots · Fixture view 6 | 3.29 ms | 8.44 ms | 504 MiB | 80 | 2.0 / 5 ms | 92% |
| 800 bots · standing still | 3.27 ms | 5.93 ms | 691 MiB | 80 | 2.1 / 8 ms | 94% |
| 400 bots · forceload ×10 | 3.26 ms | 7.61 ms | 534 MiB | 80 | 2.0 / 6 ms | 93% |
| 400 bots · Fixture view 2 | 1.78 ms | 4.18 ms | 365 MiB | 74 | 2.1 / 5 ms | 62% |
| 400 bots · 1 ms join storm | 1.72 ms | 4.13 ms | 350 MiB | 88 | 2.2 / 10 ms | 64% |
| 400 bots · Superflat | 0.78 ms | 1.90 ms | 274 MiB | 78 | 1.9 / 7 ms | 47% |
| 100 bots · Fixture view 2 | 0.74 ms | 1.76 ms | 175 MiB | 66 | 2.0 / 4 ms | 15% |
| 100 bots · Superflat | 0.28 ms | 0.62 ms | 136 MiB | 65 | 1.8 / 3 ms | 10% |

</details>

<details>
<summary><b>Microbenchmarks and worldgen notes</b> — v1.2.20 release LTO</summary>

<br>

| Workload | v1.2.20 |
|---|---:|
| Overworld scaling 1–12 threads (`worldgen_bench`) | 1T 182.0, 2T 344.5, 3T 502.8, 4T 635.1, 5T 797.5, 6T 922.1, 7T 931.1, 8T 954.6, 9T 1,007.1, 10T 1,040.6, 11T 1,013.8, 12T 1,071.7 cps; 5.89× at 12T, 49.1% efficiency, p50/p99 at 12T 9.85/21.86 ms |
| Nether / End at 12 threads | 2,886.4 / 27,636.1 cps |
| Terrain only, 64 chunks | median 1.637 ms/chunk (5 runs: 1.6403, 1.6360, 1.6220, 1.6373, 1.6690), hash `33a9ff429848d85d` |
| `worldgen_hash` md5 | `d6066ba9b363437855e3f96cc4832be3` |

Earlier storage, SLP, pregen and fan-out microbenchmarks are archived under [`docs/perf/`](docs/perf/README.md) and are not carried into the v1.2.20 tables.

</details>

### Previous benchmarks

Earlier reports are reference links only; no old values are reused above: [v1.2.19](docs/perf/v1.2.19/README.md), [v1.2.17](docs/perf/v1.2.17/README.md), [v1.2.16](docs/perf/v1.2.16/README.md), [v1.2.15](docs/perf/v1.2.15/README.md), [v1.2.14](docs/perf/v1.2.14/README.md), [v1.2.13](docs/perf/v1.2.13/README.md), [v1.2.12](docs/perf/v1.2.12/README.md), [v1.2.9](docs/perf/v1.2.9/README.md), [v1.2.5](docs/perf/v1.2.5/README.md), [v1.2.3](docs/perf/v1.2.3/README.md), [v1.2.2](docs/perf/v1.2.2/README.md), [v1.2.1](docs/perf/v1.2.1/README.md), [v1.2.0](docs/perf/v1.2.0/README.md), and the archived 1.1.x and comparison notes under [`docs/perf/`](docs/perf/README.md).

---

## Why Ferrite is faster

Fresh same-host external run (2026-12-26, Ferrite v1.2.20 release LTO vs Paper 26.3, Folia 26.3, Purpur 26.3 and Leaf 26.3; clean worlds, view-distance 8, seed 0, 100 and 400 bots, one run per load point). No older snapshot is mixed into this section; method and limits are in [Performance](#compared-with-paper-folia-purpur-and-leaf).

### The evidence, reason by reason

| # | Claim | v1.2.20 measurement | Reason (code location) |
|---|---|---|---|
| 1 | Joins stay fast under load | 100 bots join p50 **2.8 ms** vs Paper 2,278 ms · Folia 5,363 ms · Purpur 2,293 ms · Leaf 2,212 ms. 400 bots: **10.8 ms** vs Paper 11,498 ms · Purpur 10,853 ms · Leaf 6,357 ms · Folia DNF | Rust server has no JIT warmup; accepts are cheap and the client harness sees play-ready quickly. Join definition differs from a real client's loading screen; JVM servers do more chunk work before that packet. |
| 2 | Small memory footprint | External peak RSS at 100 bots: **676 MiB** vs Paper 1,654, Folia 1,635, Purpur 1,693, Leaf 1,674 MiB. At 400 bots: **904 MiB** vs Paper 2,443 and 3,200 / 3,382 MiB (Purpur/Leaf) | Native binary with `mimalloc`, lazy registry tables, no JVM heap. JVMs ran with `-Xms1G -Xmx4G`, so part of their RSS is configured heap. |
| 3 | Tick stays inside budget | 800 bots/view 10: **9.08 ms average, 17.89 ms p99, max 30.2 ms, 0 ticks over 50 ms**; 1,000 bots/view 2: 4.71 ms average, 9.95 ms p99; 200 bots/view 16: 4.58 ms average, 8.25 ms p99 | Regionized parallel ticking means a busy area does not hold one global tick lock (`ferrite-region` scheduler, region-owned entities/fluids/redstone). In-process numbers include bot client CPU; no cross-server MSPT claim is made. |
| 4 | Server CPU stays modest in the external test | 400-bot server process average CPU: **59%** vs Paper 452% · Folia DNF · Purpur 438% · Leaf 430%; 100-bot: **40%** vs Paper 264% · Folia 229% · Purpur 268% · Leaf 258%. In-process matrix 800/view 10 reports 333% including bot clients | Native threads, no GC/JIT threads, batched shared packet encoding. CPU is measured as process utime+stime over wall time in the external run; it is bursty during joins and this is not a per-core saturation profile. |
| 5 | Worldgen is pure Rust and parallel | 12 threads **1,071.7 chunks/s** (1 thread 182.0; 5.89×, 49.1% efficiency), Nether 2,886.4 cps, End 27,636.1 cps, terrain 1.637 ms/chunk, hash `33a9ff429848d85d` (changed on purpose: vanilla block parity) | Chunk generation is plain Rust with dense feature tiles, fused density tables, memoized bounds/structure starts and SIMD-batched noise. No other-server worldgen numbers exist in this repo, so no comparison is made. |

### Where Ferrite is not better

- **Worldgen scaling flattens.** The 1,000 chunks/s goal is reached only at the top end: 1,071.7 Overworld chunks/s on 12 threads (9 threads first crosses 1,000), 5.89× over one thread (49.1% efficiency). At one thread, p50 is 5.05 ms and p99 11.85 ms per chunk.
- **No tick-time or TPS win over Paper/Purpur/Leaf/Folia is claimed in this run.** The external comparison measures join, server RSS/CPU and received throughput only; it has no server-side TPS/MSPT probe for the JVM servers. Tick times in this README are Ferrite's in-process matrix.
- **Join latency has definition limits.** The harness stops the join timer at the first play-ready packet, which is not the same as a client's loading screen; JVM servers generate and stream more chunks before that point. Folia 400-bot run did not complete joining (timed out connections); Paper 400 joined much more slowly than Ferrite and its p99 reached 21,389 ms.
- **CPU measurement is average-only and shared-host.** Process CPU is averaged over the run (boot excluded), not peak per-core utilization; the matrix host load ranged 0.5–5.39. A host with fewer cores or memory still limits how much the parallel scheduler can exploit.
- **Single run per comparison point.** The 2026-12-26 comparison is one fresh run per server per bot load (100 and 400), not a tuned A/B; JVM flags were fixed at `-Xms1G -Xmx4G` and no server was tuned beyond the recorded settings.
- **Plugin coverage is partial.** The embedded JVM host covers 100% of non-NMS methods across 10 core Bukkit/Paper API classes, not the whole ecosystem; NMS plugins are out of scope.
- **The desktop app is Windows only.** There is no Linux desktop GUI; Linux runs `--headless`.
- Sources: [v1.2.20 report](docs/perf/v1.2.20/README.md), [metrics.json](docs/perf/v1.2.20/metrics.json), and raw logs in `docs/perf/v1.2.20/raw/`. Earlier reports are link-only under [Previous benchmarks](#previous-benchmarks).

---

## The Windows App

Ferrite compiles a native **Tauri 2 desktop window** (`1080×720` frameless shell) directly into
`ferrite-server.exe` on Windows. The UI talks to Rust over 11 IPC commands while the game loop runs
on its own thread and Tokio runtime, so UI repaints or closing the console never stall a tick.

<p align="center">
  <img src="docs/assets/ui/ui-console-dark.png" alt="Ferrite Windows app console: live logs, telemetry chips, filters and a command dock" width="100%">
</p>

<sub>Screenshots are rendered from the actual [`crates/ferrite-server/ui`](crates/ferrite-server/ui) frontend with demo data in a headless browser.</sub>

<details>
<summary><b>Surfaces and capabilities</b> — Console, Plugins, Players, Pregen, Dashboard, Settings, Editor, Localization</summary>

<br>

| Surface | Capabilities |
|---|---|
| **Console** | Full-window ANSI-stripped log viewer batched per animation frame (capped at 2,500 rows), floating telemetry bar (address, protocol, version, live TPS/MSPT), level filters (`ALL`/`WARN+`/`ERROR`), `Ctrl+F` search, quick command chips (`list`, `tps`, `mspt`, `save-all`, difficulty, time, weather, `plugins`, `help`), and `↑`/`↓` command history. |
| **Plugins** | Reads real jar metadata and icons, shows JVM/native runtime and loaded/failed state, hot-enables/disables through the JVM host, edits `config.yml`, and starts a manual Rust conversion with live queued/running/built status. |
| **Players** | Live health, food, XP, gamemode, dimension, position and 41-slot inventory; edits run the same commands as the console, and the panel preserves a field being typed while it refreshes. |
| **World pregen** | Exact chunk origin, chunk count and dimension, with live chunks/s, percent and ETA. Generated columns are flushed to the dimension's Anvil/FWorld storage every 256 chunks. |
| **Live Dashboard** | 1 Hz Rust metrics feed driving 6 KPI cards (5 s TPS, avg MSPT, p95/p99 MSPT, connections, RX/TX, worldgen rate) and 4 rolling 120-second canvas charts with cumulative counters. |
| **Race-Free Settings** | Bento grid for `.fworld`/Anvil storage, compression, worker threads, `--lighting-pool`, `--gpu-accel`, network pipeline knobs, and one-click **Snapshot backup** into `backups/` (retains ≥6). Runtime-unsafe controls lock while running; saves validate and keep `ferrite.toml.bak`. |
| **Advanced Editor** | Raw `ferrite.toml` editor (`Ctrl+S` to save, `Tab` = 2 spaces) validated against the real Rust `Config` parser before replacing the file. |
| **Localization & Shell** | Live switching across **5 languages** (Korean, English, Japanese, Chinese, Spanish) for UI and server logs (`set_log_language`), persisted dark/light glass themes, first-run EULA helper, and graceful shutdown with a 30 s watchdog. |

Since 1.1.3 the console scrolls inside the stage instead of pushing the command dock below
the fold, a webview reload recovers the live server phase and uptime, the dashboard chart backing
stores follow height-only resizes, and the benchmark app persists its theme and language, retries
partial uploads without duplicating records, and reaps its child process on Alt+F4.

</details>

<details>
<summary><b>More screenshots & keyboard shortcuts</b> — Dashboard, Settings, TOML Editor, Light Theme</summary>

<br>

<p align="center">
  <img src="docs/assets/ui/ui-dashboard-dark.png" alt="Ferrite live dashboard: TPS, MSPT, network and worldgen charts with cumulative counters" width="100%">
</p>
<p align="center">
  <img src="docs/assets/ui/ui-settings-dark.png" alt="Ferrite Windows settings: storage, threading, network pipeline and snapshot controls" width="100%">
</p>
<p align="center">
  <img src="docs/assets/ui/ui-config-dark.png" alt="Ferrite advanced ferrite.toml editor with validation and status badge" width="100%">
</p>
<p align="center">
  <img src="docs/assets/ui/ui-plugins-dark.png" alt="Ferrite Windows app plugins: JVM and native cards, hot on/off, Rust conversion status and config.yml editor" width="100%">
</p>
<p align="center">
  <img src="docs/assets/ui/ui-players-dark.png" alt="Ferrite Windows app players: live health, food, XP, gamemode and 41-slot inventory editor" width="100%">
</p>
<p align="center">
  <img src="docs/assets/ui/ui-world-dark.png" alt="Ferrite Windows app world pre-generation: exact chunk origin, count, dimension, rate, percent and ETA" width="100%">
</p>

<p align="center">
  <img src="docs/assets/ui/ui-console-light.png" alt="Ferrite console in the light theme" width="100%">
</p>

| Shortcut | Action |
|---|---|
| `Ctrl+F` | Focus log search |
| `Ctrl+L` | Clear console buffer |
| `Ctrl+S` | Validate & save `ferrite.toml` in Advanced tab |
| `↑` / `↓` | Navigate command history |
| `Esc` | Clear search and return focus to command input |
| `Tab` | Insert two spaces in the TOML editor |

</details>

---

## Architecture

```mermaid
flowchart LR
  C["Minecraft 26.3 Client<br/>Protocol 777"] --> N["ferrite-net<br/>framing · CFB8 · SharedFrame · rate limits"]
  N --> R["ferrite-region<br/>Folia-style regionizer + parallel schedulers"]

  R --> E["ferrite-entity<br/>90 mobs · AI · pathfinding"]
  R --> W["ferrite-world<br/>chunks · .fworld v4 / Anvil"]
  R --> L["ferrite-light<br/>ScalableLux-style pool"]
  R --> G["ferrite-worldgen<br/>SIMD density · 52 structures"]

  W --> D[("World Data<br/>.fworld / .mca")]
  P["Paper / Spigot / Folia .jar"] --> H["ferrite-plugin-host<br/>JVM Host + C-ABI v2 Native"]
  H --> R
  R --> O["Observability<br/>/tps · /mspt · /profile · :9100 /metrics"]
```

<details>
<summary><b>Core subsystems</b> — regions, storage, networking, lighting, observability</summary>

<br>

| Subsystem | Design highlights |
|---|---|
| **Region multithreading** | Active chunks dynamically merge/split into regions owning their entities, fluids, redstone, and scheduled ticks. Cross-region transfers use async handoff signals (`FluidPlace`, `NeighborUpdate`, `RedstoneChange`, entity teleport/portal) with zero global tick lock. |
| **Storage & `ferrite-server convert`** | Default **`.fworld` (`FWRD` v4)** packs per-chunk zstd records with `xxh32` checksums for atomic incremental flushes (`1.78 ms` / 4 chunks) and rolling snapshots. Full **Anvil (`.mca`)** compatibility plus `ferrite-server convert` (`anvil-to-fworld`, `fworld-to-anvil`, `snapshot`, `verify`, `recompress`). |
| **Networking & security** | `SharedFrame` encodes and compresses multi-viewer packets once; batches ≥`4 KiB` offload compression + CFB8 encryption to blocking workers. Includes Mojang authentication, signed chat, Velocity/BungeeCord forwarding, per-player spam token buckets, and O(1) per-IP TCP connection rate limiting. |
| **Lighting & worldgen** | `--lighting-pool` executes deterministic full-height lighting across worker-local engines. Pure-Rust worldgen batches `Noise`/`ShiftedNoise`/`ShiftA`/`ShiftB`/`Spline` onto AVX2/SIMD lanes and pre-warms 2D `Cached` density nodes across `5×5` cell corners. |
| **Observability** | Built-in `/tps`, `/mspt`, `/profile` (with interactive HTML flamegraph export), RCON on `:25575`, and a Prometheus `/metrics` endpoint on `:9100`. |

</details>

<details>
<summary><b>Dual-path plugin ecosystem</b> — embedded JVM host or native Rust C-ABI v2</summary>

<br>

| Mode | Crate | How it works | Best for |
|---|---|---|---|
| **Embedded JVM Host** | `ferrite-plugin-host`, `ferrite-jvm` | Runs unmodified Paper/Spigot/Folia `.jar` plugins in-process with **100%** coverage of non-NMS methods across the 10 core Bukkit/Paper API classes. | Complex or third-party `.jar` plugins |
| **Native Rust C-ABI v2** | `ferrite-plugin-convert`, `ferrite-dynamic-plugins` | Transpiles `.jar` bytecode into dependency-free Rust `cdylib`s (19 C-ABI v1/v2 hooks); supports hot-loading and automatic fallback to JVM for large plugins (`auto-convert-native`). | Zero-JVM overhead & hot-path extensions |

</details>

---

## Vanilla Parity

Worldgen is verified block-by-block and biome-by-biome against an official 26.3 server oracle (seed `777`, [worldgen handoff](docs/handoff/2026-12-01-worldgen-complete.md)); structures match **52 / 52**.

<details>
<summary><b>Worldgen oracle verification table</b></summary>

<br>

| Area | Verified against vanilla 26.3 | Match |
|---|---|---:|
| End, 106 chunks | `end_stone`, `obsidian`, `iron_bars`, `bedrock` | **100.0000%** (`821,337 / 821,337`) |
| Nether biomes, 225 chunks | 230,400 biome cells | **100.0000%** |
| Nether blocks, 49 chunks | glowstone, quartz, gold, debris, blackstone | **100.00% recall** |
| Frozen Ocean, 81 chunks | snow, ice, packed/blue ice | **99.67–100%** |
| Overworld surface, 15 chunks | 3,840 non-village columns | **100.0000%** (`3,840 / 3,840`) |
| Structures | Jigsaw + all 20 non-Jigsaw structures | **52 / 52** |

<sub>A stored oracle is a diagnostic reference rather than a strict byte equality bound across fresh vanilla runs, because vanilla decoration order varies across chunk load sequences.</sub>

</details>

<details>
<summary><b>Gameplay & Protocol 777 matrix</b> — 90/90 mobs, 161/161 entities, 94/94 commands</summary>

<br>

| Domain | Coverage |
|---|---|
| **Protocol 777 & Items** | Full Play/Configuration/Login/Status codecs, AES/CFB8, signed chat, `PlayPingRequest`/`PlayPongResponse`, `GameRuleValues`/`SetGameRule`, `DamageEvent`, Anvil `CustomName` text components, and 26.3 item component wire encoding (`firework_explosion`, `fireworks`, `pot_decorations`, `block_state`, `suspicious_stew_effects`, etc.). |
| **Mobs & Entities** | **90/90** mobs (including 26.3 `Creaking` + `creaking_heart` lifecycle, `HappyGhast`, `CopperGolem`, `SulfurCube`, `Warden`, `Breeze`, `Armadillo`, `Bogged`, `EnderDragon`, `Wither`), **161/161** entity types, villager trading/gossip/schedules, breeding, leads, vehicles, and Mace/Wind Burst combat. |
| **World Mechanics** | **49/49** block entities, **43/43** enchantments, **40/40** status effects, redstone, pistons, hoppers, brewing, beacons, vaults, fluids, fire, gravity, `SculkPatch` deep-dark spread, and cross-dimension Nether/End portals. |
| **Loot, Recipes & Commands** | Data-driven 26.3 loot tables (extended `location_check`, `set_item`, `set_fireworks`, `set_custom_model_data`, `set_random_dyes`), full crafting/smithing/stonecutting/smelting/brewing, and **94/94** command roots + gamerules ([`COMMANDS-STATUS.md`](docs/COMMANDS-STATUS.md)). |

</details>

---

## Workspace (28 Crates)

<details>
<summary><b>Crate map by layer</b></summary>

<br>

| Layer | Crates | Responsibility |
|---|---|---|
| **Protocol & Network** | `ferrite-protocol`, `ferrite-net`, `ferrite-text` | 26.3/777 packet codecs, framing, CFB8 encryption, `SharedFrame`, writer offload, rate limits, rich text components |
| **Region Core** | `ferrite-region`, `ferrite-math` | Folia-style regionizer, parallel region schedulers, AABB/vector/raycast math |
| **World & Generation** | `ferrite-world`, `ferrite-worldgen`, `ferrite-light`, `ferrite-nbt`, `ferrite-data`, `ferrite-fetch` | Chunks, `.fworld`/Anvil IO, SIMD density/biomes/structures, parallel lighting pool, NBT/SNBT, vanilla 26.3 tables & pure-Rust fetcher |
| **Gameplay** | `ferrite-entity`, `ferrite-fluid`, `ferrite-inventory`, `ferrite-item`, `ferrite-recipe`, `ferrite-loot` | Mobs & AI, fluids, container menus, item components & wire codecs, crafting recipes, loot tables |
| **Commands & Ops** | `ferrite-command`, `ferrite-admin`, `ferrite-profiler`, `ferrite-config`, `ferrite-console` | Brigadier dispatcher, gamerules, bans/ops/whitelist, `/tps`/`/mspt`/flamegraphs, TOML config, console |
| **Plugins** | `ferrite-plugin-host`, `ferrite-jvm`, `ferrite-dynamic-plugins`, `ferrite-plugin-convert`, `ferrite-plugin-meta` | Embedded JVM Paper/Spigot host, JNI bridge, C-ABI v2 native loader, `.jar` bytecode transpiler, plugin metadata |
| **Server Binary** | `ferrite-server` | CLI & Windows Tauri 2 desktop app, world loop wiring, RCON, Prometheus `/metrics`, plus `fetch`, `convert`, and `plugin-convert` subcommands |

</details>

---

## Status & Documentation

| State | Details |
|---|---|
| ✅ **Verified (Automated)** | Protocol 26.3/777, encryption, signed chat, Velocity/Bungee, region multithreading, `.fworld`/Anvil IO, parallel lighting, all-dimension pure-Rust worldgen (52/52 structures), 90/90 mobs, 161/161 entities, 49/49 block entities, 43/43 enchantments, 40/40 status effects, redstone/pistons/hoppers/brewing/beacons, Nether & End boss fights, 94/94 command roots, non-NMS Paper/Bukkit API coverage, Ubuntu/Windows PGO releases. |
| ⛔ **Manual Checks Pending** | Live Minecraft 26.3 client visual/UI verification ([`docs/manual-checklist.md`](docs/manual-checklist.md)) and Windows Tauri 2 window check on a physical desktop. |

<details>
<summary><b>Documentation and benchmark archive index</b></summary>

<br>

| Document | Topic |
|---|---|
| [`docs/README.md`](docs/README.md) | Documentation index |
| [`docs/CONFIG.md`](docs/CONFIG.md) · [`docs/CONFIG-PAPER.md`](docs/CONFIG-PAPER.md) | `ferrite.toml` & Paper/Bukkit configuration reference |
| [`docs/COMMANDS-STATUS.md`](docs/COMMANDS-STATUS.md) | Full 94-root command coverage tracker |
| [`docs/OPTIMIZATIONS.md`](docs/OPTIMIZATIONS.md) | Performance engineering & hot-path optimization log |
| [`docs/perf/v1.2.20/README.md`](docs/perf/v1.2.20/README.md) | `v1.2.20` 릴리스 LTO 전체 매트릭스: 13개 봇 시나리오, 월드젠 1~12스레드·전 차원, 지형 5회, Paper/Folia/Purpur/Leaf 동일 호스트 100/400봇 비교 |
| [`docs/perf/v1.2.17/README.md`](docs/perf/v1.2.17/README.md) | `v1.2.17` 이전 전체 매트릭스: 13개 봇 시나리오, 월드젠 1~12스레드·전 차원, 지형 5회, Paper/Folia/Purpur/Leaf 동일 호스트 100/400봇 비교 |
| [`docs/perf/v1.2.16/README.md`](docs/perf/v1.2.16/README.md) | `v1.2.16` 릴리스 LTO 전체 매트릭스: 13개 봇 시나리오, 월드젠 1~12스레드·전 차원, 지형 5회, Paper/Folia/Purpur/Leaf 동일 호스트 100/400봇 비교 |
| [`docs/perf/v1.2.14/README.md`](docs/perf/v1.2.14/README.md) | `v1.2.14` full matrix: 13 bot scenarios, join/RSS/CPU charts, tick stages, 1–12 thread worldgen scaling, all dimensions, terrain hash and Bukkit-family comparison |
| [`docs/perf/v1.2.13/README.md`](docs/perf/v1.2.13/README.md) | `v1.2.13` full matrix (previous baseline) |
| [`docs/perf/v1.2.12/README.md`](docs/perf/v1.2.12/README.md) | `v1.2.12` full matrix: 13 bot scenarios, threads/RSS/join charts, worldgen scaling, terrain hash and v1.2.9 deltas |
| [`docs/perf/v1.2.9/README.md`](docs/perf/v1.2.9/README.md) | `v1.2.9` full matrix: 13 bot scenarios, tick stages, worldgen, terrain hash and v1.2.5 deltas |
| [`docs/perf/v1.2.5/README.md`](docs/perf/v1.2.5/README.md) | `v1.2.5` full matrix: 13/13 scenarios improved on avg, p99, and peak RSS; tick stages, AVX2 worldgen, terrain hash (`7f1092f91dd440a0`), and v1.2.4 deltas |
| [`docs/perf/v1.2.4/README.md`](docs/perf/v1.2.4/README.md) | `v1.2.4` full matrix: 13 bot scenarios, tick stages, join/RSS/CPU, worldgen scaling, terrain hash and the 1.2.3 deltas |
| [`docs/perf/v1.2.3/README.md`](docs/perf/v1.2.3/README.md) | `v1.2.3` full matrix: 13 bot scenarios, seven charts, tick stages, join/RSS/CPU, worldgen, terrain hash and the 1.2.2 deltas (archive) |
| [`docs/perf/v1.2.2/README.md`](docs/perf/v1.2.2/README.md) | `v1.2.2` full matrix: 13 bot scenarios, eight charts, tick stages, join/RSS/CPU, worldgen, pregen, storage and SLP (archive) |
| [`docs/perf/v1.2.1/README.md`](docs/perf/v1.2.1/README.md) | `v1.2.1` release matrix (archive): 13 bot scenarios, worldgen A/B, p99.9/peak RSS/CPU and 1.2.0 deltas |
| [`docs/perf/v1.2.0/README.md`](docs/perf/v1.2.0/README.md) | `v1.2.0` full matrix: 13 bot scenarios, tick stages, worldgen, SLP, storage, p99.9/peak RSS/CPU/network and deltas |
| [`docs/perf/v1.1.3/README.md`](docs/perf/v1.1.3/README.md) | `v1.1.3` full matrix (archive): 13 bot scenarios, tick stages, worldgen, SLP, storage and deltas |
| [`docs/perf/v1.1.2/README.md`](docs/perf/v1.1.2/README.md) | `v1.1.2` full matrix: 13 bot scenarios, extreme load, worldgen, SLP, storage, p99.9/peak RSS/CPU/network and deltas |
| [`docs/perf/v1.1.1/README.md`](docs/perf/v1.1.1/README.md) | `v1.1.1` release matrix: 13 bot scenarios, per-stage tick timing, worldgen, SLP and storage |
| [`docs/perf/v1.1.0/README.md`](docs/perf/v1.1.0/README.md) | `v1.1.0` release matrix: 100–1,000 bots, received throughput, worldgen and SLP (previous) |
| [`docs/perf/v1.0.9/README.md`](docs/perf/v1.0.9/README.md) · [`v1.0.9-extreme`](docs/perf/v1.0.9-extreme/README.md) | `v1.0.9` benchmark, 5-version progression & 1,000-bot extreme-load archive. |
| [`docs/perf/v1.0.6/README.md`](docs/perf/v1.0.6/README.md) · [`v1.0.6-extreme`](docs/perf/v1.0.6-extreme/README.md) | `v1.0.6` benchmark and extreme-load archive. |
| [`docs/perf/2026-12-07/README.md`](docs/perf/2026-12-07/README.md) | Locator-bar sharding A/B (400/800 bots, paired runs, raw logs) |
| [`docs/BACKLOG.md`](docs/BACKLOG.md) | Open work and milestone history |

</details>

---

## Legal

Ferrite does **not** distribute Mojang code or assets. Vanilla data is extracted locally from the
official server jar into `vanilla/` (gitignored). Minecraft is a trademark of Mojang Studios;
Ferrite is an unofficial project and is not affiliated with Mojang or Microsoft.

Licensed under **GPL-3.0-or-later** ([`LICENSE`](LICENSE)). Third-party attributions are listed in
[`NOTICE.md`](NOTICE.md).
