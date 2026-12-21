#!/usr/bin/env python3
"""Refresh docs/README.md and docs/perf/README.md for the v1.2.19 full report."""
from __future__ import annotations

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "docs" / "perf" / "v1.2.19"
M = json.loads((OUT / "metrics.json").read_text())

S = {s["id"].split("-", 1)[1]: s for s in M["scenarios"]}
H = S["fix800v10"]
K = S["fix1000v2"]
S200 = S["fix200v16"]
WG = M["worldgen"]
SCALING = {r["threads"]: r for r in WG["scaling"]}
DIMS = {d["dimension"]: d for d in WG["dimensions"]}
TERRAIN = M["terrain"]


def row_text(lang: str) -> str:
    if lang == "en":
        return (
            f"13-scenario bot matrix (800/view 10: {H['avgMspt']:.2f} ms avg / {H['p99Mspt']:.2f} ms p99, "
            f"{H['rssPeakMb']:.1f} MiB peak RSS; 1,000/view 2: {K['avgMspt']:.2f} ms / {K['p99Mspt']:.2f} ms / "
            f"{K['rssPeakMb']:.0f} MiB; join p99 {H['joinP99']:.1f} ms and {K['joinP99']:.1f} ms), "
            f"worldgen 1–12T & dimensions ({SCALING[1]['cps']:.1f} → {SCALING[12]['cps']:.1f} cps; "
            f"Nether {DIMS['Nether']['12']['cps']:,.1f}, End {DIMS['End']['12']['cps']:,.1f}), "
            f"terrain {TERRAIN['medianUs'] / 1000:.3f} ms/ch median (5 runs), same-host external comparison "
            f"vs Paper/Folia/Purpur/Leaf at 100/400 bots, charts, raw logs and `metrics.json`."
        )
    return (
        f"13개 시나리오 봇 매트릭스(800/view 10: 평균 {H['avgMspt']:.2f} ms / p99 {H['p99Mspt']:.2f} ms, "
        f"피크 RSS {H['rssPeakMb']:.1f} MiB; 1,000/view 2: {K['avgMspt']:.2f} ms / {K['p99Mspt']:.2f} ms / "
        f"{K['rssPeakMb']:.0f} MiB; 접속 p99 {H['joinP99']:.1f} ms, {K['joinP99']:.1f} ms), "
        f"월드젠 1~12T·전 차원({SCALING[1]['cps']:.1f} → {SCALING[12]['cps']:.1f} cps; "
        f"네더 {DIMS['Nether']['12']['cps']:,.1f}, 엔드 {DIMS['End']['12']['cps']:,.1f}), "
        f"지형 {TERRAIN['medianUs'] / 1000:.3f} ms/ch 중앙값(5회), Paper/Folia/Purpur/Leaf 동일 호스트 "
        f"100/400봇 비교, 차트, 원시 로그와 `metrics.json`."
    )


def main() -> None:
    # --- docs/README.md ---
    doc = (ROOT / "docs" / "README.md").read_text()
    doc = doc.replace(
        '<a href="perf/v1.2.19/README.md"><b>v1.2.19 perf note</b></a>',
        '<a href="perf/v1.2.19/README.md"><b>v1.2.19 performance report</b></a>',
    )
    doc = doc.replace(
        "Current as of **2026-12-21 (`v1.2.19`; latest full benchmark matrix is `v1.2.17`)**.",
        "Current as of **2026-12-21 (`v1.2.19`; latest full benchmark matrix is `v1.2.19`)**.",
    )
    doc = doc.replace(
        "Start with the [v1.2.19 release notes](release-notes-v1.2.19.md) for the latest focused\n"
        "tick-path release and the [v1.2.17 performance report](perf/v1.2.17/README.md) for the latest full measured matrix",
        "Start with the [v1.2.19 release notes](release-notes-v1.2.19.md) for the latest tick-path\n"
        "release and the [v1.2.19 performance report](perf/v1.2.19/README.md) for the latest full measured matrix",
    )
    old_start = (
        "| [`perf/v1.2.17/README.md`](perf/v1.2.17/README.md) | **v1.2.17 full report (2026-12-20).** "
    )
    if "[`perf/v1.2.19/README.md`](perf/v1.2.19/README.md)" not in doc:
        new_row = (
            "| [`perf/v1.2.19/README.md`](perf/v1.2.19/README.md) | **v1.2.19 full report (2026-12-21).** "
            + row_text("en")
            + " |\n"
        )
        doc = doc.replace(old_start, new_row + old_start, 1)
    # Replace the old v1.2.17 "full report" descriptions in tables with archive wording.
    doc = doc.replace(
        "| [`perf/v1.2.17/README.md`](perf/v1.2.17/README.md) | **Latest full report (2026-12-20).**",
        "| [`perf/v1.2.17/README.md`](perf/v1.2.17/README.md) | Previous full report (archive, 2026-12-20).",
    )
    doc = doc.replace(
        "| [`perf/v1.2.19/README.md`](perf/v1.2.19/README.md) | **v1.2.19 focused perf note (2026-12-21).** "
        "Release-LTO 800-bot still/walk A/B vs v1.2.18 and per-stage timings; no new full matrix. |",
        "| [`perf/v1.2.19/README.md`](perf/v1.2.19/README.md) | **Latest full report (2026-12-21).** "
        + row_text("en")
        + " |",
    )
    doc = doc.replace(
        "| [v1.2.19](release-notes-v1.2.19.md) | **Latest standalone release notes.** Focused tick-path optimizations: "
        "packed random-tick action tables, lazy viewer-bitset scans and whole-word tracker fan-out, player-effect idle fast paths; "
        "short release-LTO A/B measurements and full workspace verification. |",
        "| [v1.2.19](release-notes-v1.2.19.md) | **Latest standalone release notes.** Tick-path optimizations: "
        "packed random-tick action tables, lazy viewer-bitset scans and whole-word tracker fan-out, player-effect idle fast paths; "
        "fresh full release-LTO 13-scenario matrix, worldgen scaling, terrain runs and same-host comparison, plus full workspace verification. |",
    )
    (ROOT / "docs" / "README.md").write_text(doc)
    print("updated docs/README.md")

    # --- docs/perf/README.md ---
    perf = (ROOT / "docs" / "perf" / "README.md").read_text()
    head_end = perf.index("\nMachine:")
    new_head = f"""> **Latest full report: [`v1.2.19/README.md`](v1.2.19/README.md) (2026-12-21).** All v1.2.19
> bot, worldgen, terrain and comparison measurements were freshly rerun: 13-scenario matrix
> (800/view 10: {H['avgMspt']:.2f} ms avg / {H['p99Mspt']:.2f} ms p99, {H['rssPeakMb']:.1f} MiB peak RSS; 1,000/view 2: {K['avgMspt']:.2f} ms / {K['p99Mspt']:.2f} ms / {K['rssPeakMb']:.0f} MiB; join p99 {H['joinP99']:.1f} / {K['joinP99']:.1f} ms),
> Overworld worldgen {SCALING[1]['cps']:.1f} cps at 1T and {SCALING[12]['cps']:.1f} cps at 12T (Nether {DIMS['Nether']['12']['cps']:,.1f}, End {DIMS['End']['12']['cps']:,.1f} cps),
> terrain median {TERRAIN['medianUs'] / 1000:.3f} ms/ch (5 runs, hash `{TERRAIN['hash']}`), plus same-host external
> comparison against Paper 26.3, Folia 26.3, Purpur 26.3 and Leaf 26.3 at 100 and 400 bots.
> Charts, raw logs and `metrics.json` are in this folder.
>
> **Archives (reference links only):** [`v1.2.18`](v1.2.18/README.md),
> [`v1.2.17`](v1.2.17/README.md), [`v1.2.16`](v1.2.16/README.md),
> [`v1.2.15`](v1.2.15/README.md),
> [`v1.2.14`](v1.2.14/README.md), [`v1.2.13`](v1.2.13/README.md), [`v1.2.12`](v1.2.12/README.md),
> [`v1.2.9`](v1.2.9/README.md), [`v1.2.2`](v1.2.2/README.md), [`v1.2.1`](v1.2.1/README.md),
> [`v1.2.0`](v1.2.0/README.md), [`v1.1.4`](v1.1.4/README.md), [`v1.1.3`](v1.1.3/README.md),
> [`v1.1.0`](v1.1.0/README.md), [`v1.0.9`](v1.0.9/README.md), the
> [locator-bar A/B](2026-12-07/README.md), [`2026-12-06`](2026-12-06/README.md),
> [`2026-12-06-extreme`](2026-12-06-extreme/README.md) and the
> [2026-12-01 five-way snapshot](2026-12-01/README.md). The old command examples and tables below
> are kept as historical archive material and are not current v1.2.19 results.
"""
    perf = new_head + perf[head_end:]
    (ROOT / "docs" / "perf" / "README.md").write_text(perf)
    print("updated docs/perf/README.md")


if __name__ == "__main__":
    main()
