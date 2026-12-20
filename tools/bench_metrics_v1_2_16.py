#!/usr/bin/env python3
"""Build docs/perf/v1.2.16/metrics.json from the 1.2.16 benchmark logs.

Reads:
  docs/perf/v1.2.16/raw/full/reps/*.log   (13-scenario matrix, 2-3 repeats per scenario)
  docs/perf/v1.2.16/worldgen-1216.csv
  docs/perf/v1.2.16/slp-1216.log
  docs/perf/v1.2.16/flush-1216.log
Writes docs/perf/v1.2.16/metrics.json, keeping the 1.2.1 scenario schema and
adding the microbenchmark sections plus the per-scenario detail fields.
"""

from __future__ import annotations

import csv
import json
import re
import statistics
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "docs" / "perf" / "v1.2.16"
PREV = ROOT / "docs" / "perf" / "v1.2.14" / "metrics.json"

# suffix -> (world, bots, server view, client view, still, stagger ms, forceload, label)
SCENARIOS = [
    ("sf100", "superflat", 100, 2, 10, False, 2, None, "100 bots · superflat"),
    ("sf400", "superflat", 400, 2, 10, False, 2, None, "400 bots · superflat"),
    ("fix100", "fixture", 100, 2, 2, False, 2, None, "100 bots · fixture · view 2"),
    ("fix400v2", "fixture", 400, 2, 2, False, 5, None, "400 bots · fixture · view 2"),
    ("fix400v6", "fixture", 400, 6, 6, False, 5, None, "400 bots · fixture · view 6"),
    ("fix800v6", "fixture", 800, 6, 6, False, 5, None, "800 bots · fixture · view 6"),
    ("fix400v10", "fixture", 400, 10, 10, False, 5, None, "400 bots · fixture · view 10"),
    ("fix800v10", "fixture", 800, 10, 10, False, 5, None, "800 bots · fixture · view 10"),
    ("fix200v16", "fixture", 200, 16, 16, False, 5, None, "200 bots · fixture · view 16"),
    ("fix1000v2", "fixture", 1000, 2, 2, False, 5, None, "1,000 bots · fixture · view 2"),
    ("storm", "fixture", 400, 2, 2, False, 1, None, "400 bots · 1 ms join storm"),
    ("still", "fixture", 800, 6, 6, True, 5, None, "800 bots · standing still"),
    ("forceload", "fixture", 400, 6, 6, False, 5, 10, "400 bots · 10 forceloaded chunks"),
]

EXTRA_800V10: list[str] = []


def fnum(kv: dict[str, str], key: str) -> float:
    return float(kv[key])


def scenario_logs(suffix: str) -> list[Path]:
    reps = sorted((OUT / "raw" / "full" / "reps").glob(f"{suffix}-r*.log"))
    if reps:
        return reps
    return [OUT / "raw" / "full" / f"{suffix}.log"]


def parse_scenario(suffix: str, meta, path: Path | None = None) -> dict:
    world, bots, server_view, client_view, still, stagger, forceload, label = meta
    pid = f"v1216-{suffix}"
    if path is None:
        path = scenario_logs(suffix)[0]
    text = path.read_text()

    start = re.search(r"start (\S+) load=([\d.]+)", text)
    if not start:
        raise SystemExit(f"{suffix}: missing start line")

    summary = re.search(r"^(?:superflat|fixture): bots=.*$", text, re.M)
    if not summary:
        raise SystemExit(f"{suffix}: missing summary line")
    kv = dict(re.findall(r"(\w+)=([-\d.]+%?)", summary.group(0)))

    workload = re.search(
        r"bots=(\d+), joined=(\d+)/(\d+), walked_to_deadline=(\d+)/(\d+).*?elapsed_s=([\d.]+)",
        text,
    )
    if not workload:
        raise SystemExit(f"{suffix}: missing workload line")

    join = re.search(
        r"bot join time: n=(\d+), p50=([\d.]+) ms, p90=([\d.]+) ms, p99=([\d.]+) ms, max=([\d.]+) ms",
        text,
    )
    if not join:
        raise SystemExit(f"{suffix}: missing join time")
    phase = re.search(
        r"join phase: region ticks=(\d+), p50=([\d.]+) ms, p90=([\d.]+) ms, p99=([\d.]+) ms, max=([\d.]+) ms",
        text,
    )
    duration = re.search(r"join phase duration: ([\d.]+) s, ([\d.]+) joins/s", text)
    lateness = re.search(
        r"runtime timer lateness, walk: n=(\d+), p50=([\d.]+) ms, p90=([\d.]+) ms, "
        r"p99=([\d.]+) ms, max=([\d.]+) ms",
        text,
    )
    storm_lateness = re.search(
        r"runtime timer lateness, join storm: n=(\d+), p50=([\d.]+) ms, p90=([\d.]+) ms, "
        r"p99=([\d.]+) ms, max=([\d.]+) ms",
        text,
    )
    keepalive = re.search(
        r"keepalive rtt \(smoothed per player, server-measured\): n=(\d+), p50=([\d.]+) ms, "
        r"p90=([\d.]+) ms, p99=([\d.]+) ms, max=([\d.]+) ms",
        text,
    )

    stages = []
    for line in text.splitlines():
        m = re.match(
            r"^ {2}(\S+)\s+([\d.]+) ms\s+([\d.]+)% of tick\s+(\d+) calls\s+([\d.]+) ms self$",
            line,
        )
        if m:
            stages.append(
                {
                    "scope": m.group(1),
                    "totalMs": round(float(m.group(2)), 3),
                    "pctTick": round(float(m.group(3)), 1),
                    "calls": int(m.group(4)),
                    "selfMs": round(float(m.group(5)), 3),
                }
            )
    stages.sort(key=lambda s: s["selfMs"], reverse=True)
    stages = stages[:12]

    elapsed = float(workload.group(6))
    received_mb = fnum(kv, "received_mb")
    kib_per_bot = fnum(kv, "received_kib_per_bot")

    return {
        "id": pid,
        "label": label,
        "note": "single run",
        "bots": bots,
        "world": world,
        "serverView": server_view,
        "clientView": client_view,
        "still": still,
        "staggerMs": stagger,
        "forceload": forceload,
        "joined": int(workload.group(2)),
        "walked": int(workload.group(4)),
        "elapsedS": round(elapsed, 1),
        "hostCpus": 12,
        "threads": int(kv["threads"]),
        "joinP50": round(float(join.group(2)), 3),
        "joinP90": round(float(join.group(3)), 3),
        "joinP99": round(float(join.group(4)), 3),
        "joinMax": round(float(join.group(5)), 3),
        "joinPhaseP99": round(float(phase.group(4)), 3) if phase else 0.0,
        "joinsPerSec": round(float(duration.group(2)), 1) if duration else 0.0,
        "avgMspt": round(fnum(kv, "avg_mspt"), 3),
        "p50Mspt": round(fnum(kv, "p50_mspt"), 3),
        "p90Mspt": round(fnum(kv, "p90_mspt"), 3),
        "p99Mspt": round(fnum(kv, "p99_mspt"), 3),
        "p99_9Mspt": round(fnum(kv, "p99_9_mspt"), 3),
        "maxMspt": round(float(re.search(r"p99_9=([\d.]+), max=([\d.]+)", text).group(2)), 3),
        "tickSamples": int(kv["samples"]),
        "tickOver50Ms": int(kv["tick_over_50ms"]),
        "tickOver100Ms": int(kv["tick_over_100ms"]),
        "tickBudgetPct": round(fnum(kv, "tick_budget_pct"), 1),
        "rssMb": round(fnum(kv, "rss_mb"), 1),
        "rssPeakMb": round(fnum(kv, "rss_peak_mb"), 1),
        "rssGrowthMb": round(fnum(kv, "rss_growth_mb"), 1),
        "cpuPct": round(fnum(kv, "cpu_percent"), 1),
        "cpuSeconds": round(fnum(kv, "cpu_seconds"), 1),
        "cpuPerBot": round(fnum(kv, "cpu_per_bot"), 1),
        "cacheHit": round(float(kv["cache_hit_rate"].rstrip("%")), 1),
        "encodes": int(kv["encodes"]),
        "lookups": int(kv["lookups"]),
        "receivedMiB": round(received_mb, 2),
        "kibPerBot": round(kib_per_bot, 1),
        "mibPerBotS": round(fnum(kv, "received_mib_per_bot_s"), 3),
        "throughput": round(received_mb / elapsed, 2),
        "kibPerSecPerBot": round(kib_per_bot / elapsed, 1),
        "walkLatenessP50": round(float(lateness.group(2)), 3) if lateness else 0.0,
        "walkLatenessP90": round(float(lateness.group(3)), 3) if lateness else 0.0,
        "walkLatenessP99": round(float(lateness.group(4)), 3) if lateness else 0.0,
        "walkLatenessMax": round(float(lateness.group(5)), 3) if lateness else 0.0,
        "stormLatenessP99": round(float(storm_lateness.group(4)), 3) if storm_lateness else 0.0,
        "keepaliveP50": round(float(keepalive.group(2)), 3) if keepalive else 0.0,
        "keepaliveP99": round(float(keepalive.group(4)), 3) if keepalive else 0.0,
        "load": [float(start.group(2))],
        "raw": str(path.relative_to(OUT)).replace("\\", "/"),
        "stages": stages,
    }


MEDIAN_FIELDS = {
    "joined": 0, "walked": 0, "elapsedS": 1, "threads": 0,
    "joinP50": 3, "joinP90": 3, "joinP99": 3, "joinMax": 3,
    "joinPhaseP99": 3, "joinsPerSec": 1,
    "avgMspt": 3, "p50Mspt": 3, "p90Mspt": 3, "p99Mspt": 3, "p99_9Mspt": 3, "maxMspt": 3,
    "tickSamples": 0, "tickOver50Ms": 0, "tickOver100Ms": 0, "tickBudgetPct": 1,
    "rssMb": 1, "rssPeakMb": 1, "rssGrowthMb": 1,
    "cpuPct": 1, "cpuSeconds": 1, "cpuPerBot": 1,
    "cacheHit": 1, "encodes": 0, "lookups": 0,
    "receivedMiB": 2, "kibPerBot": 1, "mibPerBotS": 3, "throughput": 2, "kibPerSecPerBot": 1,
    "walkLatenessP50": 3, "walkLatenessP90": 3, "walkLatenessP99": 3, "walkLatenessMax": 3,
    "stormLatenessP99": 3, "keepaliveP50": 3, "keepaliveP99": 3,
}


def median_run(parsed: list[dict]) -> dict:
    """Median of each numeric metric across runs; details from the median-avg run."""
    by_avg = sorted(parsed, key=lambda row: row["avgMspt"])
    cur = dict(by_avg[len(by_avg) // 2])
    for field, digits in MEDIAN_FIELDS.items():
        value = statistics.median(row[field] for row in parsed)
        cur[field] = int(round(value)) if digits == 0 else round(value, digits)
    cur["load"] = sorted(row["load"][0] for row in parsed)
    return cur


def parse_extra_800v10() -> list[dict]:
    rows = []
    for path in scenario_logs("fix800v10") + [
        OUT / "raw" / "full" / f"{suffix}.log" for suffix in EXTRA_800V10
        if (OUT / "raw" / "full" / f"{suffix}.log").exists()
    ]:
        text = path.read_text()
        start = re.search(r"start (\S+) load=([\d.]+)", text)
        summary = re.search(r"^fixture: bots=.*$", text, re.M)
        kv = dict(re.findall(r"(\w+)=([-\d.]+%?)", summary.group(0)))
        rows.append(
            {
                "log": str(path.relative_to(OUT)).replace("\\", "/"),
                "avgMspt": round(fnum(kv, "avg_mspt"), 3),
                "p99Mspt": round(fnum(kv, "p99_mspt"), 3),
                "p99_9Mspt": round(fnum(kv, "p99_9_mspt"), 3),
                "rssPeakMb": round(fnum(kv, "rss_peak_mb"), 1),
                "cpuPct": round(fnum(kv, "cpu_percent"), 1),
                "load": float(start.group(2)),
            }
        )
    return rows


def parse_worldgen() -> dict:
    rows = list(csv.DictReader((OUT / "worldgen-1216.csv").open()))
    scaling: dict[int, list[dict]] = {}
    dims: dict[tuple[str, int], list[dict]] = {}
    for row in rows:
        if row["section"] == "scaling":
            scaling.setdefault(int(row["threads"]), []).append(row)
        else:
            dims.setdefault((row["dimension"], int(row["threads"])), []).append(row)

    base = statistics.median(float(r["cps"]) for r in scaling[1])
    out_scaling = []
    for threads in sorted(scaling):
        reps = scaling[threads]
        cps = statistics.median(float(r["cps"]) for r in reps)
        speedup = cps / base
        out_scaling.append(
            {
                "threads": threads,
                "cps": round(cps, 1),
                "min": round(min(float(r["cps"]) for r in reps), 1),
                "max": round(max(float(r["cps"]) for r in reps), 1),
                "speedup": round(speedup, 2),
                "efficiency": round(speedup / threads * 100, 1),
                "p50": round(statistics.median(float(r["p50_ms"]) for r in reps), 2),
                "p99": round(statistics.median(float(r["p99_ms"]) for r in reps), 2),
            }
        )

    order = ["Overworld", "Nether", "End"]
    names = sorted({d for d, _ in dims}, key=lambda d: order.index(d) if d in order else 99)
    dimensions = []
    for name in names:
        entry: dict = {"dimension": name}
        for threads in (1, 4, 12):
            reps = dims.get((name, threads))
            if not reps:
                continue
            cps = statistics.median(float(r["cps"]) for r in reps)
            entry[str(threads)] = {
                "dimension": name,
                "threads": threads,
                "cps": round(cps, 1),
                "min": round(min(float(r["cps"]) for r in reps), 1),
                "max": round(max(float(r["cps"]) for r in reps), 1),
                "msPerChunk": round(1000 / cps, 3),
                "p99": round(statistics.median(float(r["p99_ms"]) for r in reps), 2),
            }
        dimensions.append(entry)
    return {"scaling": out_scaling, "dimensions": dimensions}


def parse_slp() -> dict:
    text = (OUT / "slp-122.log").read_text()
    out = {}
    for name in ("sequential", "pipelined"):
        section = text.split(f"=== SLP {name} ===")[1]
        m = re.search(
            r"SLP c=1: n=(\d+), elapsed=([\d.]+) s, throughput=([\d.]+)/s, mean=([\d.]+) us",
            section,
        )
        if not m:
            raise SystemExit(f"slp-{name}: unparsable")
        out[name] = {
            "n": int(m.group(1)),
            "elapsedS": float(m.group(2)),
            "rps": float(m.group(3)),
            "meanUs": float(m.group(4)),
        }
    return out


def parse_flush() -> tuple[dict, dict]:
    text = (OUT / "flush-122.log").read_text()
    anvil = {}
    for key, label in [
        ("anvilSerialZlibMs", "Anvil 1-region serial (Zlib)"),
        ("anvilSerialLz4Ms", "Anvil 1-region serial (LZ4)"),
        ("anvilParallelZlibMs", "Anvil 4-region parallel (Zlib)"),
        ("anvilParallelLz4Ms", "Anvil 4-region parallel (LZ4)"),
    ]:
        m = re.search(re.escape(label) + r"\s*:\s*([\d.]+) ms", text)
        if not m:
            raise SystemExit(f"flush: missing {label}")
        anvil[key] = float(m.group(1))

    fworld = {}
    for name in ("Zstd", "LZ4", "Zlib", "Gzip", "None"):
        m = re.search(
            rf"fworld FWRD v3 \({name}\s*\) full save\s*:\s*([\d.]+) ms .*?"
            rf"incr \(4/64 dirty\):\s*([\d.]+) ms \| cold load: ([\d.]+) ms \| "
            rf"full decode: ([\d.]+) ms \| size: (\d+) B",
            text,
        )
        if not m:
            raise SystemExit(f"flush: missing fworld {name}")
        fworld[name.lower()] = {
            "fullMs": float(m.group(1)),
            "incrMs": float(m.group(2)),
            "coldMs": float(m.group(3)),
            "decodeMs": float(m.group(4)),
            "sizeB": int(m.group(5)),
        }

    fan = re.search(
        r"per-socket zlib ([\d.]+) ms -> SharedFrame ([\d.]+) ms \(([\d.]+)x speedup\)", text
    )
    raw = re.search(r"\((\d+) B raw\)", text)
    hm = re.search(
        r"Chunk::recompute_heightmaps.*?: ([\d.]+) ms total \(([\d.]+) us/chunk\)", text
    )
    ray = re.search(r"raycast_shapes.*?: ([\d.]+) ms total \(([\d.]+) ns/ray\)", text)
    if not (fan and raw and hm and ray):
        raise SystemExit("flush: unparsable hotpath section")
    hotpath = {
        "fanout": {
            "rawBytes": int(raw.group(1)),
            "zlibMs": float(fan.group(1)),
            "sharedMs": float(fan.group(2)),
            "speedup": float(fan.group(3)),
        },
        "heightmaps": {"ms": float(hm.group(1)), "usPerChunk": float(hm.group(2))},
        "raycasts": {"ms": float(ray.group(1)), "nsPerRay": float(ray.group(2))},
    }
    return {**anvil, "fworld": fworld}, hotpath


def delta(cur: dict, prev: dict) -> dict:
    keys = ["avgMspt", "p99Mspt", "rssPeakMb", "joinP50", "joinP99", "throughput"]
    out = {}
    for key in keys:
        old = prev[key]
        out[key] = round((cur[key] - old) / old * 100, 1) if old else 0.0
    return out


def main() -> None:
    prev = json.loads(PREV.read_text())
    prev_by_suffix = {s["id"].removeprefix("v1214-"): s for s in prev["scenarios"]}
    prev_suffix: dict[str, str] = {}

    scenarios = []
    loads = []
    for suffix, *meta in SCENARIOS:
        paths = scenario_logs(suffix)
        parsed = [parse_scenario(suffix, meta, path) for path in paths]
        cur = median_run(parsed)
        cur["note"] = f"per-metric median of {len(parsed)} runs"
        old = prev_by_suffix[prev_suffix.get(suffix, suffix)]
        cur["deltaVs1214"] = delta(cur, old)
        scenarios.append(cur)
        for path in paths:
            text = path.read_text()
            loads.extend(float(x) for x in re.findall(r"load=([\d.]+)", text))

    extra = parse_extra_800v10()
    storage, hotpath, slp = prev["storage"], prev["hotpath"], prev["slp"]

    terrain_runs = []
    terrain_hash = ""
    terrain_path = OUT / "terrain-1216.log"
    if terrain_path.exists():
        for m in re.finditer(r"terrain\+surface: ([\d.]+) us/chunk \(best of 5, 64 chunks\), hash (\w+)", terrain_path.read_text()):
            terrain_runs.append(float(m.group(1)))
            terrain_hash = m.group(2)
    compare = []
    for meta_path in sorted((OUT / "raw" / "compare").glob("*.meta")):
        meta = dict(line.split("=", 1) for line in meta_path.read_text().splitlines() if "=" in line)
        out_path = meta_path.with_suffix(".out")
        text = out_path.read_text() if out_path.exists() else ""
        join = re.search(r"external bot join time: n=(\d+), p50=([\d.]+) ms, p90=([\d.]+) ms, p99=([\d.]+) ms, max=([\d.]+) ms", text)
        done = re.search(r"DONE: bots=(\d+), elapsed_s=([\d.]+), throughput=([\d.]+) MiB/s", text)
        wall = float(meta.get("wall_s", 0) or 0)
        ticks = float(meta.get("ticks_after", 0) or 0) - float(meta.get("ticks_before", 0) or 0)
        clk = float(meta.get("clk_tck", 100) or 100)
        compare.append({
            "server": meta.get("server"),
            "bots": int(meta.get("bots", 0) or 0),
            "status": meta.get("status"),
            "bootS": float(meta.get("boot_s", 0) or 0),
            "wallS": wall,
            "joinN": int(join.group(1)) if join else 0,
            "joinP50": float(join.group(2)) if join else 0.0,
            "joinP90": float(join.group(3)) if join else 0.0,
            "joinP99": float(join.group(4)) if join else 0.0,
            "joinMax": float(join.group(5)) if join else 0.0,
            "walkElapsedS": float(done.group(2)) if done else 0.0,
            "throughputMiBs": float(done.group(3)) if done else 0.0,
            "rssReadyMb": round(float(meta.get("rss_ready_kb", 0) or 0) / 1024, 1),
            "rssPeakMb": round(float(meta.get("rss_peak_kb", 0) or 0) / 1024, 1),
            "cpuPct": round(ticks / clk / wall * 100, 1) if wall > 0 else 0.0,
        })
    metrics = {
        "version": "1.2.16",
        "generatedAt": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "host": prev["host"],
        "session": {
            "date": "2026-12-20",
            "tree": "Ferrite 1.2.16 release tree: dense feature tiles, fused ore-vein density tables, memoized density bounds and structure starts, batched climate/noise lookups, surface rule specializations, tick/entity/fluid hot-path tightening",
            "note": "rerun on an otherwise idle host (recorded 1-min load at start includes decay from the previous in-process bot run); per-metric median of 2 runs (3 for 800/view 10)",
            "loadMin": round(min(loads), 2),
            "loadMax": round(max(loads), 2),
        },
        "scenarios": scenarios,
        "extra800v10": extra,
        "worldgen": parse_worldgen(),
        "terrain": {"runsUs": terrain_runs, "medianUs": round(statistics.median(terrain_runs), 1) if terrain_runs else 0.0, "hash": terrain_hash},
        "comparison": compare,
        "slp": slp,
        "storage": storage,
        "hotpath": hotpath,
    }
    (OUT / "metrics.json").write_text(json.dumps(metrics, indent=2) + "\n")
    print(f"wrote {OUT / 'metrics.json'}")
    for s in scenarios:
        d = s.get("deltaVs1214", {})
        print(
            f"{s['id']:16} avg={s['avgMspt']:7.3f} p99={s['p99Mspt']:7.3f} "
            f"rss={s['rssPeakMb']:7.1f} joinp99={s['joinP99']:8.3f} "
            f"dAvg={d.get('avgMspt',0):+6.1f}% dP99={d.get('p99Mspt',0):+6.1f}%"
        )


if __name__ == "__main__":
    main()
