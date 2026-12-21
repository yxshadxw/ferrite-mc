<div align="center">

<img src="docs/assets/ferrite-hero.svg" width="100%" alt="Ferrite — a Minecraft Java 26.3 server written in Rust">

<p>
  <a href="https://github.com/yxshadxw/ferrite-mc/releases"><img src="https://img.shields.io/badge/release-v1.2.19-e11d48?style=flat-square" alt="v1.2.19"></a>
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

Every row below is a fresh **v1.2.17** measurement taken on 2026-12-20 on the shared 12-vCPU Xeon 8358. Bot rows are the release-LTO 13-scenario matrix (per-metric median of 2 runs; 3 for 800/view 10); worldgen and terrain rows are release-LTO runs on the same host. Lower is better except worldgen.

| Metric | **v1.2.17** | Notes |
|---|---:|---|
| 800 bots · view 10, average tick | **7.83 ms** | p99 **14.50 ms** · max 34.2 ms · peak RSS **870.5 MiB** · 81 threads |
| 800 bots · view 10, slow ticks | **0 ticks > 50 ms** | 0 > 100 ms across 601 median-run samples |
| 1,000 bots · view 2, average / peak RSS | **4.46 ms / 861 MiB** | p99 9.54 ms · max 35.7 ms |
| Worldgen, 1 / 12 threads (`worldgen_bench`, Overworld) | **101.3 / 614.0 cps** | 6.06× at 12 threads (50.5% efficiency) · Nether 890.3, End 4,030.0 cps at 12T |
| Terrain+surface (`terrain_bench`) | **1.46 ms/chunk** (median) | 5 runs 1.451–1.475 ms · hash `7f1092f91dd440a0` |
| 100 bots · superflat join p50 (in-process harness) | **1.90 ms** | join p99 3.27 ms · 140.2 MiB peak RSS (server + bots) |
| External 100-bot join p50 / peak RSS | **4.81 ms / 442 MiB** | same host, normal world, view 8 (others: join p50/p99): Paper 2,222 / 2,459 ms · Folia 5,375 / 9,377 ms · Purpur 2,011 / 2,543 ms · Leaf 2,117 / 2,247 ms |
| External 400-bot join p50 | **8.68 ms** | Paper 10,525 / 20,257 ms · Folia DNF · Purpur 11,077 / 21,032 ms · Leaf 8,668 / 18,657 ms (400-bot results below) |

v1.2.19 is a focused tick-path follow-up to v1.2.18 with packed random-tick action tables, lazy viewer-bitset scans and whole-word frame fan-out in entity tracking, and idle fast paths for player effects. In a short release-LTO alternating A/B on 800 bots (fixture, view 10, 2 runs each, 6 s, shared host) against v1.2.18, standing still averaged 6.87 ms vs 7.11 ms (p99 9.58 vs 9.94 ms) and walking averaged 7.91 vs 8.13 ms (p50 7.16 vs 7.42 ms); walking p99 was 14.40 vs 13.77 ms and join p99 17.9 vs 14.2 ms, so those tails are not claimed as improved. These are short shared-host runs, not a full matrix; the latest full 13-scenario report remains v1.2.17. See the [v1.2.19 release notes](docs/release-notes-v1.2.19.md).

v1.2.18 was a focused follow-up to v1.2.17 with one-pass player roster scans, cached or skipped per-player work, reduced spawn/census work, sparse falling-block iteration, faster entity-tracking range checks and recipe-unlock biome tables. In its short release-LTO A/B against v1.2.17 on 800 bots, standing still averaged 7.01 ms vs 8.43 ms and walking averaged 8.13 vs 8.37 ms. See the [v1.2.18 release notes](docs/release-notes-v1.2.18.md).

v1.2.17 (release LTO) is a follow-up to v1.2.16 with crafting result and inventory sync fixes, a fish air-tick fix, worldgen frozen-heightmap and feature-terrain cache fixes, and a locator source-frame cache. It reran the whole suite instead of carrying earlier numbers forward: the 13-scenario bot matrix (27 runs), 1–12-thread worldgen scaling with all three dimensions, five terrain+surface runs, and a same-host 100/400-bot external comparison against Paper 26.3, Folia 26.3, Purpur 26.3 and Leaf 26.3. The 800-bot/view-10 scenario averaged 7.83 ms (p99 14.50 ms, max 34.2 ms, 0 ticks over 50 ms) at 870.5 MiB peak RSS; 1,000 bots at view 2 averaged 4.46 ms (p99 9.54 ms, 861 MiB); 200 bots at view 16 averaged 5.03 ms (p99 9.03 ms, 468 MiB). Pure-Rust worldgen reaches 614.0 cps at 12 threads (6.06× over one thread); terrain+surface is 1.46 ms/chunk and `worldgen_hash` md5 is `cfa1b6d3c337f6f4e3f4da6f0afdd3de`. The matrix ran on a shared host whose 1-minute load ranged from 1.4 to 9.8; values are medians of repeated runs and should be read with that caveat.

Latest release notes: [v1.2.19 release notes](docs/release-notes-v1.2.19.md) · Latest full report: [v1.2.17 performance report](docs/perf/v1.2.17/README.md) · Raw data: [metrics.json](docs/perf/v1.2.17/metrics.json). Earlier reports are linked under Previous benchmarks; their numbers are not mixed into this page.

**Same-host comparison with Paper, Folia, Purpur and Leaf** (fresh 2026-12-20; clean worlds, view-distance 8, seed 0, same external bot client; details below):

| Metric | Ferrite | Paper 26.3 | Folia 26.3 | Purpur 26.3 | Leaf 26.3 |
|---|---:|---:|---:|---:|---:|
| 100 bots · join p50 (ms) | **4.81** | 2,222.28 | 5,375.36 | 2,010.51 | 2,116.63 |
| 100 bots · peak RSS (MiB) | **442** | 1,658 | 1,582 | 1,624 | 1,621 |
| 400 bots · join p50 (ms) | **8.68** | 10,525.30 | DNF | 11,077.37 | 8,667.57 |
| 400 bots · peak RSS (MiB) | **658** | 2,549 | DNF | 2,408 | 3,164 |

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

All charts and tables in this section are **v1.2.17 only**, measured 2026-12-20 on the shared 12-vCPU Xeon 8358. Source data: [metrics.json](docs/perf/v1.2.17/metrics.json); detailed tables: [v1.2.17 report](docs/perf/v1.2.17/README.md); raw logs: `docs/perf/v1.2.17/raw/`. No earlier release values are carried into these tables.

### Tick time per scenario

<p align="center">
  <img src="docs/perf/v1.2.17/latency-tail.png" alt="v1.2.17 average and p99 tick time for all 13 scenarios: 800 bots at view 10 averaged 7.83 ms with 14.50 ms p99" width="100%">
</p>

*All 13 scenarios, medians of 2 runs (3 for 800/view 10). The 800-bot/view-10 run had 0 ticks over 50 ms and 0 over 100 ms (max 34.2 ms); 1,000 bots/view 2 max 35.7 ms; 200 bots/view 16 averaged 5.03 ms with 9.03 ms p99. Load at run start ranged 1.4–9.8 on the shared host.*

### Bot join latency

<p align="center">
  <img src="docs/perf/v1.2.17/bench-join.png" alt="v1.2.17 join latency p50 and p99 across all 13 scenarios" width="100%">
</p>

*Join latency from connect to play-ready per bot across the 13 scenarios (in-process harness; superflat 100-bot p50 1.90 ms, p99 3.27 ms). Every bot drains the join storm and waits for all bots to join before walking, so join p99 is not mixed with walk load; at high bot counts it reflects admission load during the staggered connect window (800/view 10: 2.2 ms p50, 18.2 ms p99).*

### Peak RSS and CPU

<p align="center">
  <img src="docs/perf/v1.2.17/bench-resources.png" alt="v1.2.17 peak RSS and CPU percentage across all 13 scenarios" width="100%">
</p>

*Server and in-process bot clients share one process, so these RSS and CPU figures include the bot clients. The highest peak is 861 MiB at 1,000 bots/view 2; 800/view 10 is 870 MiB. The external comparison below isolates the server process.*

### Where the time goes

<p align="center">
  <img src="docs/perf/v1.2.17/bench-stages.png" alt="v1.2.17 top tick-stage self time at 800 bots view 10" width="100%">
</p>

*Top tick-stage self times from the median-average 800/view-10 run: `region-tick/players` 513.9 ms, `region-fluids/advance` 301.1 ms, `global-tick/entity-tracking` 216.7 ms, `region-tick/region/refresh` 147.3 ms. Full stage table is in the raw logs.*

### Worldgen

<p align="center">
  <img src="docs/perf/v1.2.17/bench-worldgen.png" alt="v1.2.17 Overworld worldgen thread scaling and per-dimension chunks per second" width="100%">
</p>

*`worldgen_bench` v1.2.17 (seed 12345, full terrain+structures+decoration): Overworld 1T 101.3, 2T 193.5, 3T 277.5, 4T 370.4, 5T 444.0, 6T 519.8, 7T 537.1, 8T 552.9, 9T 568.2, 10T 582.6, 11T 599.4, 12T 614.0 cps; Nether 145.8 / 560.5 / 890.3 cps (1T/4T/12T); End 617.0 / 2,370.8 / 4,030.0 cps. Terrain+surface median 1.456 ms/chunk over five runs (1.451–1.475 ms), hash `7f1092f91dd440a0`; `worldgen_hash` md5 `cfa1b6d3c337f6f4e3f4da6f0afdd3de`. The 1,000 cps target remains unreached.*

### Compared with Paper, Folia, Purpur and Leaf

<p align="center">
  <img src="docs/perf/v1.2.17/compare-bukkit.png" alt="Same-host external comparison: Ferrite v1.2.17 against Paper, Folia, Purpur and Leaf at 100 and 400 bots" width="100%">
</p>

| Server | 100 bots: join p50 / p99 (ms) | 100 bots: peak RSS (MiB) | 100 bots: CPU (%) | 400 bots: join p50 / p99 (ms) | 400 bots: peak RSS (MiB) | 400 bots: CPU (%) | 400 bots: result |
|---|---:|---:|---:|---:|---:|---:|---|
| **Ferrite v1.2.17** | 4.8 / 59.4 | 442 | 29 | 8.7 / 114.3 | 658 | 47 | ok · 19.92 MiB/s |
| Paper 26.3 (26.3-251) | 2,222 / 2,459 | 1,658 | 259 | 10,525 / 20,257 | 2,549 | 432 | ok · 17.80 MiB/s |
| Folia 26.3 (26.3-26) | 5,375 / 9,377 | 1,582 | 233 | DNF | DNF | DNF | DNF (join timeout) |
| Purpur 26.3 | 2,011 / 2,543 | 1,624 | 269 | 11,077 / 21,032 | 2,408 | 444 | ok · 17.96 MiB/s |
| Leaf 26.3 | 2,117 / 2,247 | 1,621 | 258 | 8,668 / 18,657 | 3,164 | 429 | ok · 18.50 MiB/s |

#### Comparison method and limits

- **Same host and fresh worlds.** Each server ran in its own cleaned directory under `.depot/compare-v1.2.17/` with `online-mode=false`, `white-list=false`, `enforce-whitelist=false`, `view-distance=8`, `simulation-distance=8`, `level-seed=0`, `max-players=500`, `spawn-protection=0`, on `127.0.0.1:25650`. JVMs: `-Xms1G -Xmx4G` (OpenJDK 25); Ferrite: release LTO `ferrite-server --headless`.
- **Same client, two loads.** The release `ferrite-bench --cli N` external client ran `N=100` and `N=400` bots with 5 ms stagger, 10 s settle and a 30 s walk (one small random movement and `client_tick_end` per second). The `client_tick_end` packet was added to the external client path so vanilla-family servers accept repeated movement; Ferrite ignores it.
- **What is measured.** Join time is per bot from TCP connect to play-ready as seen by the client harness. Peak RSS is `VmHWM` and CPU is `/proc/<pid>/stat` utime+stime divided by wall time (boot excluded from CPU; boot time recorded separately). Throughput is bytes received by all bots divided by total elapsed bot-run time (join/settle plus walk). Bot processes run outside the measured server process.
- **Not measured / limits.** One run per server per load point on a shared host; JVM startup/JIT warmup is not included in join time (boot happens first), but JIT warmup during the 100/400-bot run is. No server-side TPS/MSPT probe is used for non-Ferrite servers. Join latency is not identical to a real client's loading screen: JVM servers generate/send more chunks before the play-ready packet. Folia 400-bot run did not finish joining: connections timed out and the harness aborted. These are fresh 2026-12-20 numbers, not tuned best-case configs. With 100 bots, p99 is the 99th of 100 samples (the second slowest bot), so it sits close to max; with 400 bots it is the 396th of 400. The full report lists p50/p90/p99/max.

#### Architecture & Feature Comparison

| Dimension | **Ferrite v1.2.17** | Paper 26.3 | Folia 26.3 | Purpur 26.3 | Leaf 26.3 |
|---|---|---|---|---|---|
| **Language & Runtime** | **Pure Rust** (`mimalloc`, zero GC) | Java (HotSpot JVM) | Java (HotSpot JVM) | Java (HotSpot JVM) | Java (HotSpot JVM) |
| **Tick Threading** | **Folia-style parallel regions** + lock-free handoff | Single main tick thread | Regionized multithreading | Single main tick thread | Single main tick thread |
| **External 100-bot join p50 / peak RSS** | **4.8 ms / 442 MiB** | 2,222 ms / 1,658 MiB | 5,375 ms / 1,582 MiB | 2,011 ms / 1,624 MiB | 2,117 ms / 1,621 MiB |
| **External 400-bot join p50 / peak RSS** | **8.7 ms / 658 MiB** | 10,525 ms / 2,549 MiB | DNF | 11,077 ms / 2,408 MiB | 8,668 ms / 3,164 MiB |
| **Worldgen Parity** | **Bit-exact 26.3** (`7f1092f91dd440a0`), pure Rust (**614.0 ch/s** at 12T) | Vanilla JVM | Vanilla JVM | Vanilla JVM | Vanilla JVM |
| **Chunk Fan-out** | **Zero-copy `SharedFramedBytes`** + TLS `encode_to_arc` | Per-connection / netty | Per-connection / netty | Per-connection / netty | Per-connection / netty |
| **Storage Format** | **`.fworld` v4** (incremental zstd/LZ4 + xxh32) & Anvil | Anvil (`.mca`) | Anvil (`.mca`) | Anvil (`.mca`) | Anvil (`.mca`) |
| **Plugin Ecosystem** | **Dual-path**: Embedded JVM (`.jar`) + auto `.jar` → **Rust C-ABI v2** | Bukkit / Spigot / Paper `.jar` | Folia-compatible `.jar` | Bukkit / Spigot / Paper `.jar` | Paper-compatible `.jar` |
| **Operations & UI** | **Tauri 2 Windows App**, Prometheus `/metrics`, RCON, `/profile` | CLI + Spark | CLI + Spark | CLI + Spark | CLI + Spark |

The like-for-like numbers are from the fresh 2026-12-20 same-host external run (clean worlds, view-distance 8, seed 0, same bot client, one run per load point); see [Performance](#compared-with-paper-folia-purpur-and-leaf) for method and limits. JVM servers ran `-Xms1G -Xmx4G`.

<details>
<summary><b>Full release matrix</b> — all 13 bot scenarios, v1.2.17</summary>

<br>

| Scenario | Average | p99 | Peak RSS | Threads | Join p50 / p99 | CPU |
|---|---:|---:|---:|---:|---:|---:|
| **800 bots · Fixture view 10** | 7.83 ms | 14.50 ms | 870 MiB | 81 | 2.2 / 18 ms | 735% |
| 400 bots · Fixture view 10 | 6.55 ms | 16.60 ms | 564 MiB | 80 | 2.1 / 11 ms | 708% |
| 800 bots · Fixture view 6 | 5.48 ms | 10.77 ms | 973 MiB | 80 | 2.2 / 16 ms | 715% |
| 200 bots · Fixture view 16 | 5.03 ms | 9.03 ms | 468 MiB | 77 | 2.8 / 16 ms | 320% |
| 1,000 bots · Fixture view 2 | 4.46 ms | 9.54 ms | 861 MiB | 74 | 2.4 / 19 ms | 671% |
| 400 bots · forceload ×10 | 4.07 ms | 13.79 ms | 521 MiB | 80 | 2.0 / 7 ms | 490% |
| 400 bots · Fixture view 6 | 4.05 ms | 12.52 ms | 508 MiB | 78 | 2.1 / 9 ms | 495% |
| 800 bots · standing still | 3.99 ms | 15.96 ms | 687 MiB | 80 | 2.2 / 16 ms | 196% |
| 400 bots · 1 ms join storm | 2.31 ms | 9.47 ms | 371 MiB | 88 | 2.2 / 10 ms | 418% |
| 400 bots · Fixture view 2 | 2.25 ms | 9.71 ms | 360 MiB | 73 | 2.0 / 10 ms | 396% |
| 400 bots · Superflat | 1.18 ms | 7.13 ms | 277 MiB | 84 | 1.9 / 7 ms | 393% |
| 100 bots · Fixture view 2 | 0.81 ms | 1.87 ms | 182 MiB | 65 | 2.0 / 4 ms | 39% |
| 100 bots · Superflat | 0.35 ms | 1.20 ms | 140 MiB | 65 | 1.9 / 3 ms | 31% |

</details>

<details>
<summary><b>Microbenchmarks and worldgen notes</b> — v1.2.17 release LTO</summary>

<br>

| Workload | v1.2.17 |
|---|---:|
| Overworld scaling 1–12 threads (`worldgen_bench`) | 1T 101.3, 2T 193.5, 3T 277.5, 4T 370.4, 5T 444.0, 6T 519.8, 7T 537.1, 8T 552.9, 9T 568.2, 10T 582.6, 11T 599.4, 12T 614.0 cps; 6.06× at 12T, 50.5% efficiency, p50/p99 at 12T 17.29/37.44 ms |
| Nether / End at 12 threads | 890.3 / 4,030.0 cps |
| Terrain only, 64 chunks | median 1.456 ms/chunk (5 runs: 1.4507, 1.4558, 1.4708, 1.4754, 1.4561), hash `7f1092f91dd440a0` |
| `worldgen_hash` md5 | `cfa1b6d3c337f6f4e3f4da6f0afdd3de` |

Earlier storage, SLP, pregen and fan-out microbenchmarks are archived under [`docs/perf/`](docs/perf/README.md) and are not carried into the v1.2.17 tables.

</details>

### Previous benchmarks

Earlier reports are reference links only; no old values are reused above: [v1.2.16](docs/perf/v1.2.16/README.md), [v1.2.15](docs/perf/v1.2.15/README.md), [v1.2.14](docs/perf/v1.2.14/README.md), [v1.2.13](docs/perf/v1.2.13/README.md), [v1.2.12](docs/perf/v1.2.12/README.md), [v1.2.9](docs/perf/v1.2.9/README.md), [v1.2.5](docs/perf/v1.2.5/README.md), [v1.2.3](docs/perf/v1.2.3/README.md), [v1.2.2](docs/perf/v1.2.2/README.md), [v1.2.1](docs/perf/v1.2.1/README.md), [v1.2.0](docs/perf/v1.2.0/README.md), and the archived 1.1.x and comparison notes under [`docs/perf/`](docs/perf/README.md).

---

## Why Ferrite is faster

Fresh same-host external run (2026-12-20, Ferrite v1.2.17 release LTO vs Paper 26.3, Folia 26.3, Purpur 26.3 and Leaf 26.3; clean worlds, view-distance 8, seed 0, 100 and 400 bots, one run per load point). No older snapshot is mixed into this section; method and limits are in [Performance](#compared-with-paper-folia-purpur-and-leaf).

### The evidence, reason by reason

| # | Claim | v1.2.17 measurement | Reason (code location) |
|---|---|---|---|
| 1 | Joins stay fast under load | 100 bots join p50 **4.8 ms** vs Paper 2,222 ms · Folia 5,375 ms · Purpur 2,011 ms · Leaf 2,117 ms. 400 bots: **8.7 ms** vs Paper 10,525 ms · Purpur 11,077 ms · Leaf 8,668 ms · Folia DNF | Rust server has no JIT warmup; accepts are cheap and the client harness sees play-ready quickly. Join definition differs from a real client's loading screen; JVM servers do more chunk work before that packet. |
| 2 | Small memory footprint | External peak RSS at 100 bots: **442 MiB** vs Paper 1,658, Folia 1,582, Purpur 1,624, Leaf 1,621 MiB. At 400 bots: **658 MiB** vs Paper 2,549 and 2,408 / 3,164 MiB (Purpur/Leaf) | Native binary with `mimalloc`, lazy registry tables, no JVM heap. JVMs ran with `-Xms1G -Xmx4G`, so part of their RSS is configured heap. |
| 3 | Tick stays inside budget | 800 bots/view 10: **7.83 ms average, 14.50 ms p99, max 34.2 ms, 0 ticks over 50 ms**; 1,000 bots/view 2: 4.46 ms average, 9.54 ms p99; 200 bots/view 16: 5.03 ms average, 9.03 ms p99 | Regionized parallel ticking means a busy area does not hold one global tick lock (`ferrite-region` scheduler, region-owned entities/fluids/redstone). In-process numbers include bot client CPU; no cross-server MSPT claim is made. |
| 4 | Server CPU stays modest in the external test | 400-bot server process average CPU: **47%** vs Paper 432%, Folia DNF, Purpur 444%, Leaf 429%; 100-bot: **29%** vs Paper 259%, Folia 233%, Purpur 269%, Leaf 258%. In-process matrix 800/view 10 reports 735% including bot clients | Native threads, no GC/JIT threads, batched shared packet encoding. CPU is measured as process utime+stime over wall time in the external run; it is bursty during joins and this is not a per-core saturation profile. |
| 5 | Worldgen is pure Rust and parallel | 12 threads **614.0 chunks/s** (1 thread 101.3; 6.06×, 50.5% efficiency), Nether 890.3 cps, End 4,030.0 cps, terrain 1.456 ms/chunk, bit-identical hash `7f1092f91dd440a0` | Chunk generation is plain Rust with dense feature tiles, fused density tables, memoized bounds/structure starts and SIMD-batched noise. No other-server worldgen numbers exist in this repo, so no comparison is made. |

### Where Ferrite is not better

- **Worldgen is below target.** The 1,000 chunks/s goal is not reached: 614.0 Overworld chunks/s on 12 threads, 6.06× over one thread (50.5% efficiency). At one thread, p50 is 9.03 ms and p99 17.36 ms per chunk.
- **No tick-time or TPS win over Paper/Purpur/Leaf/Folia is claimed in this run.** The external comparison measures join, server RSS/CPU and received throughput only; it has no server-side TPS/MSPT probe for the JVM servers. Tick times in this README are Ferrite's in-process matrix.
- **Join latency has definition limits.** The harness stops the join timer at the first play-ready packet, which is not the same as a client's loading screen; JVM servers generate and stream more chunks before that point. Folia 400-bot run did not complete joining (timed out connections); Paper 400 joined much more slowly than Ferrite and its p99 reached 20,257 ms.
- **CPU measurement is average-only and shared-host.** Process CPU is averaged over the run (boot excluded), not peak per-core utilization; the matrix host load ranged 1.4–9.8. A host with fewer cores or memory still limits how much the parallel scheduler can exploit.
- **Single run per comparison point.** The 2026-12-20 comparison is one fresh run per server per bot load (100 and 400), not a tuned A/B; JVM flags were fixed at `-Xms1G -Xmx4G` and no server was tuned beyond the recorded settings.
- **Plugin coverage is partial.** The embedded JVM host covers 100% of non-NMS methods across 10 core Bukkit/Paper API classes, not the whole ecosystem; NMS plugins are out of scope.
- **The desktop app is Windows only.** There is no Linux desktop GUI; Linux runs `--headless`.
- Sources: [v1.2.17 report](docs/perf/v1.2.17/README.md), [metrics.json](docs/perf/v1.2.17/metrics.json), and raw logs in `docs/perf/v1.2.17/raw/`. Earlier reports are link-only under [Previous benchmarks](#previous-benchmarks).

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
| [`docs/perf/v1.2.17/README.md`](docs/perf/v1.2.17/README.md) | `v1.2.17` 릴리스 LTO 전체 매트릭스: 13개 봇 시나리오, 월드젠 1~12스레드·전 차원, 지형 5회, Paper/Folia/Purpur/Leaf 동일 호스트 100/400봇 비교 |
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
