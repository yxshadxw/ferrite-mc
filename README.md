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
  <a href="#at-a-glance">At a glance</a> ·
  <a href="#whats-new-in-1220">What changed</a> ·
  <a href="#pros-and-cons">Pros & cons</a> ·
  <a href="#comparison">Comparison</a> ·
  <a href="#benchmarks">Benchmarks</a> ·
  <a href="#quick-start--deployment">Quick Start</a> ·
  <a href="#the-windows-app">Windows App</a> ·
  <a href="#architecture">Architecture</a> ·
  <a href="docs/README.md">Docs</a> ·
  <a href="README.ko.md">한국어</a>
</p>

</div>

> [!NOTE]
> **Ferrite** is an unofficial **Minecraft Java 26.3 (protocol 777)** server written from scratch in Rust.
> The world is split into independent regions that tick in parallel (Folia-style), and vanilla behaviour
> is driven by data extracted from the official 26.3 server jar. No Mojang code or assets are shipped.

## At a glance

| ⚡ Boot | 👥 800 bots, view 10 | 🌍 Worldgen, 12 threads | 🚪 Join p50, 100 bots |
|:---:|:---:|:---:|:---:|
| **1 s** | **9.08 ms** per tick | **1,072** chunks/s | **2.8 ms** |
| Paper: 11 s | budget is 50 ms | 1 thread: 182 | Paper: 2,278 ms |

**Good fit if** you want a lightweight, fast-starting 26.3 server and can live without NMS plugins.
**Not yet a fit if** you depend on NMS plugins, need a Linux GUI, or require behaviour proven identical to vanilla in every corner.

## What's new in 1.2.20

| Area | Change |
|---|---|
| 🌍 Worldgen | Generates the same blocks as vanilla 26.3; Nether/End terrain is built once per chunk |
| 🧱 Blocks | Fences, panes and walls connect like vanilla; attached blocks can stand on glass |
| 🔴 Redstone | Wires are powered on glass and stay powered; each wire network is computed once per tick |
| 📦 Chunks | Chunk packets are encoded only when a viewer asks |
| 📌 Forceload | Forced chunks load with nobody online |
| 🛠️ Release | Linux server builds use PGO by default |

Details: [release notes](docs/release-notes-v1.2.20.md).

### Performance change, 1.2.19 → 1.2.20

Both versions were run alternately on the same host with the **same bot client** (medians). ⚪ marks differences within 8%, which is run-to-run noise.

<p align="center">
  <img src="docs/perf/v1.2.20/improvement.png" alt="Ratio chart of 1.2.20 against 1.2.19: faster worldgen, similar tick time, more memory" width="100%">
</p>

| Metric | 1.2.19 | 1.2.20 | Change |
|---|---:|---:|:---:|
| End worldgen, 12T (cps) | 3,919 | **30,232** | 🟢 +671% |
| Nether worldgen, 12T (cps) | 887 | **2,884** | 🟢 +225% |
| Overworld worldgen, 1T (cps) | 100 | **183** | 🟢 +82% |
| Overworld worldgen, 12T (cps) | 600 | **1,073** | 🟢 +79% |
| Join p50, 100 bots (ms) | 4.32 | **2.92** | 🟢 -32% |
| Join p99, 100 bots (ms) | 97 | **17.30** | 🟢 -82% |
| Join p99, 400 bots (ms) | 145 | **124** | 🟢 -14% |
| Avg tick, 800 bots view 10 (ms) | 8.79 | **8.88** | ⚪ +1% |
| p99 tick, 800 bots view 10 (ms) | 17.24 | **18.44** | ⚪ +7% |
| Avg tick, 800 bots view 6 (ms) | 5.32 | **5.40** | ⚪ +2% |
| Avg tick, 1,000 bots view 2 (ms) | 4.93 | **4.68** | ⚪ -5% |
| Terrain+surface (µs/chunk) | 1,462 | **1,641** | 🔴 +12% |
| Join p50, 400 bots (ms) | 3.85 | **9.92** | 🔴 +158% |
| Server CPU, 100 bots (%) | 31 | **39** | 🔴 +26% |
| Server CPU, 400 bots (%) | 47 | **56** | 🔴 +19% |
| Server peak RSS, 100 bots (MiB) | 457 | **656** | 🔴 +44% |
| Server peak RSS, 400 bots (MiB) | 695 | **877** | 🔴 +26% |

In short: worldgen is much faster and tick time is unchanged. Server memory and CPU, 400-bot join p50 and terrain generation got worse.

> [!NOTE]
> About half of the extra memory was waste in the terrain cache and is fixed on `main` (656 → 567 MiB at 100 bots, 877 → 790 MiB at 400). The published 1.2.20 binaries do not include the fix yet.
> Tick and CPU figures in the older 1.2.19 report used the previous bot client and cannot be compared with the 1.2.20 report.

## Pros and cons

### ✅ Pros

| Strength | Evidence | Why |
|---|---|---|
| Starts almost instantly | Boot 1.0 s vs 10–11 s for the Java servers | Native binary, no JVM or JIT warm-up |
| Fast joins | 100 bots p50 2.8 ms vs 2,212 ms or more | Cheap accept path, shared chunk packets |
| Small footprint | 676 MiB vs 1,635+ MiB at 100 bots | No JVM heap, lazy registry tables |
| Parallel ticking | 0 ticks over 50 ms at 800 bots | Folia-style regions, no global tick lock |
| Fast worldgen | 1,072 Overworld chunks/s on 12 threads | Pure Rust, SIMD noise, memoised structure lookups |
| Two plugin paths | Paper/Spigot/Folia `.jar` on an embedded JVM, or auto-converted native Rust | 100% of non-NMS methods on 10 core Bukkit/Paper API classes |
| Operations built in | Windows app, `/profile` flamegraphs, Prometheus, RCON, Velocity/Bungee | One binary |

### ❌ Cons

| Weakness | Detail |
|---|---|
| Memory went up in 1.2.20 | Server peak RSS 457 → 656 MiB at 100 bots; 567 MiB with the fix on `main` |
| 400-bot join p50 got slower | 3.85 → 9.92 ms (p99 improved); cause not yet known |
| Worldgen scaling flattens | 5.9× on 12 threads (49% efficiency) |
| NMS plugins do not run | Plugin coverage is partial, not the whole ecosystem |
| GUI is Windows only | Linux runs `--headless` |
| Client checks still manual | Live 26.3 client visual checks are pending ([checklist](docs/manual-checklist.md)) |
| Unofficial and young | Not affiliated with Mojang; back up worlds before relying on it |

## Comparison

### Measured on the same host

Same machine, fresh worlds, view distance 8, seed 0, same bot client, one run per point. JVMs ran with `-Xms1G -Xmx4G`.
Join is p50 / p99 in ms, RSS in MiB, CPU is the server process average.

| Server | Boot | Join, 100 | RSS, 100 | CPU, 100 | Join, 400 | RSS, 400 | CPU, 400 |
|---|---:|---:|---:|---:|---:|---:|---:|
| **Ferrite 1.2.20** | 1.0 s | **2.8 / 18** | 676 | 40% | **10.8 / 165** | 904 | 59% |
| Paper 26.3 | 11.1 s | 2,278 / 2,456 | 1,654 | 264% | 11,498 / 21,389 | 2,443 | 452% |
| Folia 26.3 | 10.1 s | 5,363 / 9,466 | 1,635 | 229% | DNF | DNF | DNF |
| Purpur 26.3 | 11.1 s | 2,293 / 2,507 | 1,693 | 268% | 10,853 / 18,553 | 3,200 | 438% |
| Leaf 26.3 | 11.1 s | 2,212 / 2,408 | 1,674 | 258% | 6,357 / 17,231 | 3,382 | 430% |

<p align="center">
  <img src="docs/perf/v1.2.20/compare-bukkit.png" alt="Ferrite 1.2.20 against Paper, Folia, Purpur and Leaf at 100 and 400 bots" width="100%">
</p>

> [!WARNING]
> This is not a tuned A/B test. It does **not** measure server-side TPS/MSPT for the Java servers, so no tick-time win over them is claimed.
> "Join" ends at the first play-ready packet, and Java servers send more chunks before that. Folia did not finish joining 400 bots (DNF).

### Features

| | **Ferrite** | Paper | Folia | Purpur / Leaf |
|---|---|---|---|---|
| Language | Rust, no GC | Java | Java | Java |
| Ticking | Parallel regions | Single main thread | Parallel regions | Single main thread |
| World storage | `.fworld` v4 and Anvil | Anvil | Anvil | Anvil |
| Bukkit plugins | Partial (non-NMS) | Full | Folia-aware only | Full (Paper-compatible) |
| Vanilla maturity | Reimplementation, still verifying | Mature | Mature | Mature |
| Admin UI | Windows app + console | Console | Console | Console |

## Benchmarks

**Setup:** shared 12-vCPU Xeon 8358, 62 GiB RAM, release LTO build, 2026-12-26, 1-minute load 0.5–5.39.
Bot figures are medians of 2 runs (3 for 800 / view 10). In this matrix the server and bot clients share a process, so RSS and CPU include the bots.
Full report: [v1.2.20](docs/perf/v1.2.20/README.md) · raw data: [metrics.json](docs/perf/v1.2.20/metrics.json) · logs: `docs/perf/v1.2.20/raw/`.

### All 13 bot scenarios

| Scenario | Average ms | p99 ms | Peak RSS MiB | CPU |
|---|---:|---:|---:|---:|
| 800 bots · view 10 | 9.08 | 17.89 | 974 | 333% |
| 800 bots · view 6 | 5.77 | 13.09 | 906 | 250% |
| 400 bots · view 10 | 5.46 | 10.56 | 551 | 136% |
| 1,000 bots · view 2 | 4.71 | 9.95 | 829 | 275% |
| 200 bots · view 16 | 4.58 | 8.25 | 455 | 81% |
| 400 bots · view 6 | 3.29 | 8.44 | 504 | 92% |
| 800 bots · standing still | 3.27 | 5.93 | 691 | 94% |
| 400 bots · forceload ×10 | 3.26 | 7.61 | 534 | 93% |
| 400 bots · view 2 | 1.78 | 4.18 | 365 | 62% |
| 400 bots · 1 ms join storm | 1.72 | 4.13 | 350 | 64% |
| 400 bots · superflat | 0.78 | 1.90 | 274 | 47% |
| 100 bots · view 2 | 0.74 | 1.76 | 175 | 15% |
| 100 bots · superflat | 0.28 | 0.62 | 136 | 10% |

<details>
<summary><b>Charts: tick time, join latency, resources, tick stages</b></summary>
<br>

<p align="center">
  <img src="docs/perf/v1.2.20/latency-tail.png" alt="Average and p99 tick time for 13 scenarios" width="100%">
</p>
<p align="center">
  <img src="docs/perf/v1.2.20/bench-join.png" alt="Join latency p50 and p99" width="100%">
</p>
<p align="center">
  <img src="docs/perf/v1.2.20/bench-resources.png" alt="Peak RSS and CPU" width="100%">
</p>
<p align="center">
  <img src="docs/perf/v1.2.20/bench-stages.png" alt="Top tick stages at 800 bots view 10" width="100%">
</p>

</details>

### Worldgen

| Chunks/s | 1 thread | 4 threads | 12 threads |
|---|---:|---:|---:|
| Overworld | 179 | 644 | 1,024 |
| Nether | 442 | 1,747 | 2,886 |
| End | 5,095 | 18,593 | 27,636 |

> Worldgen figures come from two separate `worldgen_bench` runs, each a median: the per-dimension table above (128 chunks × 3 reps) measures Overworld at 179.3 / 644.3 / 1,023.8 cps, while the Overworld scaling table below (256 chunks × 5 reps) measures 182.0 / 635.1 / 1,071.7 cps.

<p align="center">
  <img src="docs/perf/v1.2.20/bench-worldgen.png" alt="Worldgen thread scaling and per-dimension throughput" width="100%">
</p>

<details>
<summary><b>Overworld scaling, 1–12 threads (256 chunks × 5 reps)</b></summary>
<br>

| Threads | Chunks/s | Speed-up | Efficiency | p50 ms | p99 ms |
|---:|---:|---:|---:|---:|---:|
| 1 | 182.0 | 1.00× | 100% | 5.05 | 11.85 |
| 2 | 344.5 | 1.89× | 95% | 5.33 | 11.75 |
| 3 | 502.8 | 2.76× | 92% | 5.47 | 12.11 |
| 4 | 635.1 | 3.49× | 87% | 5.70 | 14.26 |
| 5 | 797.5 | 4.38× | 88% | 5.66 | 12.40 |
| 6 | 922.1 | 5.07× | 84% | 5.90 | 14.02 |
| 7 | 931.1 | 5.12× | 73% | 6.63 | 15.48 |
| 8 | 954.6 | 5.24× | 66% | 7.77 | 17.14 |
| 9 | 1,007.1 | 5.53× | 62% | 8.40 | 18.37 |
| 10 | 1,040.6 | 5.72× | 57% | 8.86 | 21.04 |
| 11 | 1,013.8 | 5.57× | 51% | 9.57 | 23.50 |
| 12 | 1,071.7 | 5.89× | 49% | 9.85 | 21.86 |

</details>

Terrain+surface only: **1.637 ms/chunk** (median of 5), hash `33a9ff429848d85d`; `worldgen_hash` md5 `d6066ba9b363437855e3f96cc4832be3`.
Both hashes differ from 1.2.19 because the generated blocks were changed to match vanilla.

### Reproduce

```sh
source tools/env.sh
export FERRITE_VANILLA_ROOT=$PWD/vanilla/26.3/generated
cargo build --release -p ferrite-bench --bin ferrite-bench -p ferrite-server --bin ferrite-server
tools/bench_matrix_v1_2_20.sh docs/perf/v1.2.20/raw/full/reps
cargo run --release -p ferrite-server --example worldgen_bench -- docs/perf/v1.2.20/worldgen-1220.csv
tools/bench_compare_v1_2_20.sh docs/perf/v1.2.20/raw/compare
python3 tools/bench_metrics_v1_2_20.py && python3 tools/bench_charts_v1_2_20.py && python3 tools/bench_improve_v1_2_20.py
```

Earlier reports: [v1.2.19](docs/perf/v1.2.19/README.md) · [v1.2.18](docs/perf/v1.2.18/README.md) · [v1.2.17](docs/perf/v1.2.17/README.md) · [v1.2.16](docs/perf/v1.2.16/README.md) · [v1.2.15](docs/perf/v1.2.15/README.md) · [v1.2.14](docs/perf/v1.2.14/README.md) · [v1.2.13](docs/perf/v1.2.13/README.md) · [v1.2.12](docs/perf/v1.2.12/README.md) · [v1.2.9](docs/perf/v1.2.9/README.md) · [v1.2.5](docs/perf/v1.2.5/README.md).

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

Documentation: [index](docs/README.md) · [configuration](docs/CONFIG.md) · [commands](docs/COMMANDS-STATUS.md) · [optimisation log](docs/OPTIMIZATIONS.md) · [backlog](docs/BACKLOG.md) · [benchmark archive](docs/perf/README.md)

---

## Legal

Ferrite does **not** distribute Mojang code or assets. Vanilla data is extracted locally from the
official server jar into `vanilla/` (gitignored). Minecraft is a trademark of Mojang Studios;
Ferrite is an unofficial project and is not affiliated with Mojang or Microsoft.

Licensed under **GPL-3.0-or-later** ([`LICENSE`](LICENSE)). Third-party attributions are listed in
[`NOTICE.md`](NOTICE.md).
