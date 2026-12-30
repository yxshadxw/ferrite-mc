#!/usr/bin/env python3
"""Collect the v1.3.0 and v1.2.23 logs under docs/perf/v1.3.0/ into metrics.json.

Inputs:
  raw/full/reps/*.log, raw/full/reps-1223/*.log   bot matrix, alternating runs
  raw/compare/*.{meta,out,mspt,region}            external-server comparison
  raw/load/summary.txt                            printed summary of tools/external_load.py
  worldgen-1300-*.csv, worldgen-1223-*.csv        worldgen_bench, alternating runs
"""
from __future__ import annotations

import json
import re
import statistics

import bench_report_v1_2_22 as base

OUT = base.base.ROOT / "docs" / "perf" / "v1.3.0"
base.OUT = OUT
base.base.OUT = OUT
med = statistics.median


def regions() -> dict:
    """Median over the runs of the highest average and p99 of the slowest region in each run."""
    runs: dict[str, list[tuple[float, float]]] = {}
    for path in sorted((OUT / "raw" / "compare").glob("*.region")):
        meta = dict(line.split("=", 1) for line in path.with_suffix(".meta").read_text().splitlines())
        rows = [tuple(map(float, line.split())) for line in path.read_text().splitlines()]
        if rows and meta["status"] == "ok":
            runs.setdefault(f"{meta['server']}-{meta['bots']}", []).append(
                (max(r[0] for r in rows), max(r[1] for r in rows)))
    return {key: {"avgWorst": round(med(a for a, _ in rows), 2), "p99Worst": round(med(p for _, p in rows), 2)}
            for key, rows in runs.items()}


def load() -> list[dict]:
    path = OUT / "raw" / "load" / "summary.txt"
    pattern = (r"^(\w+) (\d+) (candidate|baseline) (.+): n=(\d+) median=([\d.]+) range=([\d.]+)\.\.([\d.]+)$")
    return [{"scenario": m[1], "bots": int(m[2]), "version": {"candidate": "1.3.0", "baseline": "1.2.23"}[m[3]],
             "metric": m[4], "runs": int(m[5]), "median": float(m[6]), "low": float(m[7]), "high": float(m[8])}
            for m in re.finditer(pattern, path.read_text(), re.M)] if path.exists() else []


def main() -> None:
    metrics = {
        "version": "1.3.0",
        "baseline": "1.2.23",
        "matrix": {"new": base.matrix("reps"), "base": base.matrix("reps-1223")},
        "compare": base.compare(),
        "regions": regions(),
        "load": load(),
        "worldgen": {"new": base.worldgen("1300"), "base": base.worldgen("1223")},
    }
    (OUT / "metrics.json").write_text(json.dumps(metrics, indent=2) + "\n")
    for key, new in metrics["matrix"]["new"].items():
        old = metrics["matrix"]["base"][key]
        print(key, " ".join(f"{f}={old[f]}->{new[f]}" for f in
              ("avgMspt", "p99Mspt", "joinP50", "joinP99", "rssPeakMb", "cpuPct")))
    for row in metrics["compare"]:
        print(row)
    print(json.dumps(metrics["regions"]))
    print(json.dumps(metrics["worldgen"]))


if __name__ == "__main__":
    main()
