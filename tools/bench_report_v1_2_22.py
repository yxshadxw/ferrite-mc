#!/usr/bin/env python3
"""Collect the v1.2.22 and v1.2.21 logs under docs/perf/v1.2.22/ into metrics.json.

Inputs:
  raw/full/reps/*.log, raw/full/reps-1221/*.log   bot matrix, alternating runs
  raw/compare/*.{meta,out,mspt}                   external-server comparison
  worldgen-1222-*.csv, worldgen-1221-*.csv        worldgen_bench, alternating runs
"""
from __future__ import annotations

import csv
import json
import re
import statistics
from pathlib import Path

import bench_metrics_v1_2_20 as base

OUT = base.ROOT / "docs" / "perf" / "v1.2.22"
base.OUT = OUT
med = statistics.median


def matrix(folder: str) -> dict:
    rows = {}
    for suffix, *meta in base.SCENARIOS:
        paths = sorted((OUT / "raw" / "full" / folder).glob(f"{suffix}-r*.log"))
        if not paths:
            raise SystemExit(f"{folder}: no logs for {suffix}")
        row = base.median_run([base.parse_scenario(suffix, meta, p) for p in paths])
        row["runs"] = len(paths)
        row.pop("stages", None)
        rows[suffix] = row
    return rows


def compare() -> list:
    runs: dict[tuple[str, int], list[dict]] = {}
    for meta_path in sorted((OUT / "raw" / "compare").glob("*.meta")):
        meta = dict(line.split("=", 1) for line in meta_path.read_text().splitlines())
        text = meta_path.with_suffix(".out").read_text(errors="replace")
        join = re.search(r"external bot join time: n=(\d+), p50=([\d.]+) ms, p90=[\d.]+ ms, p99=([\d.]+) ms", text)
        done = re.search(r"DONE: bots=\d+, elapsed_s=[\d.]+, throughput=([\d.]+) MiB/s", text)
        mspt_path = meta_path.with_suffix(".mspt")
        mspt = [float(x) for x in mspt_path.read_text().split()] if mspt_path.exists() else []
        wall = float(meta["wall_s"])
        ticks = float(meta["ticks_after"]) - float(meta["ticks_before"])
        row = {
            "status": meta["status"] if done else "failed",
            "bootS": float(meta["boot_s"]),
            "joinN": int(join.group(1)) if join else 0,
            "joinP50": float(join.group(2)) if join else None,
            "joinP99": float(join.group(3)) if join else None,
            "rssPeakMb": float(meta["rss_peak_kb"]) / 1024,
            "cpuPct": ticks / float(meta["clk_tck"]) / wall * 100,
            "tickP99Worst": max(mspt) if mspt else None,
        }
        runs.setdefault((meta["server"], int(meta["bots"])), []).append(row)

    out = []
    for (server, bots), rows in sorted(runs.items()):
        ok = [r for r in rows if r["status"] == "ok"]
        entry = {"server": server, "bots": bots, "runs": len(rows), "ok": len(ok)}
        for key in ("bootS", "joinP50", "joinP99", "rssPeakMb", "cpuPct", "tickP99Worst"):
            values = [r[key] for r in ok if r[key] is not None]
            entry[key] = round(med(values), 2) if values else None
            if key == "tickP99Worst" and values:
                entry["tickP99Range"] = [round(min(values), 2), round(max(values), 2)]
        out.append(entry)
    return out


def worldgen(version: str) -> dict:
    rows = []
    for path in sorted(OUT.glob(f"worldgen-{version}-*.csv")):
        rows += list(csv.DictReader(path.open()))
    if not rows:
        raise SystemExit(f"no worldgen csv for {version}")
    scaling, dims = {}, {}
    for row in rows:
        if row["section"] == "scaling":
            scaling.setdefault(int(row["threads"]), []).append(float(row["cps"]))
        else:
            dims.setdefault(row["dimension"], {}).setdefault(int(row["threads"]), []).append(float(row["cps"]))
    return {
        "scaling": {t: round(med(v), 1) for t, v in sorted(scaling.items())},
        "dimensions": {d: {t: round(med(v), 1) for t, v in sorted(by.items())} for d, by in dims.items()},
    }


def main() -> None:
    metrics = {
        "version": "1.2.22",
        "baseline": "1.2.21",
        "matrix": {"new": matrix("reps"), "base": matrix("reps-1221")},
        "compare": compare(),
        "worldgen": {"new": worldgen("1222"), "base": worldgen("1221")},
    }
    (OUT / "metrics.json").write_text(json.dumps(metrics, indent=2) + "\n")
    for key, new in metrics["matrix"]["new"].items():
        old = metrics["matrix"]["base"][key]
        print(key, " ".join(f"{f}={old[f]}->{new[f]}" for f in
              ("avgMspt", "p99Mspt", "joinP50", "joinP99", "rssPeakMb", "cpuPct")))
    for row in metrics["compare"]:
        print(row)
    print(json.dumps(metrics["worldgen"]))


if __name__ == "__main__":
    main()
