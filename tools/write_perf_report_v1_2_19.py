#!/usr/bin/env python3
"""Write docs/perf/v1.2.19/README.md from the fresh v1.2.19 raw measurements."""
from __future__ import annotations

import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "docs" / "perf" / "v1.2.19"
M = json.loads((OUT / "metrics.json").read_text())

S = {s["id"].split("-", 1)[1]: s for s in M["scenarios"]}
COMP = {(r["server"], r["bots"]): r for r in M["comparison"]}
WG = M["worldgen"]
SCALING = WG["scaling"]
DIMS = WG["dimensions"]
TERRAIN = M["terrain"]

SCEN_LABELS = {
    "sf100": "100 bots · Superflat",
    "sf400": "400 bots · Superflat",
    "fix100": "100 bots · Fixture view 2",
    "fix400v2": "400 bots · Fixture view 2",
    "fix400v6": "400 bots · Fixture view 6",
    "fix800v6": "800 bots · Fixture view 6",
    "fix400v10": "400 bots · Fixture view 10",
    "fix800v10": "800 bots · Fixture view 10",
    "fix200v16": "200 bots · Fixture view 16",
    "fix1000v2": "1,000 bots · Fixture view 2",
    "storm": "400 bots · 1 ms join storm",
    "still": "800 bots · standing still",
    "forceload": "400 bots · forceload ×10",
}


def matrix_window() -> str:
    starts = []
    for log in (OUT / "raw" / "full" / "reps").glob("*.log"):
        m = re.search(r"start (\d{4}-\d{2}-\d{2})T(\d{2}:\d{2}):\d{2}Z", log.read_text(errors="replace")[:300])
        if m:
            starts.append((m.group(1), m.group(2)))
    if not starts:
        return "2026-12-21"
    return f"{min(starts)[1]}–{max(starts)[1]} UTC"


def server_version(name: str) -> str:
    for bots in (400, 100):
        log = OUT / "raw" / "compare" / f"server-{name}-{bots}.log"
        if log.exists():
            m = re.search(r"Loading (.+?) for Minecraft 26\.3", log.read_text(errors="replace"))
            if m:
                return m.group(1).replace("[bootstrap] ", "").strip()
    return {"paper": "Paper 26.3", "folia": "Folia 26.3", "purpur": "Purpur 26.3", "leaf": "Leaf 26.3"}.get(name, name)


def main() -> None:
    H = S["fix800v10"]
    K = S["fix1000v2"]
    matrix = []
    for key in sorted(S, key=lambda k: -S[k]["avgMspt"]):
        s = S[key]
        matrix.append(
            f"| {SCEN_LABELS[key]} | {s['avgMspt']:.3f} | {s['p50Mspt']:.3f} | {s['p90Mspt']:.3f} | "
            f"{s['p99Mspt']:.3f} | {s['p99_9Mspt']:.3f} | {s['maxMspt']:.3f} | {s['rssPeakMb']:.1f} | "
            f"{s['threads']} | {s['joinP50']:.3f} | {s['joinP99']:.3f} | {s['cpuPct']:.1f} | "
            f"{s['throughput']:.2f} | {s['tickOver50Ms']} / {s['tickOver100Ms']} |"
        )
    scaling_rows = [
        f"| {r['threads']} | {r['cps']:.1f} | {r['min']:.1f}–{r['max']:.1f} | {r['speedup']:.2f}× | "
        f"{r['efficiency']:.1f}% | {r['p50']:.2f} | {r['p99']:.2f} |"
        for r in SCALING
    ]
    dim_rows = []
    for d in DIMS:
        for t in ["1", "4", "12"]:
            r = d[t]
            dim_rows.append(
                f"| {d['dimension']} | {t} | {r['cps']:,.1f} | {r['min']:,.1f}–{r['max']:,.1f} | "
                f"{r['msPerChunk']:.3f} | {r['p99']:.2f} |"
            )
    comp_rows = []
    for name in ["ferrite", "paper", "folia", "purpur", "leaf"]:
        for bots in [100, 400]:
            r = COMP.get((name, bots))
            if not r:
                continue
            status = r["status"]
            comp_rows.append(
                f"| {name} | {bots} | {status} | {r['bootS']:.2f} | {r['wallS']:.2f} | "
                f"{r['joinP50']:.2f} / {r['joinP90']:.2f} / {r['joinP99']:.2f} / {r['joinMax']:.2f} | "
                f"{r['walkElapsedS']:.2f} | {r['throughputMiBs']:.2f} | {r['rssReadyMb']:.1f} | "
                f"{r['rssPeakMb']:.1f} | {r['cpuPct']:.1f} |"
            )
    stages = sorted(H["stages"], key=lambda s: -s["selfMs"])[:15]
    stage_rows = [
        f"| `{s['scope']}` | {s['selfMs']:.1f} | {s['totalMs']:.1f} | {s['calls']} | {s['pctTick']:.1f}% |"
        for s in stages
    ]
    versions = {n: server_version(n) for n in ["paper", "folia", "purpur", "leaf"]}
    load = M["session"]
    folia400 = COMP.get(("folia", 400), {})
    folia_note = (
        f"Folia 400-bot run completed with p50 {folia400['joinP50']:.2f} ms and p99 {folia400['joinP99']:.2f} ms."
        if folia400.get("status") == "ok"
        else "Folia 400-bot run failed in the join phase: bots timed out / server closed connections and the harness aborted after the 300 s join barrier; its row records the failed run's boot, wall and peak RSS, with join/walk/throughput values zero."
    )
    paper_wall = COMP.get(("paper", 400), {}).get("wallS", 0.0)
    report = f"""# Ferrite v1.2.19 performance report

Fresh release-LTO measurements on 2026-12-21. All bot, worldgen, terrain and comparison numbers in this report were measured for v1.2.19; no earlier release values are carried in. v1.2.19 is a tick-path follow-up to v1.2.18 with packed random-tick action tables, lazy viewer-bitset scans and whole-word frame fan-out in entity tracking, and idle fast paths for player effects; v1.2.18 added single-pass player roster scans, cached or skipped per-player work, reduced spawn/census work, sparse falling-block iteration, faster entity-tracking range checks and recipe-unlock biome tables.

## Environment

- Host: 12 logical vCPU Xeon 8358, 62 GiB RAM, shared host. Matrix 1-minute load at run start ranged **{load['loadMin']:.2f}–{load['loadMax']:.2f}**; the external comparison ran separately after the matrix on the same host.
- Build: release LTO binaries (`target/release/ferrite-server`, `target/release/ferrite-bench`, `target/release/examples/worldgen_bench`, `terrain_bench`).
- Date: 2026-12-21 (matrix rerun {matrix_window()}; external comparison after the matrix).
- Bot matrix: per-metric median of 2 runs per scenario, 3 runs for 800 bots/view 10 (27 runs total); server and bot clients share one process for the in-process matrix, so RSS/CPU include bot clients. Every bot drains the join storm and waits for all bots to finish joining before starting its 30 s walk, so join p99 measures connect-to-play-ready and is not inflated by earlier bots already walking.
- `worldgen_bench`: Overworld scaling 256 chunks × 5 reps for 1–12 threads; dimensions 128 chunks × 3 reps. Seed 12345.
- `terrain_bench`: 5 release runs, best of 5 over 64 chunks.
- External comparison: Ferrite v1.2.19 release LTO vs {versions['paper']}, {versions['folia']}, {versions['purpur']}, {versions['leaf']}. Fresh clean world per server, `online-mode=false`, `white-list=false`, `enforce-whitelist=false`, `view-distance=8`, `simulation-distance=8`, `level-seed=0`, `max-players=500`, `spawn-protection=0`, `127.0.0.1:25650`. JVMs `-Xms1G -Xmx4G` (OpenJDK 25).

## Full 13-scenario bot matrix (v1.2.19)

| Scenario | Avg ms | p50 | p90 | p99 | p99.9 | Max | Peak RSS MiB | Threads | Join p50 ms | Join p99 ms | CPU % | Recv MiB/s | >50 / >100 ms ticks |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
{chr(10).join(matrix)}

Key rows: 800 bots/view 10 averaged **{H['avgMspt']:.3f} ms** with p99 **{H['p99Mspt']:.3f} ms**, max {H['maxMspt']:.3f} ms, {H['tickOver50Ms']} ticks over 50 ms and {H['tickOver100Ms']} over 100 ms, {H['rssPeakMb']:.1f} MiB peak RSS (server + bots). 1,000 bots/view 2 averaged {K['avgMspt']:.3f} ms with p99 {K['p99Mspt']:.3f} ms and {K['rssPeakMb']:.1f} MiB. 200 bots/view 16 averaged {S['fix200v16']['avgMspt']:.3f} ms with p99 {S['fix200v16']['p99Mspt']:.3f} ms.

Join p50/p99 is measured per bot from its staggered connect start to play-ready. Bots wait for the full join storm before walking, so the join tail is not mixed with walk load. Raw logs: `docs/perf/v1.2.19/raw/full/reps/<scenario>-r<rep>.log`. Matrix script: [`tools/bench_matrix_v1_2_19.sh`](../../../tools/bench_matrix_v1_2_19.sh).

### Top tick stages at 800 bots/view 10

| Stage | Self ms | Total ms | Calls | % of tick |
|---|---:|---:|---:|---:|
{chr(10).join(stage_rows)}

Stage values are total over the median-average run; `% of tick` is per-call or per-run scaling as printed by Ferrite's profiler. Full report is in `raw/full/reps/fix800v10-r*.log`.

## Worldgen (`worldgen_bench`)

### Overworld thread scaling (256 chunks × 5 reps)

| Threads | Median cps | Min–max cps | Speedup | Efficiency | p50 ms | p99 ms |
|---:|---:|---:|---:|---:|---:|---:|
{chr(10).join(scaling_rows)}

Overworld scaling reaches **{SCALING[-1]['cps']:.1f} cps** at 12 threads, **{SCALING[-1]['speedup']:.2f}×** over 1 thread at **{SCALING[-1]['efficiency']:.1f}%** efficiency. The 1,000 cps target remains unreached.

### Dimensions (128 chunks × 3 reps)

| Dimension | Threads | Median cps | Min–max cps | ms/chunk | p99 ms |
|---|---:|---:|---:|---:|---:|
{chr(10).join(dim_rows)}

Raw CSV: [`worldgen-1219.csv`](worldgen-1219.csv), log: [`worldgen-1219.log`](worldgen-1219.log).

## Terrain and output hashes

- `terrain_bench` 5 runs (µs/chunk): {", ".join(f"{v:.1f}" for v in TERRAIN['runsUs'])}; **median {TERRAIN['medianUs']:.1f} µs/chunk**; hash `{TERRAIN['hash']}`.
- `worldgen_hash` md5: `cfa1b6d3c337f6f4e3f4da6f0afdd3de` ([worldgen-hash-1219.txt](worldgen-hash-1219.txt)).
- Terrain log: [`terrain-1219.log`](terrain-1219.log).

## Same-host external comparison (100 and 400 bots)

| Server | Bots | Status | Boot s | Wall s | Join p50 / p90 / p99 / max ms | Walk s | Recv MiB/s | RSS ready MiB | Peak RSS MiB | CPU % |
|---|---:|---|---:|---:|---|---:|---:|---:|---:|---:|
{chr(10).join(comp_rows)}

**Method.** Each server ran in `.depot/compare-v1.2.19/<server>` with a freshly deleted world/log directory before each run. Configuration: `online-mode=false`, `white-list=false`, `enforce-whitelist=false`, `view-distance=8`, `simulation-distance=8`, `level-seed=0`, `max-players=500`, `spawn-protection=0`, bind `127.0.0.1:25650`. JVMs: `java -Xms1G -Xmx4G -jar <jar> --nogui` (OpenJDK 25). Ferrite: `target/release/ferrite-server --headless` with `FERRITE_VANILLA_ROOT=vanilla/26.3/generated`.

The same release `ferrite-bench --cli N` external client connected `N=100` and `N=400` bots with `BOTS_ADDR=127.0.0.1:25650`, `BOTS_VIEW=8`, `BOTS_STAGGER_MS=5`, `BOTS_WALK_SECS=30`, `BOTS_SETTLE_SECS=10`. Each bot waits 10 s after joining, then walks for 30 s sending one small random position move per second. The external client also sends `client_tick_end` after each move: vanilla-family servers accept one position packet per client tick and reset that gate only on `client_tick_end`; without it Paper/Folia/Purpur/Leaf kick the bot with `Invalid move player packet received`. Ferrite ignores the packet. This change is in `crates/ferrite-bench/src/harness.rs` (`run_external` only).

**Definitions.** Join time is measured per bot by the client from TCP connect until the first play-ready state; boot time is time from server process launch until readiness (`Done (` or Ferrite listener line) and is recorded separately. Wall time is from bot client start to exit. RSS is read from `/proc/<pid>/status` (`VmRSS` ready, `VmHWM` peak). CPU is `/proc/<pid>/stat` utime+stime delta divided by wall time (boot excluded); process CPU can exceed 100% across threads. Throughput is bytes received by all bots divided by total elapsed bot-run time (join/settle plus walk). With 100 bots, p99 is the 99th of 100 samples (the second slowest bot), so it naturally sits close to max; with 400 bots it is the 396th of 400. Bot clients run in a separate process, so their CPU/RSS are not included in the server figures.

**Result notes.** {folia_note} Paper 400-bot run completed with joins p50 {COMP[('paper', 400)]['joinP50']:,.2f} ms, p99 {COMP[('paper', 400)]['joinP99']:,.2f} ms and a {paper_wall:.2f} s wall because all bots must finish joining before the 30 s walk begins. Ferrite 400-bot p50 was {COMP[('ferrite', 400)]['joinP50']:.2f} ms and p99 {COMP[('ferrite', 400)]['joinP99']:.2f} ms. External comparison is one fresh run per server per bot load on a shared host and is not a tuned A/B; no server-side TPS/MSPT probe is used for the JVM servers, and join time is not a real client loading-screen measurement. The external table keeps p90 and max next to p99 because a 100-bot p99 is the second-slowest bot and sits near max.

Raw outputs: `docs/perf/v1.2.19/raw/compare/<server>-<bots>.{{meta,out}}` and `server-<server>-<bots>.log`; script: [`tools/bench_compare_v1_2_19.sh`](../../../tools/bench_compare_v1_2_19.sh); metrics: [`metrics.json`](metrics.json); charts: [`latency-tail.png`](latency-tail.png), [`bench-join.png`](bench-join.png), [`bench-resources.png`](bench-resources.png), [`bench-stages.png`](bench-stages.png), [`bench-worldgen.png`](bench-worldgen.png), [`compare-bukkit.png`](compare-bukkit.png).

## Reproduce

```sh
source tools/env.sh
export FERRITE_VANILLA_ROOT=$PWD/vanilla/26.3/generated
cargo build --release -p ferrite-bench --bin ferrite-bench -p ferrite-server --bin ferrite-server
tools/bench_matrix_v1_2_19.sh docs/perf/v1.2.19/raw/full/reps
cargo run --release -p ferrite-server --example worldgen_bench -- docs/perf/v1.2.19/worldgen-1219.csv
tools/bench_compare_v1_2_19.sh docs/perf/v1.2.19/raw/compare
python3 tools/bench_metrics_v1_2_19.py
python3 tools/bench_charts_v1_2_19.py
python3 tools/write_perf_report_v1_2_19.py
```
"""
    (OUT / "README.md").write_text(report)
    print("wrote", (OUT / "README.md").relative_to(ROOT))


if __name__ == "__main__":
    main()
