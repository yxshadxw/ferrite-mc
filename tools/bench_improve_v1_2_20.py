#!/usr/bin/env python3
"""Chart v1.2.20 against v1.2.19 from both metrics.json files.

Each bar is a "times better" ratio: new/old for throughput, old/new for time and memory,
so a bar to the right of 1.0 is an improvement and one to the left is a regression.
"""
from __future__ import annotations

import json
from pathlib import Path

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt

ROOT = Path(__file__).resolve().parent.parent
PERF = ROOT / "docs" / "perf"


def load(ver: str) -> dict:
    return json.loads((PERF / ver / "metrics.json").read_text())


def rows(old: dict, new: dict) -> list[tuple[str, float, float, bool]]:
    """(label, old value, new value, higher_is_better)"""

    def scen(m, key):
        return next(s for s in m["scenarios"] if s["id"].split("-", 1)[1] == key)

    def ext(m, bots):
        return next(c for c in m["comparison"] if c["server"] == "ferrite" and c["bots"] == bots)

    def gen(m, threads):
        return next(r for r in m["worldgen"]["scaling"] if r["threads"] == threads)["cps"]

    def dim(m, name):
        return next(d for d in m["worldgen"]["dimensions"] if d["dimension"] == name)["12"]["cps"]

    out = [
        ("End worldgen, 12T (cps)", dim(old, "End"), dim(new, "End"), True),
        ("Nether worldgen, 12T (cps)", dim(old, "Nether"), dim(new, "Nether"), True),
        ("Overworld worldgen, 1T (cps)", gen(old, 1), gen(new, 1), True),
        ("Overworld worldgen, 12T (cps)", gen(old, 12), gen(new, 12), True),
        ("External join p50, 100 bots (ms)", ext(old, 100)["joinP50"], ext(new, 100)["joinP50"], False),
    ]
    for key, label in (("fix200v16", "200 bots view 16"), ("fix1000v2", "1,000 bots view 2"), ("fix800v10", "800 bots view 10")):
        out.append((f"Avg tick, {label} (ms)", scen(old, key)["avgMspt"], scen(new, key)["avgMspt"], False))
        out.append((f"p99 tick, {label} (ms)", scen(old, key)["p99Mspt"], scen(new, key)["p99Mspt"], False))
    out += [
        ("Terrain+surface (µs/chunk)", old["terrain"]["medianUs"], new["terrain"]["medianUs"], False),
        ("External join p50, 400 bots (ms)", ext(old, 400)["joinP50"], ext(new, 400)["joinP50"], False),
        ("External peak RSS, 100 bots (MiB)", ext(old, 100)["rssPeakMb"], ext(new, 100)["rssPeakMb"], False),
        ("External peak RSS, 400 bots (MiB)", ext(old, 400)["rssPeakMb"], ext(new, 400)["rssPeakMb"], False),
    ]
    return out


def main() -> None:
    data = rows(load("v1.2.19"), load("v1.2.20"))
    ratios = [(n / o if up else o / n) for _, o, n, up in data]
    order = sorted(range(len(data)), key=lambda i: ratios[i])
    plt.rcParams.update({"font.family": "DejaVu Sans", "font.size": 11})
    fig, ax = plt.subplots(figsize=(11, 7.6), dpi=200)
    for y, i in enumerate(order):
        label, old, new, _ = data[i]
        r = ratios[i]
        color = "#047857" if r >= 1 else "#c2410c"
        ax.barh(y, r - 1, left=1, color=color, height=0.68)
        text = f"{r:.2f}×   {old:,.1f} → {new:,.1f}"
        ax.text(max(r, 1) * 1.04, y, text, va="center", fontsize=9.5, color="#111827")
    ax.set_yticks(range(len(order)), [data[i][0] for i in order])
    ax.set_xscale("log")
    ax.set_xlim(0.55, 14)
    ticks = [0.6, 0.8, 1, 1.5, 2, 3, 5, 7]
    ax.set_xticks(ticks, [f"{t:g}×" for t in ticks])
    ax.minorticks_off()
    ax.axvline(1, color="#111827", linewidth=1)
    for side in ("top", "right", "left"):
        ax.spines[side].set_visible(False)
    ax.tick_params(axis="y", length=0)
    ax.set_title("Ferrite v1.2.19 → v1.2.20: right of 1× is better, left is worse", loc="left", fontsize=14, pad=14)
    fig.text(0.01, 0.01, "Two sessions on a shared 12-vCPU Xeon 8358 at different host load; not a paired A/B run.", fontsize=9, color="#4b5563")
    fig.tight_layout(rect=(0, 0.03, 1, 1))
    out = PERF / "v1.2.20" / "improvement.png"
    fig.savefig(out)
    print(f"wrote {out.relative_to(ROOT)}")
    for i in reversed(order):
        label, old, new, _ = data[i]
        print(f"{ratios[i]:.2f}x\t{label}\t{old:.1f} -> {new:.1f}")


if __name__ == "__main__":
    main()
