#!/usr/bin/env python3
"""Render the v1.2.17 benchmark charts from docs/perf/v1.2.17/metrics.json.

Only v1.2.17 measurements are plotted (no carried-over or previous-release values).
"""
from __future__ import annotations

import json
import textwrap
from pathlib import Path

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt
import numpy as np

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "docs" / "perf" / "v1.2.17"
M = json.loads((OUT / "metrics.json").read_text())
TERRAIN = M["terrain"]

BG = "#ffffff"
INK, MUTED, RULE = "#111827", "#4b5563", "#d1d5db"
BLUE, AMBER, GRAY, GREEN = "#1d4ed8", "#c2410c", "#7b8596", "#047857"
DPI = 200
W = 11.0
F_BASE, F_TITLE, F_SUB, F_PANEL = 12, 18, 13, 14

plt.rcParams.update({
    "font.family": "DejaVu Sans", "font.size": F_BASE, "text.color": INK,
    "axes.labelcolor": MUTED, "xtick.color": MUTED, "ytick.color": INK,
    "figure.facecolor": BG, "axes.facecolor": BG, "savefig.facecolor": BG,
    "axes.unicode_minus": True,
})

LABELS = {
    "sf100": "100 · superflat",
    "sf400": "400 · superflat",
    "fix100": "100 · view 2",
    "fix400v2": "400 · view 2",
    "fix400v6": "400 · view 6",
    "fix800v6": "800 · view 6",
    "fix400v10": "400 · view 10",
    "fix800v10": "800 · view 10",
    "fix200v16": "200 · view 16",
    "fix1000v2": "1,000 · view 2",
    "storm": "400 · join storm",
    "still": "800 · standing still",
    "forceload": "400 · forceload",
}
HERO = "fix800v10"
SERVER_LABEL = {"ferrite": "Ferrite", "paper": "Paper", "folia": "Folia", "purpur": "Purpur", "leaf": "Leaf"}
SERVER_COLOR = {"ferrite": BLUE, "paper": AMBER, "folia": AMBER, "purpur": AMBER, "leaf": AMBER}


def key_of(sid: str) -> str:
    return sid.split("-", 1)[1]


def clean(ax):
    for side in ("top", "right", "bottom"):
        ax.spines[side].set_visible(False)
    ax.spines["left"].set_color(RULE)
    ax.tick_params(axis="both", length=0)


def header(fig, height, title, sub):
    fig.text(0.02, 1 - 0.20 / height, title, fontsize=F_TITLE, fontweight="bold",
             va="top", ha="left", color=INK)
    fig.text(0.02, 1 - 0.66 / height, "\n".join(textwrap.wrap(sub, 94)),
             fontsize=F_SUB, va="top", ha="left", color=MUTED)
    return 1 - 1.35 / height


def footer(fig, height, text):
    fig.text(0.02, 0.15 / height, "\n".join(textwrap.wrap(text, 122)), fontsize=10,
             color=MUTED, va="bottom", ha="left", linespacing=1.35)


def save(fig, name):
    fig.savefig(OUT / name, dpi=DPI, pad_inches=0.0)
    plt.close(fig)
    print("wrote", (OUT / name).relative_to(ROOT))


def scenario_keys():
    # order scenarios as in metrics / README table by average mspt descending
    return [key_of(s["id"]) for s in sorted(M["scenarios"], key=lambda r: -r["avgMspt"])]


def scenario_map():
    return {key_of(s["id"]): s for s in M["scenarios"]}


def bar_labels(ax, bars, values, fmt="{:.2f}", color=INK):
    for bar, v in zip(bars, values):
        ax.text(bar.get_width() * 1.015, bar.get_y() + bar.get_height() / 2, fmt.format(v),
                va="center", ha="left", fontsize=10, color=color)


def latency_tail():
    keys = scenario_keys()
    sm = scenario_map()
    avg = [sm[k]["avgMspt"] for k in keys]
    p99 = [sm[k]["p99Mspt"] for k in keys]
    height = 1.55 + 0.5 * len(keys) + 1.0
    fig, ax = plt.subplots(figsize=(W, height))
    top = header(fig, height, "v1.2.17 — average and p99 tick time across 13 scenarios",
                 f"Shared 12-vCPU Xeon 8358, release LTO build, 2026-12-20. 800 bots/view 10: "
                 f"{avg[keys.index(HERO)]:.2f} ms average, {p99[keys.index(HERO)]:.2f} ms p99. Lower is better.")
    fig.subplots_adjust(top=top - 0.03, bottom=0.9 / height, left=0.205, right=0.985)
    y = np.arange(len(keys))
    h = 0.36
    b1 = ax.barh(y - h / 2 - 0.01, avg, height=h, color=BLUE, zorder=3, label="average")
    b2 = ax.barh(y + h / 2 + 0.01, p99, height=h, color=GRAY, zorder=3, label="p99")
    topv = max(avg + p99)
    bar_labels(ax, b1, avg, "{:.2f}")
    bar_labels(ax, b2, p99, "{:.2f}")
    ax.set_xlim(0, topv * 1.16)
    ax.set_ylim(len(keys) - 0.45, -0.55)
    ax.set_yticks(y)
    ax.set_yticklabels([LABELS[k] for k in keys], fontsize=F_BASE)
    for t, k in zip(ax.get_yticklabels(), keys):
        if k == HERO:
            t.set_fontweight("bold")
    ax.set_title("Tick time (ms)", loc="left", fontsize=F_PANEL, fontweight="bold", pad=10)
    ax.legend(frameon=False, loc="lower right", bbox_to_anchor=(1.0, 1.0), ncol=2)
    clean(ax)
    footer(fig, height, "Per-metric medians: 2 runs per scenario (3 for 800/view 10); 30 s walk. "
           "Server and bots share one process, so RSS/CPU include the bot clients. "
           "Raw logs: docs/perf/v1.2.17/raw/full/reps/.")
    save(fig, "latency-tail.png")


def bench_join():
    keys = scenario_keys()
    sm = scenario_map()
    p50 = [sm[k]["joinP50"] for k in keys]
    p99 = [sm[k]["joinP99"] for k in keys]
    height = 1.55 + 0.5 * len(keys) + 1.0
    fig, ax = plt.subplots(figsize=(W, height))
    top = header(fig, height, "v1.2.17 — bot join latency across 13 scenarios",
                 "Join latency from first connect to play-ready; p50 and p99 per scenario, median runs. Lower is better.")
    fig.subplots_adjust(top=top - 0.03, bottom=0.9 / height, left=0.205, right=0.985)
    y = np.arange(len(keys))
    h = 0.36
    b1 = ax.barh(y - h / 2 - 0.01, p50, height=h, color=BLUE, zorder=3, label="join p50")
    b2 = ax.barh(y + h / 2 + 0.01, p99, height=h, color=GRAY, zorder=3, label="join p99")
    topv = max(p50 + p99)
    bar_labels(ax, b1, p50, "{:.1f}", color=INK)
    bar_labels(ax, b2, p99, "{:.1f}", color=INK)
    ax.set_xlim(0, topv * 1.16)
    ax.set_ylim(len(keys) - 0.45, -0.55)
    ax.set_yticks(y)
    ax.set_yticklabels([LABELS[k] for k in keys], fontsize=F_BASE)
    ax.set_title("Join latency (ms)", loc="left", fontsize=F_PANEL, fontweight="bold", pad=10)
    ax.legend(frameon=False, loc="lower right", bbox_to_anchor=(1.0, 1.0), ncol=2)
    clean(ax)
    footer(fig, height, "Measured by the in-process Ferrite client harness; bots wait for the full join "
           "storm before walking, and server and bots share one process. "
           "See docs/perf/v1.2.17/README.md for full tables and raw logs.")
    save(fig, "bench-join.png")


def bench_resources():
    keys = scenario_keys()
    sm = scenario_map()
    rss = [sm[k]["rssPeakMb"] for k in keys]
    cpu = [sm[k]["cpuPct"] for k in keys]
    height = 1.55 + 0.5 * len(keys) + 1.0
    fig, axes = plt.subplots(1, 2, figsize=(W, height), sharey=True)
    top = header(fig, height, "v1.2.17 — peak RSS and process CPU across 13 scenarios",
                 "Server and bot clients share one process; RSS/CPU cover both. Lower is better except where noted.")
    fig.subplots_adjust(top=top - 0.03, bottom=0.9 / height, left=0.205, right=0.985, wspace=0.10)
    y = np.arange(len(keys))
    bars = axes[0].barh(y, rss, height=0.62, color=BLUE, zorder=3)
    bar_labels(axes[0], bars, rss, "{:.0f}")
    axes[0].set_xlim(0, max(rss) * 1.20)
    axes[0].set_title("Peak RSS (MiB)", loc="left", fontsize=F_PANEL, fontweight="bold", pad=10)
    bars = axes[1].barh(y, cpu, height=0.62, color=GREEN, zorder=3)
    bar_labels(axes[1], bars, cpu, "{:.0f}")
    axes[1].set_xlim(0, max(cpu) * 1.20)
    axes[1].set_title("Process CPU (%)", loc="left", fontsize=F_PANEL, fontweight="bold", pad=10)
    for ax in axes:
        ax.set_ylim(len(keys) - 0.45, -0.55)
        clean(ax)
    axes[0].set_yticks(y)
    axes[0].set_yticklabels([LABELS[k] for k in keys], fontsize=F_BASE)
    footer(fig, height, "Measured with the release LTO in-process harness on 2026-12-20; "
           "medians of 2 runs (3 for 800/view 10).")
    save(fig, "bench-resources.png")


def bench_worldgen():
    wg = M["worldgen"]
    height = 5.6
    fig, (ax1, ax2) = plt.subplots(1, 2, figsize=(W, height), gridspec_kw={"width_ratios": [1.25, 1]})
    top = header(fig, height, "v1.2.17 — pure-Rust worldgen scaling and dimensions",
                 "Seed 12345, full RustGenerator::generate (terrain + structures + decoration), release LTO. Higher is better.")
    fig.subplots_adjust(top=top - 0.06, bottom=1.25 / height, left=0.07, right=0.985, wspace=0.22)
    sc = wg["scaling"]
    xs = [r["threads"] for r in sc]
    ys = [r["cps"] for r in sc]
    bars = ax1.bar([str(x) for x in xs], ys, color=[BLUE if x == 12 else GRAY for x in xs], zorder=3)
    bar_labels(ax1, bars, ys, "{:.0f}")
    ax1.set_ylim(0, max(ys) * 1.18)
    ax1.set_title("Overworld threads: median cps (256 chunks × 5 reps)", loc="left", fontsize=F_PANEL, fontweight="bold", pad=10)
    ax1.set_xlabel("threads")
    clean(ax1)
    dims = wg["dimensions"]
    names = [d["dimension"] for d in dims]
    threads = ["1", "4", "12"]
    x = np.arange(len(names))
    w = 0.25
    colors = [GRAY, "#60a5fa", BLUE]
    for j, t in enumerate(threads):
        vals = [d.get(t, {}).get("cps", 0.0) for d in dims]
        bars = ax2.bar(x + (j - 1) * w, vals, width=w, color=colors[j], zorder=3, label=f"{t}T")
        for b, v in zip(bars, vals):
            ax2.text(b.get_x() + b.get_width() / 2, v * 1.01, f"{v:.0f}", ha="center", va="bottom", fontsize=8.5)
    ax2.set_xticks(x)
    ax2.set_xticklabels(names)
    ax2.set_ylim(0, max(d.get("12", {}).get("cps", 0.0) for d in dims) * 1.18)
    ax2.set_title("Dimension throughput: median cps (128 chunks × 3 reps)", loc="left", fontsize=F_PANEL, fontweight="bold", pad=10)
    ax2.legend(frameon=False, loc="upper right", fontsize=10)
    clean(ax2)
    footer(fig, height, f"CSV: docs/perf/v1.2.17/worldgen-1217.csv. Terrain+surface: 64 chunks best of 5; "
           f"5 runs {min(TERRAIN['runsUs']):.1f}–{max(TERRAIN['runsUs']):.1f} µs/chunk, median {TERRAIN['medianUs']:.1f} µs/chunk, hash {TERRAIN['hash']}.")
    save(fig, "bench-worldgen.png")


def bench_stages():
    sm = scenario_map()
    hero = sm.get(HERO)
    if not hero:
        return
    stages = hero.get("stages", [])[:12]
    if not stages:
        return
    stages = sorted(stages, key=lambda s: -s["selfMs"])
    keys = [s["scope"] for s in stages]
    vals = [s["selfMs"] for s in stages]
    height = 1.55 + 0.5 * len(keys) + 1.0
    fig, ax = plt.subplots(figsize=(W, height))
    top = header(fig, height, "v1.2.17 — 800 bots/view 10 tick-stage self time",
                 "Top scoped stages from the median-average run (30 s walk). Total self time in ms; higher means more time in that stage.")
    fig.subplots_adjust(top=top - 0.03, bottom=0.9 / height, left=0.27, right=0.985)
    y = np.arange(len(keys))
    bars = ax.barh(y, vals, height=0.62, color=BLUE, zorder=3)
    bar_labels(ax, bars, vals, "{:.1f}")
    ax.set_xlim(0, max(vals) * 1.20)
    ax.set_ylim(len(keys) - 0.45, -0.55)
    ax.set_yticks(y)
    ax.set_yticklabels(keys, fontsize=10)
    ax.set_title("Self time (ms, total over run)", loc="left", fontsize=F_PANEL, fontweight="bold", pad=10)
    clean(ax)
    footer(fig, height, "Per-region/global stage timing from Ferrite's built-in profiler; raw log "
           "docs/perf/v1.2.17/raw/full/reps/fix800v10-r*.log.")
    save(fig, "bench-stages.png")


def compare_bukkit():
    rows = M.get("comparison", [])
    by = {(r["server"], r["bots"]): r for r in rows}
    servers = ["ferrite", "paper", "folia", "purpur", "leaf"]
    loads = [100, 400]
    panels = [
        ("joinP50", "Join p50 (ms, log scale)", True, "{:.1f}"),
        ("rssPeakMb", "Peak RSS (MiB)", False, "{:.0f}"),
        ("cpuPct", "Process CPU (%)", False, "{:.0f}"),
        ("throughputMiBs", "Received throughput (MiB/s)", False, "{:.2f}"),
    ]
    fig, axes = plt.subplots(2, 2, figsize=(W, 7.8))
    top = header(fig, 7.8, "v1.2.17 — same-host external comparison with Bukkit servers",
                 "Ferrite, Paper, Folia, Purpur and Leaf (MC 26.3): clean worlds, online-mode=false, view-distance=8, seed 0, same client/harness. 100 and 400 bots.")
    fig.subplots_adjust(top=top - 0.02, bottom=1.35 / 7.8, left=0.075, right=0.985, wspace=0.22, hspace=0.42)
    colors = {100: GRAY, 400: BLUE}
    for ax, (field, title, log, fmt) in zip(axes.flat, panels):
        x = np.arange(len(servers))
        w = 0.36
        maxv = 0.0
        for j, load in enumerate(loads):
            vals, labels = [], []
            for s in servers:
                r = by.get((s, load))
                ok = r is not None and r.get("status") == "ok"
                v = r[field] if ok else 0.0
                vals.append(v)
                maxv = max(maxv, v)
                labels.append(fmt.format(v) if ok else "DNF")
            bars = ax.bar(x + (j - 0.5) * w, vals, width=w, color=colors[load], zorder=3, label=f"{load} bots")
            for b, lab, v in zip(bars, labels, vals):
                txt = lab
                if log and v > 0:
                    ax.text(b.get_x() + b.get_width() / 2, v * 1.08, txt, ha="center", va="bottom", fontsize=8.5, color=INK)
                else:
                    ax.text(b.get_x() + b.get_width() / 2, v + maxv * 0.015 + (0.02 if maxv == 0 else 0),
                            txt, ha="center", va="bottom", fontsize=8.5, color=INK)
        ax.set_xticks(x)
        ax.set_xticklabels([SERVER_LABEL[s] for s in servers])
        if log:
            ax.set_yscale("log")
            ax.set_ylim(1, maxv * 3.0 if maxv > 0 else 10)
        else:
            ax.set_ylim(0, maxv * 1.22 if maxv > 0 else 1)
        ax.set_title(title, loc="left", fontsize=F_PANEL, fontweight="bold", pad=8)
        clean(ax)
    axes[0, 0].legend(frameon=False, loc="upper right", fontsize=9)
    footer(fig, 7.8, "30 s walk, 10 s settle, 5 ms stagger. DNF = did not finish (e.g. Folia 400-bot join barrier). "
           "Server JVM: -Xms1G -Xmx4G; Ferrite release LTO binary. Raw outputs: docs/perf/v1.2.17/raw/compare/.")
    save(fig, "compare-bukkit.png")


if __name__ == "__main__":
    latency_tail()
    bench_join()
    bench_resources()
    bench_worldgen()
    bench_stages()
    if M.get("comparison"):
        compare_bukkit()
