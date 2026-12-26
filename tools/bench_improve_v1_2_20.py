#!/usr/bin/env python3
"""Chart v1.2.20 against v1.2.19 from docs/perf/v1.2.20/ab-1.2.19.json.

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


def load_rows() -> list:
    """(label, 1.2.19, 1.2.20, higher_is_better) from the interleaved same-host A/B runs."""
    return json.loads((PERF / "v1.2.20" / "ab-1.2.19.json").read_text())["rows"]


def main() -> None:
    data = load_rows()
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
    fig.text(0.01, 0.01, "Interleaved runs on one shared 12-vCPU Xeon 8358; same bot client for both versions.", fontsize=9, color="#4b5563")
    fig.tight_layout(rect=(0, 0.03, 1, 1))
    out = PERF / "v1.2.20" / "improvement.png"
    fig.savefig(out)
    print(f"wrote {out.relative_to(ROOT)}")
    for i in reversed(order):
        label, old, new, _ = data[i]
        print(f"{ratios[i]:.2f}x\t{label}\t{old:.1f} -> {new:.1f}")


if __name__ == "__main__":
    main()
