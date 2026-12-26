#!/usr/bin/env python3
"""Draw every README graphic as SVG in one visual style.

  docs/assets/ferrite-hero.svg, ferrite-architecture.svg
  docs/perf/v1.2.22/{improvement,compare,ticks,join,resources,worldgen}.svg  (from metrics.json)

Usage: python3 tools/readme_art.py
"""
from __future__ import annotations

import json
from pathlib import Path
from xml.sax.saxutils import escape

ROOT = Path(__file__).resolve().parent.parent
PERF = ROOT / "docs" / "perf" / "v1.2.22"
ASSETS = ROOT / "docs" / "assets"

# One light surface that reads the same on GitHub's light and dark themes.
BG, PANEL, LINE, INK, MUTED = "#ffffff", "#f4f6f8", "#d8dde3", "#11161c", "#59636f"
NEW, OLD, GOOD, BAD = "#d9480f", "#8f99a6", "#0b7a55", "#b42318"
SANS = "Inter,'Segoe UI',system-ui,-apple-system,'Helvetica Neue',Arial,sans-serif"
MONO = "ui-monospace,'SF Mono','Cascadia Mono',Consolas,monospace"
W = 1200


class Svg:
    def __init__(self, height: int, label: str):
        self.h = height
        self.parts = [
            f'<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{height}" '
            f'viewBox="0 0 {W} {height}" role="img" aria-label="{escape(label)}">',
            f'<rect x="0.5" y="0.5" width="{W - 1}" height="{height - 1}" rx="6" fill="{BG}" stroke="{LINE}"/>',
        ]

    def rect(self, x, y, w, h, fill, stroke=None, rx=2):
        s = f' stroke="{stroke}"' if stroke else ""
        self.parts.append(f'<rect x="{x:.1f}" y="{y:.1f}" width="{w:.1f}" height="{h:.1f}" rx="{rx}" fill="{fill}"{s}/>')

    def text(self, x, y, value, size=14, fill=INK, weight=400, mono=False, anchor="start", spacing=0.0):
        extra = f' letter-spacing="{spacing}"' if spacing else ""
        self.parts.append(
            f'<text x="{x:.1f}" y="{y:.1f}" font-family="{MONO if mono else SANS}" font-size="{size}" '
            f'font-weight="{weight}" fill="{fill}" text-anchor="{anchor}"{extra}>{escape(value)}</text>')

    def line(self, x1, y1, x2, y2, stroke=LINE, width=1.0):
        self.parts.append(f'<line x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}" stroke="{stroke}" stroke-width="{width}"/>')

    def title(self, title, sub):
        self.text(32, 46, title, 24, weight=700, spacing=-0.4)
        self.text(32, 72, sub, 14, MUTED)

    def legend(self, items):
        x = W - 32
        for name, color in reversed(items):
            self.text(x, 46, name, 13, MUTED, anchor="end")
            x -= len(name) * 7.6 + 8
            self.rect(x - 12, 36, 12, 12, color)
            x -= 34

    def save(self, path: Path):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("\n".join(self.parts + ["</svg>"]) + "\n")
        print("wrote", path.relative_to(ROOT))


# --- hero and architecture ---------------------------------------------------------------

# A chunk map split into independent regions: each letter is one region, "." unloaded.
REGION_MAP = [
    "..aaa.....bbbb.",
    ".aaaaa...bbbbbb",
    ".aaaaaa...bbbb.",
    "..aaaa.....bb..",
    "...aa..........",
    ".......cccc....",
    "..d...cccccc...",
    ".ddd..ccccc..ee",
    "ddddd..ccc..eee",
    ".ddd........ee.",
]
REGION_COLORS = {"a": "#d9480f", "b": "#1f6f8b", "c": "#2f2f36", "d": "#b7791f", "e": "#7a8794"}


def region_map(svg: Svg, x, y, cell):
    for row, cells in enumerate(REGION_MAP):
        for col, key in enumerate(cells):
            color = REGION_COLORS.get(key, PANEL)
            svg.rect(x + col * cell, y + row * cell, cell - 3, cell - 3, color)


def hero():
    svg = Svg(380, "Ferrite, a Minecraft Java 26.3 server written in Rust that ticks regions in parallel")
    svg.text(48, 74, "FERRITE", 13, NEW, 700, True, spacing=5)
    svg.text(45, 152, "A Minecraft server,", 56, weight=750, spacing=-2)
    svg.text(45, 214, "ticked in parallel.", 56, weight=750, spacing=-2)
    svg.text(48, 256, "Written from scratch in Rust. Vanilla data comes from your own 26.3 server jar.", 16, MUTED)
    x = 48
    for chip in ("Minecraft Java 26.3", "protocol 777", "region threading", "Paper plugins"):
        width = len(chip) * 7.9 + 24
        svg.rect(x, 292, width, 32, PANEL, LINE, 3)
        svg.text(x + width / 2, 313, chip, 13, mono=True, anchor="middle")
        x += width + 10
    region_map(svg, 792, 50, 24)
    svg.text(792, 322, "each colour is a region with its own tick", 12, MUTED, mono=True)
    svg.save(ASSETS / "ferrite-hero.svg")


def box(svg: Svg, x, y, w, h, name, lines, accent=None):
    svg.rect(x, y, w, h, PANEL, LINE, 4)
    if accent:
        svg.rect(x, y, 5, h, accent, rx=1)
    svg.text(x + 18, y + 28, name, 15, weight=700, mono=True)
    for i, line in enumerate(lines):
        svg.text(x + 18, y + 50 + i * 19, line, 13, MUTED)


def arrow(svg: Svg, x, y1, y2):
    svg.line(x, y1, x, y2 - 6, OLD, 1.5)
    svg.parts.append(f'<path d="M{x - 5} {y2 - 8}L{x} {y2}L{x + 5} {y2 - 8}z" fill="{OLD}"/>')


def architecture():
    svg = Svg(704, "Clients connect to ferrite-net; ferrite-server ticks regions in parallel; "
                   "chunk generation and player saves run on their own threads; worlds are .fworld or Anvil")
    svg.title("How a tick moves through Ferrite", "One static binary. Regions tick in parallel; slow work stays off the tick.")
    box(svg, 32, 100, 368, 78, "Minecraft 26.3 client", ["protocol 777, chunk streaming"])
    box(svg, 416, 100, 368, 78, "Desktop app (Windows)", ["console, dashboard, players, world"])
    box(svg, 800, 100, 368, 78, "RCON, console, HTTP", ["commands, Prometheus /metrics"])
    arrow(svg, 216, 178, 208)
    arrow(svg, 600, 178, 208)
    arrow(svg, 984, 178, 208)
    box(svg, 32, 208, 1136, 78, "ferrite-net", ["connections, AES/CFB8, framing, shared chunk packets, login to play"], "#1f6f8b")
    arrow(svg, 600, 286, 316)
    svg.rect(32, 316, 1136, 190, BG, INK, 4)
    svg.text(50, 344, "ferrite-server", 15, weight=700, mono=True)
    svg.text(190, 344, "region scheduler: each region owns its chunks, entities, fluids and redstone", 13, MUTED)
    for i, (name, color) in enumerate((("Region A", "#d9480f"), ("Region B", "#b7791f"), ("Region C", "#2f2f36"))):
        box(svg, 50 + i * 250, 364, 234, 124, name, ["ticks on its own", "entities and block updates", "no global tick lock"], color)
    box(svg, 812, 364, 338, 58, "chunk threads", ["prioritised generation"], NEW)
    box(svg, 812, 430, 338, 58, "save thread", ["player files, written behind"], NEW)
    arrow(svg, 600, 506, 536)
    crates = ("ferrite-protocol", "ferrite-world", "ferrite-worldgen", "ferrite-entity", "ferrite-command", "ferrite-data")
    for i, name in enumerate(crates):
        svg.rect(32 + i * 191, 536, 181, 40, PANEL, LINE, 3)
        svg.text(32 + i * 191 + 90.5, 561, name, 13, mono=True, anchor="middle")
    arrow(svg, 600, 576, 606)
    box(svg, 32, 606, 560, 74, ".fworld v4", ["zstd or LZ4 per chunk, checksummed, incremental saves"], "#1f6f8b")
    box(svg, 608, 606, 560, 74, "Anvil (.mca) and vanilla/", ["two-way conversion; 26.3 data extracted on your machine"], "#1f6f8b")
    svg.save(ASSETS / "ferrite-architecture.svg")


# --- charts --------------------------------------------------------------------------------

LABELS = {
    "sf100": "100 bots, superflat", "sf400": "400 bots, superflat", "fix100": "100 bots, view 2",
    "fix400v2": "400 bots, view 2", "fix400v6": "400 bots, view 6", "fix800v6": "800 bots, view 6",
    "fix400v10": "400 bots, view 10", "fix800v10": "800 bots, view 10", "fix200v16": "200 bots, view 16",
    "fix1000v2": "1,000 bots, view 2", "storm": "400 bots, join storm", "still": "800 bots, standing",
    "forceload": "400 bots, forceload",
}


def fmt(v):
    if v is None:
        return "DNF"
    if v >= 100:
        return f"{v:,.0f}"
    return f"{v:.1f}" if v >= 10 else f"{v:.2f}"


def bar(svg: Svg, x, y, width, value, top, color, h=10):
    w = 0 if value is None else max(2.0, width * value / top)
    svg.rect(x, y, w, h, color, rx=1)
    svg.text(x + w + 8, y + h - 0.5, fmt(value), 12, INK, mono=True)


def change(old, new, higher_is_better):
    """Signed percentage with a verdict colour; within 8 % is run-to-run noise."""
    pct = (new - old) / old * 100
    if abs(pct) <= 8:
        return f"{pct:+.0f}%  noise", MUTED
    better = (pct > 0) == higher_is_better
    return f"{pct:+.0f}%  {'better' if better else 'worse'}", GOOD if better else BAD


def improvement(m):
    new, old = m["matrix"]["new"], m["matrix"]["base"]
    ext = {(r["server"], r["bots"]): r for r in m["compare"]}
    rows = []
    for bots in (100, 400):
        a, b = ext[("ferrite1221", bots)], ext[("ferrite", bots)]
        rows += [(f"Worst tick p99, {bots} bots (ms)", a["tickP99Worst"], b["tickP99Worst"], False),
                 (f"Join p50, {bots} bots (ms)", a["joinP50"], b["joinP50"], False),
                 (f"Join p99, {bots} bots (ms)", a["joinP99"], b["joinP99"], False),
                 (f"Server peak RSS, {bots} bots (MiB)", a["rssPeakMb"], b["rssPeakMb"], False),
                 (f"Server CPU, {bots} bots (%)", a["cpuPct"], b["cpuPct"], False)]
    rows += [("Avg tick, 800 bots view 10 (ms)", old["fix800v10"]["avgMspt"], new["fix800v10"]["avgMspt"], False),
             ("p99 tick, 800 bots view 10 (ms)", old["fix800v10"]["p99Mspt"], new["fix800v10"]["p99Mspt"], False)]
    wa, wb = m["worldgen"]["base"], m["worldgen"]["new"]
    top_threads = max(wa["scaling"], key=int)
    rows += [("Overworld worldgen, 1 thread (chunks/s)", wa["scaling"]["1"], wb["scaling"]["1"], True),
             (f"Overworld worldgen, {top_threads} threads (chunks/s)",
              wa["scaling"][top_threads], wb["scaling"][top_threads], True)]
    svg = Svg(112 + 46 * len(rows) + 20, "Ferrite 1.2.22 against 1.2.21 on the same host")
    svg.title("1.2.21 → 1.2.22", "Same host, alternating runs, same bot client. Each row has its own scale.")
    svg.legend([("1.2.21", OLD), ("1.2.22", NEW)])
    for i, (label, a, b, higher) in enumerate(rows):
        y = 100 + i * 46
        svg.line(32, y - 4, W - 32, y - 4)
        svg.text(32, y + 24, label, 14)
        top = max(a, b) or 1
        bar(svg, 360, y + 6, 540, a, top, OLD)
        bar(svg, 360, y + 24, 540, b, top, NEW)
        text, color = change(a, b, higher)
        svg.text(W - 32, y + 24, text, 14, color, 700, True, "end")
    svg.save(PERF / "improvement.svg")


def compare(m):
    by = {(r["server"], r["bots"]): r for r in m["compare"]}
    servers = [("ferrite", "Ferrite 1.2.22"), ("paper", "Paper"), ("folia", "Folia"),
               ("purpur", "Purpur"), ("leaf", "Leaf")]
    panels = [("joinP50", "Join p50 (ms)"), ("rssPeakMb", "Peak RSS (MiB)"), ("cpuPct", "Process CPU (%)")]
    block = 46 + len(servers) * 40
    svg = Svg(96 + block * len(panels) + 10, "Ferrite against Paper, Folia, Purpur and Leaf at 100 and 400 bots")
    svg.title("Against the Java servers", "External server process, fresh world, view distance 8, same bot client. Lower is better.")
    svg.legend([("100 bots", OLD), ("400 bots", NEW)])
    for p, (field, title) in enumerate(panels):
        y0 = 96 + p * block
        svg.line(32, y0, W - 32, y0)
        svg.text(32, y0 + 30, title, 16, weight=700)
        values = [by[(s, b)][field] for s, _ in servers for b in (100, 400)
                  if (s, b) in by and by[(s, b)]["ok"]]
        top = max(values)
        for i, (server, name) in enumerate(servers):
            y = y0 + 46 + i * 40
            svg.text(32, y + 20, name, 14, weight=700 if server == "ferrite" else 400)
            for j, (bots, color) in enumerate(((100, OLD), (400, NEW))):
                row = by.get((server, bots))
                bar(svg, 200, y + 4 + j * 15, 880, row[field] if row and row["ok"] else None, top, color)
    svg.save(PERF / "compare.svg")


def scenarios(m, name, title, sub, series, legend):
    """One row per matrix scenario; series are (version, field, colour)."""
    keys = sorted(m["matrix"]["new"], key=lambda k: -m["matrix"]["new"][k]["avgMspt"])
    row_h = 14 * len(series) + 16
    svg = Svg(100 + row_h * len(keys) + 12, title)
    svg.title(title, sub)
    svg.legend(legend)
    top = max(m["matrix"][v][k][f] for k in keys for v, f, _ in series)
    for i, key in enumerate(keys):
        y = 100 + i * row_h
        svg.line(32, y - 4, W - 32, y - 4)
        svg.text(32, y + row_h / 2 + 1, LABELS[key], 14)
        for j, (version, field, color) in enumerate(series):
            bar(svg, 220, y + 4 + j * 14, 860, m["matrix"][version][key][field], top, color)
    svg.save(PERF / name)


def worldgen(m):
    new, old = m["worldgen"]["new"], m["worldgen"]["base"]
    threads = sorted(new["scaling"], key=int)
    dims = [d for d in ("Overworld", "Nether", "End") if d in new["dimensions"]]
    first = 100
    second = first + 40 * len(threads) + 56
    svg = Svg(second + 46 * len(dims) * 1 + 12, "World generation speed, 1.2.22 against 1.2.21")
    svg.title("World generation", "Chunks per second, full generation, alternating runs on one host. Higher is better.")
    svg.legend([("1.2.21", OLD), ("1.2.22", NEW)])
    top = max(max(new["scaling"].values()), max(old["scaling"].values()))
    for i, t in enumerate(threads):
        y = first + i * 40
        svg.line(32, y - 4, W - 32, y - 4)
        svg.text(32, y + 22, f"Overworld, {t} thread{'s' if int(t) > 1 else ''}", 14)
        bar(svg, 240, y + 4, 840, old["scaling"][t], top, OLD)
        bar(svg, 240, y + 20, 840, new["scaling"][t], top, NEW)
    svg.text(32, second - 16, "By dimension, most threads (own scale per row)", 16, weight=700)
    for i, dim in enumerate(dims):
        y = second + i * 46
        t = max(new["dimensions"][dim], key=int)
        a, b = old["dimensions"][dim][t], new["dimensions"][dim][t]
        svg.line(32, y - 4, W - 32, y - 4)
        svg.text(32, y + 24, f"{dim}, {t} threads", 14)
        bar(svg, 240, y + 6, 840, a, max(a, b), OLD)
        bar(svg, 240, y + 24, 840, b, max(a, b), NEW)
    svg.save(PERF / "worldgen.svg")


def charts():
    path = PERF / "metrics.json"
    if not path.exists():
        print("no metrics.json yet; charts skipped")
        return
    # JSON turns the integer thread counts into strings.
    m = json.loads(path.read_text())
    improvement(m)
    compare(m)
    both = [("Average 1.2.22", NEW), ("p99 1.2.22", OLD)]
    scenarios(m, "ticks.svg", "Tick time across 13 scenarios (ms)",
              "1.2.22, server and bots in one process. The budget is 50 ms. Lower is better.",
              [("new", "avgMspt", NEW), ("new", "p99Mspt", OLD)], both)
    scenarios(m, "join.svg", "Join latency across 13 scenarios (ms)",
              "1.2.22, first connect to play-ready. Lower is better.",
              [("new", "joinP50", NEW), ("new", "joinP99", OLD)], [("p50", NEW), ("p99", OLD)])
    scenarios(m, "resources.svg", "Peak memory across 13 scenarios (MiB)",
              "Server and bot clients together in one process. Lower is better.",
              [("base", "rssPeakMb", OLD), ("new", "rssPeakMb", NEW)], [("1.2.21", OLD), ("1.2.22", NEW)])
    worldgen(m)


if __name__ == "__main__":
    hero()
    architecture()
    charts()
