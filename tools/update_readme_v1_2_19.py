#!/usr/bin/env python3
"""Rewrite the performance, comparison, and benchmark sections of README.md and README.ko.md
with fresh v1.2.19 measurements from docs/perf/v1.2.19/metrics.json.

Only v1.2.19 numbers are rendered; earlier reports are left as links only.
"""
from __future__ import annotations

import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "docs" / "perf" / "v1.2.19"
M = json.loads((OUT / "metrics.json").read_text())

S = {s["id"].split("-", 1)[1]: s for s in M["scenarios"]}
H = S["fix800v10"]
K = S["fix1000v2"]
S100 = S["sf100"]
COMP = {(r["server"], r["bots"]): r for r in M["comparison"]}
SERVERS = ["ferrite", "paper", "folia", "purpur", "leaf"]
SERVER_META = {
    "ferrite": "Ferrite v1.2.19",
    "paper": "Paper 26.3 (26.3-251)",
    "folia": "Folia 26.3 (26.3-26)",
    "purpur": "Purpur 26.3",
    "leaf": "Leaf 26.3",
}
WG = M["worldgen"]
SCALING = {r["threads"]: r for r in WG["scaling"]}
DIMS = {d["dimension"]: d for d in WG["dimensions"]}
TERRAIN = M["terrain"]

STAGE_TOP = sorted(H["stages"], key=lambda s: -s["selfMs"])[:4]


def ok(server: str, bots: int) -> bool:
    r = COMP.get((server, bots))
    return bool(r and r["status"] == "ok")


def cv(server: str, bots: int, field: str, fmt: str = "{:.2f}", dnf: str = "DNF") -> str:
    r = COMP.get((server, bots))
    if not (r and r["status"] == "ok"):
        return dnf
    return fmt.format(r[field])


def fmt_j(v: float) -> str:
    return f"{v:,.0f}" if v >= 1000 else f"{v:,.1f}"


def join_pair(server: str, bots: int) -> str:
    if not ok(server, bots):
        return "DNF"
    r = COMP[(server, bots)]
    return f"{fmt_j(r['joinP50'])} / {fmt_j(r['joinP99'])}"


def join_pair_ms(server: str, bots: int) -> str:
    if not ok(server, bots):
        return "DNF"
    return join_pair(server, bots) + " ms"


def rss(server: str, bots: int) -> str:
    return cv(server, bots, "rssPeakMb", "{:,.0f}", "DNF")


def comp_table(lang: str) -> str:
    if lang == "en":
        head = (
            "| Server | 100 bots: join p50 / p99 (ms) | 100 bots: peak RSS (MiB) | 100 bots: CPU (%) | "
            "400 bots: join p50 / p99 (ms) | 400 bots: peak RSS (MiB) | 400 bots: CPU (%) | 400 bots: result |\n"
            "|---|---:|---:|---:|---:|---:|---:|---|"
        )
        okword = "ok"
    else:
        head = (
            "| 서버 | 100봇: 접속 p50 / p99 (ms) | 100봇: 피크 RSS (MiB) | 100봇: CPU (%) | "
            "400봇: 접속 p50 / p99 (ms) | 400봇: 피크 RSS (MiB) | 400봇: CPU (%) | 400봇: 결과 |\n"
            "|---|---:|---:|---:|---:|---:|---:|---|"
        )
        okword = "성공"
    rows = [head]
    for s in SERVERS:
        label = SERVER_META[s]
        if s == "ferrite":
            label = f"**{label}**"
        res400 = f"{okword} · {cv(s, 400, 'throughputMiBs', '{:.2f}')} MiB/s" if ok(s, 400) else ("DNF (join timeout)" if lang == "en" else "DNF (접속 타임아웃)")
        rows.append(
            f"| {label} | {join_pair(s, 100)} | {rss(s, 100)} | {cv(s, 100, 'cpuPct', '{:.0f}')} | "
            f"{join_pair(s, 400)} | {rss(s, 400)} | {cv(s, 400, 'cpuPct', '{:.0f}')} | {res400} |"
        )
    return "\n".join(rows)


def matrix_rows(lang: str) -> str:
    labels = {
        "sf100": ("100 bots · Superflat", "100봇 · Superflat"),
        "sf400": ("400 bots · Superflat", "400봇 · Superflat"),
        "fix100": ("100 bots · Fixture view 2", "100봇 · Fixture view 2"),
        "fix400v2": ("400 bots · Fixture view 2", "400봇 · Fixture view 2"),
        "fix400v6": ("400 bots · Fixture view 6", "400봇 · Fixture view 6"),
        "fix800v6": ("800 bots · Fixture view 6", "800봇 · Fixture view 6"),
        "fix400v10": ("400 bots · Fixture view 10", "400봇 · Fixture view 10"),
        "fix800v10": ("800 bots · Fixture view 10", "800봇 · Fixture view 10"),
        "fix200v16": ("200 bots · Fixture view 16", "200봇 · Fixture view 16"),
        "fix1000v2": ("1,000 bots · Fixture view 2", "1,000봇 · Fixture view 2"),
        "storm": ("400 bots · 1 ms join storm", "400봇 · 1 ms 접속 폭주"),
        "still": ("800 bots · standing still", "800봇 · 정지 상태"),
        "forceload": ("400 bots · forceload ×10", "400봇 · forceload ×10"),
    }
    rows = []
    for key in sorted(S, key=lambda k: -S[k]["avgMspt"]):
        s = S[key]
        label = labels[key][0 if lang == "en" else 1]
        if key == "fix800v10":
            label = f"**{label}**"
        rows.append(
            f"| {label} | {s['avgMspt']:.2f} ms | {s['p99Mspt']:.2f} ms | "
            f"{s['rssPeakMb']:,.0f} MiB | {s['threads']} | {s['joinP50']:.1f} / {s['joinP99']:,.0f} ms | {s['cpuPct']:.0f}% |"
        )
    return "\n".join(rows)


def key_en() -> str:
    c100 = join_pair("paper", 100)
    # compact summary of the three other servers for 100 bots
    others100 = " · ".join(
        f"{s.capitalize()} {join_pair(s, 100)} ms" for s in ["paper", "folia", "purpur", "leaf"]
    )
    others400 = " · ".join(
        f"{s.capitalize()} {join_pair_ms(s, 400)}" for s in ["paper", "folia", "purpur", "leaf"]
    )
    return f"""## Key results

Every row below is a fresh **v1.2.19** measurement taken on 2026-12-21 on the shared 12-vCPU Xeon 8358. Bot rows are the release-LTO 13-scenario matrix (per-metric median of 2 runs; 3 for 800/view 10); worldgen and terrain rows are release-LTO runs on the same host. Lower is better except worldgen.

| Metric | **v1.2.19** | Notes |
|---|---:|---|
| 800 bots · view 10, average tick | **{H['avgMspt']:.2f} ms** | p99 **{H['p99Mspt']:.2f} ms** · max {H['maxMspt']:.1f} ms · peak RSS **{H['rssPeakMb']:,.1f} MiB** · {H['threads']} threads |
| 800 bots · view 10, slow ticks | **{H['tickOver50Ms']} ticks > 50 ms** | {H['tickOver100Ms']} > 100 ms across {H['tickSamples']} median-run samples |
| 1,000 bots · view 2, average / peak RSS | **{K['avgMspt']:.2f} ms / {K['rssPeakMb']:,.0f} MiB** | p99 {K['p99Mspt']:.2f} ms · max {K['maxMspt']:.1f} ms |
| Worldgen, 1 / 12 threads (`worldgen_bench`, Overworld) | **{SCALING[1]['cps']:.1f} / {SCALING[12]['cps']:.1f} cps** | {SCALING[12]['speedup']:.2f}× at 12 threads ({SCALING[12]['efficiency']:.1f}% efficiency) · Nether {DIMS['Nether']['12']['cps']:,.1f}, End {DIMS['End']['12']['cps']:,.1f} cps at 12T |
| Terrain+surface (`terrain_bench`) | **{TERRAIN['medianUs'] / 1000:.2f} ms/chunk** (median) | 5 runs {min(TERRAIN['runsUs']) / 1000:.3f}–{max(TERRAIN['runsUs']) / 1000:.3f} ms · hash `{TERRAIN['hash']}` |
| 100 bots · superflat join p50 (in-process harness) | **{S100['joinP50']:.2f} ms** | join p99 {S100['joinP99']:.2f} ms · {S100['rssPeakMb']:.1f} MiB peak RSS (server + bots) |
| External 100-bot join p50 / peak RSS | **{cv('ferrite', 100, 'joinP50', '{:.2f}')} ms / {rss('ferrite', 100)} MiB** | same host, normal world, view 8 (others: join p50/p99): {others100} |
| External 400-bot join p50 | **{cv('ferrite', 400, 'joinP50', '{:.2f}')} ms** | {others400} (400-bot results below) |

v1.2.19 (release LTO) is a follow-up to v1.2.18 with packed random-tick action tables, lazy viewer-bitset scans and whole-word frame fan-out in entity tracking, and idle fast paths for player effects; it builds on v1.2.18's single-pass player roster scans, cached or skipped per-player work, reduced spawn/census work, sparse falling-block iteration, faster entity-tracking range checks and recipe-unlock biome tables. v1.2.19 reran the whole suite instead of carrying earlier numbers forward: the 13-scenario bot matrix (27 runs), 1–12-thread worldgen scaling with all three dimensions, five terrain+surface runs, and a same-host 100/400-bot external comparison against Paper 26.3, Folia 26.3, Purpur 26.3 and Leaf 26.3. The 800-bot/view-10 scenario averaged {H['avgMspt']:.2f} ms (p99 {H['p99Mspt']:.2f} ms, max {H['maxMspt']:.1f} ms, {H['tickOver50Ms']} ticks over 50 ms) at {H['rssPeakMb']:,.1f} MiB peak RSS; 1,000 bots at view 2 averaged {K['avgMspt']:.2f} ms (p99 {K['p99Mspt']:.2f} ms, {K['rssPeakMb']:,.0f} MiB); 200 bots at view 16 averaged {S['fix200v16']['avgMspt']:.2f} ms (p99 {S['fix200v16']['p99Mspt']:.2f} ms, {S['fix200v16']['rssPeakMb']:.0f} MiB). Pure-Rust worldgen reaches {SCALING[12]['cps']:.1f} cps at 12 threads ({SCALING[12]['speedup']:.2f}× over one thread); terrain+surface is {TERRAIN['medianUs'] / 1000:.2f} ms/chunk and `worldgen_hash` md5 is `cfa1b6d3c337f6f4e3f4da6f0afdd3de`. The matrix ran on a shared host whose 1-minute load ranged from {M['session']['loadMin']:.1f} to {M['session']['loadMax']:.1f}; values are medians of repeated runs and should be read with that caveat.

Latest release notes: [v1.2.19 release notes](docs/release-notes-v1.2.19.md) · Full report: [v1.2.19 performance report](docs/perf/v1.2.19/README.md) · Raw data: [metrics.json](docs/perf/v1.2.19/metrics.json). Earlier reports are linked under Previous benchmarks; their numbers are not mixed into this page.

**Same-host comparison with Paper, Folia, Purpur and Leaf** (fresh 2026-12-21; clean worlds, view-distance 8, seed 0, same external bot client; details below):

| Metric | Ferrite | Paper 26.3 | Folia 26.3 | Purpur 26.3 | Leaf 26.3 |
|---|---:|---:|---:|---:|---:|
| 100 bots · join p50 (ms) | **{cv('ferrite', 100, 'joinP50', '{:.2f}')}** | {cv('paper', 100, 'joinP50', '{:,.2f}')} | {cv('folia', 100, 'joinP50', '{:,.2f}')} | {cv('purpur', 100, 'joinP50', '{:,.2f}')} | {cv('leaf', 100, 'joinP50', '{:,.2f}')} |
| 100 bots · peak RSS (MiB) | **{rss('ferrite', 100)}** | {rss('paper', 100)} | {rss('folia', 100)} | {rss('purpur', 100)} | {rss('leaf', 100)} |
| 400 bots · join p50 (ms) | **{cv('ferrite', 400, 'joinP50', '{:.2f}')}** | {cv('paper', 400, 'joinP50', '{:,.2f}')} | {'DNF' if not ok('folia', 400) else cv('folia', 400, 'joinP50', '{:,.2f}')} | {cv('purpur', 400, 'joinP50', '{:,.2f}')} | {cv('leaf', 400, 'joinP50', '{:,.2f}')} |
| 400 bots · peak RSS (MiB) | **{rss('ferrite', 400)}** | {rss('paper', 400)} | {'DNF' if not ok('folia', 400) else rss('folia', 400)} | {rss('purpur', 400)} | {rss('leaf', 400)} |

JVM servers ran `-Xms1G -Xmx4G`; Ferrite is the release LTO binary. CPU/RSS are per server process from `/proc` (bot clients run in a separate process). One run per load point on a shared host, not a tuned A/B; join time is defined by the harness (connect to play-ready), and Folia 400 did not finish the join phase. With 100 bots, p99 is the 99th of 100 samples (the second slowest bot), so it naturally sits near max; with 400 bots it is the 396th of 400. The full report lists p50/p90/p99/max.

---

"""


def key_ko() -> str:
    others100 = " · ".join(
        f"{s.capitalize()} {join_pair(s, 100)} ms" for s in ["paper", "folia", "purpur", "leaf"]
    )
    others400 = " · ".join(
        f"{s.capitalize()} {join_pair_ms(s, 400)}" for s in ["paper", "folia", "purpur", "leaf"]
    )
    return f"""## 핵심 결과

아래 모든 행은 2026-12-21 같은 공유 12-vCPU Xeon 8358에서 새로 측정한 **v1.2.19** 값입니다. 봇 행은 릴리스 LTO 13개 시나리오 매트릭스(지표별 2회 중앙값, 800/view 10은 3회), 월드젠·지형 행은 같은 호스트의 릴리스 LTO 실행입니다. 월드젠을 제외하면 낮을수록 좋습니다.

| 지표 | **v1.2.19** | 참고 |
|---|---:|---|
| 800봇 · view 10, 평균 틱 | **{H['avgMspt']:.2f} ms** | p99 **{H['p99Mspt']:.2f} ms** · 최대 {H['maxMspt']:.1f} ms · 피크 RSS **{H['rssPeakMb']:,.1f} MiB** · 스레드 {H['threads']}개 |
| 800봇 · view 10, 느린 틱 | **50 ms 초과 {H['tickOver50Ms']}회** | 중앙값 실행 {H['tickSamples']}샘플 중 100 ms 초과 {H['tickOver100Ms']}회 |
| 1,000봇 · view 2, 평균 / 피크 RSS | **{K['avgMspt']:.2f} ms / {K['rssPeakMb']:,.0f} MiB** | p99 {K['p99Mspt']:.2f} ms · 최대 {K['maxMspt']:.1f} ms |
| 월드젠, 1 / 12스레드 (`worldgen_bench`, 오버월드) | **{SCALING[1]['cps']:.1f} / {SCALING[12]['cps']:.1f} cps** | 12스레드 {SCALING[12]['speedup']:.2f}× (효율 {SCALING[12]['efficiency']:.1f}%) · 네더 {DIMS['Nether']['12']['cps']:,.1f}, 엔드 {DIMS['End']['12']['cps']:,.1f} cps (12T) |
| 지형+표면 (`terrain_bench`) | **{TERRAIN['medianUs'] / 1000:.2f} ms/청크** (중앙값) | 5회 {min(TERRAIN['runsUs']) / 1000:.3f}–{max(TERRAIN['runsUs']) / 1000:.3f} ms · 해시 `{TERRAIN['hash']}` |
| 100봇 · 슈퍼플랫 접속 p50 (인프로세스 하니스) | **{S100['joinP50']:.2f} ms** | 접속 p99 {S100['joinP99']:.2f} ms · 피크 RSS {S100['rssPeakMb']:.1f} MiB (서버+봇) |
| 외부 100봇 접속 p50 / 피크 RSS | **{cv('ferrite', 100, 'joinP50', '{:.2f}')} ms / {rss('ferrite', 100)} MiB** | 같은 호스트, 일반 월드, view 8: {others100} (RSS는 아래 표) |
| 외부 400봇 접속 p50 | **{cv('ferrite', 400, 'joinP50', '{:.2f}')} ms** | {others400} (400봇 결과는 아래 표) |

v1.2.19(릴리스 LTO)은 v1.2.18 이후의 후속 릴리스로 랜덤 틱 액션 테이블 압축, 엔티티 추적의 지연 뷰어 비트셋 스캔·전체 워드 프레임 전송, 플레이어 효과 유휴 빠른 경로를 포함하며, v1.2.18의 플레이어 순회 단일화·플레이어별 작업 캐시/생략·자연 생성/census 축소·낙하 블록 희소 순회·엔티티 추적 범위 판정 단순화·레시피 해금 바이옴 테이블 위에 있습니다. 이전 값을 이월하지 않고 전체 스위트를 다시 측정했습니다: 13개 시나리오 봇 매트릭스(27회), 전 차원 포함 1~12스레드 월드젠 스케일링, 지형+표면 5회, Paper 26.3·Folia 26.3·Purpur 26.3·Leaf 26.3과의 동일 호스트 100/400봇 외부 비교. 800봇/view 10 시나리오는 평균 {H['avgMspt']:.2f} ms(p99 {H['p99Mspt']:.2f} ms, 최대 {H['maxMspt']:.1f} ms, 50 ms 초과 {H['tickOver50Ms']}회), 피크 RSS {H['rssPeakMb']:,.1f} MiB였고, 1,000봇 view 2는 평균 {K['avgMspt']:.2f} ms(p99 {K['p99Mspt']:.2f} ms, {K['rssPeakMb']:,.0f} MiB), 200봇 view 16은 평균 {S['fix200v16']['avgMspt']:.2f} ms(p99 {S['fix200v16']['p99Mspt']:.2f} ms, {S['fix200v16']['rssPeakMb']:.0f} MiB)였습니다. 순수 Rust 월드젠은 12스레드에서 {SCALING[12]['cps']:.1f} cps(1스레드 대비 {SCALING[12]['speedup']:.2f}×), 지형+표면은 {TERRAIN['medianUs'] / 1000:.2f} ms/청크이며 `worldgen_hash` md5는 `cfa1b6d3c337f6f4e3f4da6f0afdd3de`입니다. 매트릭스는 1분 부하가 {M['session']['loadMin']:.1f}~{M['session']['loadMax']:.1f}로 변한 공유 호스트에서 실행했으므로, 값은 여러 회차의 중앙값으로 읽어야 합니다.

최신 릴리즈 노트: [v1.2.19 릴리즈 노트](docs/release-notes-v1.2.19.md) · 전체 리포트: [v1.2.19 성능 리포트](docs/perf/v1.2.19/README.md) · 원본 데이터: [metrics.json](docs/perf/v1.2.19/metrics.json). 이전 리포트는 Previous benchmarks에 링크만 남기며, 그 수치는 이 문서에 섞지 않았습니다.

**Paper·Folia·Purpur·Leaf와 동일 호스트 비교** (2026-12-21 새 측정; 깨끗한 월드, view-distance 8, seed 0, 같은 외부 봇 클라이언트; 상세는 아래):

| 지표 | Ferrite | Paper 26.3 | Folia 26.3 | Purpur 26.3 | Leaf 26.3 |
|---|---:|---:|---:|---:|---:|
| 100봇 · 접속 p50 (ms) | **{cv('ferrite', 100, 'joinP50', '{:.2f}')}** | {cv('paper', 100, 'joinP50', '{:,.2f}')} | {cv('folia', 100, 'joinP50', '{:,.2f}')} | {cv('purpur', 100, 'joinP50', '{:,.2f}')} | {cv('leaf', 100, 'joinP50', '{:,.2f}')} |
| 100봇 · 피크 RSS (MiB) | **{rss('ferrite', 100)}** | {rss('paper', 100)} | {rss('folia', 100)} | {rss('purpur', 100)} | {rss('leaf', 100)} |
| 400봇 · 접속 p50 (ms) | **{cv('ferrite', 400, 'joinP50', '{:.2f}')}** | {cv('paper', 400, 'joinP50', '{:,.2f}')} | {'DNF' if not ok('folia', 400) else cv('folia', 400, 'joinP50', '{:,.2f}')} | {cv('purpur', 400, 'joinP50', '{:,.2f}')} | {cv('leaf', 400, 'joinP50', '{:,.2f}')} |
| 400봇 · 피크 RSS (MiB) | **{rss('ferrite', 400)}** | {rss('paper', 400)} | {'DNF' if not ok('folia', 400) else rss('folia', 400)} | {rss('purpur', 400)} | {rss('leaf', 400)} |

JVM 서버는 `-Xms1G -Xmx4G`로 실행했고 Ferrite는 릴리스 LTO 바이너리입니다. CPU·RSS는 `/proc`에서 읽은 서버 프로세스 값이며 봇 클라이언트는 별도 프로세스입니다. 부하별 1회 실행이며 튜닝한 A/B가 아닙니다. 접속 시간은 하니스 정의(연결~플레이 준비 완료)이고, Folia 400봇은 접속 단계를 완료하지 못했습니다. 100봇에서 p99는 100개 표본 중 99번째(두 번째로 느린 봇) 값이라 max에 가깝고, 400봇에서는 400개 중 396번째입니다. 전체 리포트에 p50/p90/p99/max가 있습니다.

---

"""


def performance_en() -> str:
    stages = ", ".join(f"`{s['scope']}` {s['selfMs']:.1f} ms" for s in STAGE_TOP)
    sc = WG["scaling"]
    sc_txt = ", ".join(f"{r['threads']}T {r['cps']:.1f}" for r in sc)
    return f"""## Performance

All charts and tables in this section are **v1.2.19 only**, measured 2026-12-21 on the shared 12-vCPU Xeon 8358. Source data: [metrics.json](docs/perf/v1.2.19/metrics.json); detailed tables: [v1.2.19 report](docs/perf/v1.2.19/README.md); raw logs: `docs/perf/v1.2.19/raw/`. No earlier release values are carried into these tables.

### Tick time per scenario

<p align="center">
  <img src="docs/perf/v1.2.19/latency-tail.png" alt="v1.2.19 average and p99 tick time for all 13 scenarios: 800 bots at view 10 averaged {H['avgMspt']:.2f} ms with {H['p99Mspt']:.2f} ms p99" width="100%">
</p>

*All 13 scenarios, medians of 2 runs (3 for 800/view 10). The 800-bot/view-10 run had {H['tickOver50Ms']} ticks over 50 ms and {H['tickOver100Ms']} over 100 ms (max {H['maxMspt']:.1f} ms); 1,000 bots/view 2 max {K['maxMspt']:.1f} ms; 200 bots/view 16 averaged {S['fix200v16']['avgMspt']:.2f} ms with {S['fix200v16']['p99Mspt']:.2f} ms p99. Load at run start ranged {M['session']['loadMin']:.1f}–{M['session']['loadMax']:.1f} on the shared host.*

### Bot join latency

<p align="center">
  <img src="docs/perf/v1.2.19/bench-join.png" alt="v1.2.19 join latency p50 and p99 across all 13 scenarios" width="100%">
</p>

*Join latency from connect to play-ready per bot across the 13 scenarios (in-process harness; superflat 100-bot p50 {S100['joinP50']:.2f} ms, p99 {S100['joinP99']:.2f} ms). Every bot drains the join storm and waits for all bots to join before walking, so join p99 is not mixed with walk load; at high bot counts it reflects admission load during the staggered connect window (800/view 10: {H['joinP50']:.1f} ms p50, {H['joinP99']:,.1f} ms p99).*

### Peak RSS and CPU

<p align="center">
  <img src="docs/perf/v1.2.19/bench-resources.png" alt="v1.2.19 peak RSS and CPU percentage across all 13 scenarios" width="100%">
</p>

*Server and in-process bot clients share one process, so these RSS and CPU figures include the bot clients. The highest peak is {K['rssPeakMb']:,.0f} MiB at 1,000 bots/view 2; 800/view 10 is {H['rssPeakMb']:,.0f} MiB. The external comparison below isolates the server process.*

### Where the time goes

<p align="center">
  <img src="docs/perf/v1.2.19/bench-stages.png" alt="v1.2.19 top tick-stage self time at 800 bots view 10" width="100%">
</p>

*Top tick-stage self times from the median-average 800/view-10 run: {stages}. Full stage table is in the raw logs.*

### Worldgen

<p align="center">
  <img src="docs/perf/v1.2.19/bench-worldgen.png" alt="v1.2.19 Overworld worldgen thread scaling and per-dimension chunks per second" width="100%">
</p>

*`worldgen_bench` v1.2.19 (seed 12345, full terrain+structures+decoration): Overworld {sc_txt} cps; Nether {DIMS['Nether']['1']['cps']:.1f} / {DIMS['Nether']['4']['cps']:.1f} / {DIMS['Nether']['12']['cps']:,.1f} cps (1T/4T/12T); End {DIMS['End']['1']['cps']:.1f} / {DIMS['End']['4']['cps']:,.1f} / {DIMS['End']['12']['cps']:,.1f} cps. Terrain+surface median {TERRAIN['medianUs'] / 1000:.3f} ms/chunk over five runs ({min(TERRAIN['runsUs']) / 1000:.3f}–{max(TERRAIN['runsUs']) / 1000:.3f} ms), hash `{TERRAIN['hash']}`; `worldgen_hash` md5 `cfa1b6d3c337f6f4e3f4da6f0afdd3de`. The 1,000 cps target remains unreached.*

### Compared with Paper, Folia, Purpur and Leaf

<p align="center">
  <img src="docs/perf/v1.2.19/compare-bukkit.png" alt="Same-host external comparison: Ferrite v1.2.19 against Paper, Folia, Purpur and Leaf at 100 and 400 bots" width="100%">
</p>

{comp_table("en")}

#### Comparison method and limits

- **Same host and fresh worlds.** Each server ran in its own cleaned directory under `.depot/compare-v1.2.19/` with `online-mode=false`, `white-list=false`, `enforce-whitelist=false`, `view-distance=8`, `simulation-distance=8`, `level-seed=0`, `max-players=500`, `spawn-protection=0`, on `127.0.0.1:25650`. JVMs: `-Xms1G -Xmx4G` (OpenJDK 25); Ferrite: release LTO `ferrite-server --headless`.
- **Same client, two loads.** The release `ferrite-bench --cli N` external client ran `N=100` and `N=400` bots with 5 ms stagger, 10 s settle and a 30 s walk (one small random movement and `client_tick_end` per second). The `client_tick_end` packet was added to the external client path so vanilla-family servers accept repeated movement; Ferrite ignores it.
- **What is measured.** Join time is per bot from TCP connect to play-ready as seen by the client harness. Peak RSS is `VmHWM` and CPU is `/proc/<pid>/stat` utime+stime divided by wall time (boot excluded from CPU; boot time recorded separately). Throughput is bytes received by all bots divided by total elapsed bot-run time (join/settle plus walk). Bot processes run outside the measured server process.
- **Not measured / limits.** One run per server per load point on a shared host; JVM startup/JIT warmup is not included in join time (boot happens first), but JIT warmup during the 100/400-bot run is. No server-side TPS/MSPT probe is used for non-Ferrite servers. Join latency is not identical to a real client's loading screen: JVM servers generate/send more chunks before the play-ready packet. Folia 400-bot run did not finish joining: connections timed out and the harness aborted. These are fresh 2026-12-21 numbers, not tuned best-case configs. With 100 bots, p99 is the 99th of 100 samples (the second slowest bot), so it sits close to max; with 400 bots it is the 396th of 400. The full report lists p50/p90/p99/max.

{feature_block("en")}<details>
<summary><b>Full release matrix</b> — all 13 bot scenarios, v1.2.19</summary>

<br>

| Scenario | Average | p99 | Peak RSS | Threads | Join p50 / p99 | CPU |
|---|---:|---:|---:|---:|---:|---:|
{matrix_rows("en")}

</details>

<details>
<summary><b>Microbenchmarks and worldgen notes</b> — v1.2.19 release LTO</summary>

<br>

| Workload | v1.2.19 |
|---|---:|
| Overworld scaling 1–12 threads (`worldgen_bench`) | {sc_txt} cps; {SCALING[12]['speedup']:.2f}× at 12T, {SCALING[12]['efficiency']:.1f}% efficiency, p50/p99 at 12T {SCALING[12]['p50']:.2f}/{SCALING[12]['p99']:.2f} ms |
| Nether / End at 12 threads | {DIMS['Nether']['12']['cps']:,.1f} / {DIMS['End']['12']['cps']:,.1f} cps |
| Terrain only, 64 chunks | median {TERRAIN['medianUs'] / 1000:.3f} ms/chunk (5 runs: {", ".join(f"{v / 1000:.4f}" for v in TERRAIN['runsUs'])}), hash `{TERRAIN['hash']}` |
| `worldgen_hash` md5 | `cfa1b6d3c337f6f4e3f4da6f0afdd3de` |

Earlier storage, SLP, pregen and fan-out microbenchmarks are archived under [`docs/perf/`](docs/perf/README.md) and are not carried into the v1.2.19 tables.

</details>

### Previous benchmarks

Earlier reports are reference links only; no old values are reused above: [v1.2.17](docs/perf/v1.2.17/README.md), [v1.2.16](docs/perf/v1.2.16/README.md), [v1.2.15](docs/perf/v1.2.15/README.md), [v1.2.14](docs/perf/v1.2.14/README.md), [v1.2.13](docs/perf/v1.2.13/README.md), [v1.2.12](docs/perf/v1.2.12/README.md), [v1.2.9](docs/perf/v1.2.9/README.md), [v1.2.5](docs/perf/v1.2.5/README.md), [v1.2.3](docs/perf/v1.2.3/README.md), [v1.2.2](docs/perf/v1.2.2/README.md), [v1.2.1](docs/perf/v1.2.1/README.md), [v1.2.0](docs/perf/v1.2.0/README.md), and the archived 1.1.x and comparison notes under [`docs/perf/`](docs/perf/README.md).

---

"""


def performance_ko() -> str:
    stages = ", ".join(f"`{s['scope']}` {s['selfMs']:.1f} ms" for s in STAGE_TOP)
    sc = WG["scaling"]
    sc_txt = ", ".join(f"{r['threads']}T {r['cps']:.1f}" for r in sc)
    return f"""## 성능

이 섹션의 모든 차트와 표는 2026-12-21 공유 12-vCPU Xeon 8358에서 새로 측정한 **v1.2.19 전용** 값입니다. 원본 데이터: [metrics.json](docs/perf/v1.2.19/metrics.json), 상세 표: [v1.2.19 리포트](docs/perf/v1.2.19/README.md), 원시 로그: `docs/perf/v1.2.19/raw/`. 이전 릴리스 값은 표에 이월하지 않았습니다.

### 시나리오별 틱 시간

<p align="center">
  <img src="docs/perf/v1.2.19/latency-tail.png" alt="v1.2.19 13개 시나리오 평균 및 p99 틱 시간: 800봇 view 10 평균 {H['avgMspt']:.2f} ms, p99 {H['p99Mspt']:.2f} ms" width="100%">
</p>

*13개 시나리오 전체, 2회 중앙값(800/view 10은 3회). 800봇/view 10은 50 ms 초과 {H['tickOver50Ms']}회·100 ms 초과 {H['tickOver100Ms']}회(최대 {H['maxMspt']:.1f} ms), 1,000봇/view 2 최대 {K['maxMspt']:.1f} ms, 200봇/view 16 평균 {S['fix200v16']['avgMspt']:.2f} ms·p99 {S['fix200v16']['p99Mspt']:.2f} ms. 공유 호스트의 실행 시작 시점 1분 부하는 {M['session']['loadMin']:.1f}~{M['session']['loadMax']:.1f}였습니다.*

### 봇 접속 지연

<p align="center">
  <img src="docs/perf/v1.2.19/bench-join.png" alt="v1.2.19 13개 시나리오 접속 지연 p50·p99" width="100%">
</p>

*13개 시나리오의 봇별 연결~플레이 준비 완료 지연(인프로세스 하니스; 슈퍼플랫 100봇 p50 {S100['joinP50']:.2f} ms, p99 {S100['joinP99']:.2f} ms). 모든 봇은 접속 폭주를 읽어내며 다른 봇의 접속이 끝날 때까지 기다린 뒤 함께 걷기 때문에 접속 p99에 주행 부하가 섞이지 않습니다. 봇 수가 많으면 접속 창의 유입 부하가 반영됩니다(800/view 10: p50 {H['joinP50']:.1f} ms, p99 {H['joinP99']:,.1f} ms).*

### 피크 RSS와 CPU

<p align="center">
  <img src="docs/perf/v1.2.19/bench-resources.png" alt="v1.2.19 13개 시나리오 피크 RSS와 CPU 비율" width="100%">
</p>

*서버와 인프로세스 봇이 한 프로세스를 공유하므로 RSS·CPU에 봇 클라이언트가 포함됩니다. 최고 피크는 1,000봇/view 2의 {K['rssPeakMb']:,.0f} MiB이고 800/view 10은 {H['rssPeakMb']:,.0f} MiB입니다. 아래 외부 비교는 서버 프로세스만 분리해 측정합니다.*

### 시간이 어디로 가는가

<p align="center">
  <img src="docs/perf/v1.2.19/bench-stages.png" alt="v1.2.19 800봇 view 10 주요 틱 단계 self 시간" width="100%">
</p>

*800/view 10 중앙값 실행의 주요 틱 단계 self 시간: {stages}. 전체 단계 표는 원시 로그에 있습니다.*

### 월드젠

<p align="center">
  <img src="docs/perf/v1.2.19/bench-worldgen.png" alt="v1.2.19 오버월드 월드젠 스레드 스케일링과 차원별 초당 청크" width="100%">
</p>

*`worldgen_bench` v1.2.19(seed 12345, 지형+구조+장식 전체): 오버월드 {sc_txt} cps; 네더 {DIMS['Nether']['1']['cps']:.1f} / {DIMS['Nether']['4']['cps']:.1f} / {DIMS['Nether']['12']['cps']:,.1f} cps(1T/4T/12T); 엔드 {DIMS['End']['1']['cps']:.1f} / {DIMS['End']['4']['cps']:,.1f} / {DIMS['End']['12']['cps']:,.1f} cps. 지형+표면은 5회 중앙값 {TERRAIN['medianUs'] / 1000:.3f} ms/청크({min(TERRAIN['runsUs']) / 1000:.3f}–{max(TERRAIN['runsUs']) / 1000:.3f} ms), 해시 `{TERRAIN['hash']}`, `worldgen_hash` md5 `cfa1b6d3c337f6f4e3f4da6f0afdd3de`. 1,000 cps 목표는 여전히 미달입니다.*

### Paper·Folia·Purpur·Leaf와 비교

<p align="center">
  <img src="docs/perf/v1.2.19/compare-bukkit.png" alt="동일 호스트 외부 비교: Ferrite v1.2.19 대 Paper, Folia, Purpur, Leaf 100·400봇" width="100%">
</p>

{comp_table("ko")}

#### 비교 방법과 한계

- **동일 호스트·새 월드.** 각 서버는 `.depot/compare-v1.2.19/` 아래 정리된 디렉터리에서 `online-mode=false`, `white-list=false`, `enforce-whitelist=false`, `view-distance=8`, `simulation-distance=8`, `level-seed=0`, `max-players=500`, `spawn-protection=0`, `127.0.0.1:25650`으로 실행했습니다. JVM은 `-Xms1G -Xmx4G`(OpenJDK 25), Ferrite는 릴리스 LTO `ferrite-server --headless`입니다.
- **같은 클라이언트, 두 부하.** 릴리스 `ferrite-bench --cli N` 외부 클라이언트로 100·400봇을 5 ms 간격으로 접속시키고 10초 안정화 후 30초 동안 초당 1회 미세 이동과 `client_tick_end`를 보냈습니다. 바닐라 계열 서버가 반복 이동을 허용하도록 외부 클라이언트 경로에 `client_tick_end`를 추가했습니다(Ferrite는 무시).
- **측정 항목.** 접속 시간은 봇별 TCP 연결부터 클라이언트 하니스가 본 플레이 준비 완료까지입니다. 피크 RSS는 `VmHWM`, CPU는 `/proc/<pid>/stat` utime+stime을 벽시계로 나눈 값(부팅 제외, 부팅 시간은 별도 기록)입니다. 처리량은 모든 봇이 받은 바이트를 전체 경과 시간(접속·안정화·주행)으로 나눈 값입니다. 봇 프로세스는 측정 대상 서버 프로세스 밖에서 돕니다.
- **측정하지 않은 것·한계.** 공유 호스트에서 서버·부하별 1회 실행이며, JVM JIT 워밍업은 접속 시간에 포함되지 않지만 100/400봇 실행 중 워밍업은 포함됩니다. Ferrite 외 서버의 TPS/MSPT는 별도 프로브를 쓰지 않았습니다. 접속 시간은 실제 클라이언트 로딩 화면과 같지 않으며 JVM 서버는 플레이 준비 패킷 전에 더 많은 청크를 생성·전송합니다. Folia 400봇은 접속 단계를 끝내지 못했습니다(연결 타임아웃 후 하니스 중단). 2026-12-21 새 측정이며 튜닝한 최적 설정이 아닙니다. 100봇에서 p99는 100개 표본 중 99번째(두 번째로 느린 봇) 값이라 max에 가깝고, 400봇에서는 400개 중 396번째입니다. 전체 리포트에 p50/p90/p99/max가 있습니다.

{feature_block("ko")}<details>
<summary><b>전체 릴리스 매트릭스</b> — v1.2.19 13개 봇 시나리오</summary>

<br>

| 시나리오 | 평균 | p99 | 피크 RSS | 스레드 | 접속 p50 / p99 | CPU |
|---|---:|---:|---:|---:|---:|---:|
{matrix_rows("ko")}

</details>

<details>
<summary><b>마이크로벤치마크 및 월드젠 참고</b> — v1.2.19 릴리스 LTO</summary>

<br>

| 작업 | v1.2.19 |
|---|---:|
| 오버월드 스케일링 1~12스레드 (`worldgen_bench`) | {sc_txt} cps; 12T {SCALING[12]['speedup']:.2f}×, 효율 {SCALING[12]['efficiency']:.1f}%, 12T p50/p99 {SCALING[12]['p50']:.2f}/{SCALING[12]['p99']:.2f} ms |
| 네더 / 엔드 12스레드 | {DIMS['Nether']['12']['cps']:,.1f} / {DIMS['End']['12']['cps']:,.1f} cps |
| 지형만, 64청크 | 중앙값 {TERRAIN['medianUs'] / 1000:.3f} ms/청크 (5회: {", ".join(f"{v / 1000:.4f}" for v in TERRAIN['runsUs'])}), 해시 `{TERRAIN['hash']}` |
| `worldgen_hash` md5 | `cfa1b6d3c337f6f4e3f4da6f0afdd3de` |

이전 저장소·SLP·프리젠·팬아웃 마이크로벤치는 [`docs/perf/`](docs/perf/README.md)에 보관되어 있으며 v1.2.19 표에 이월하지 않습니다.

</details>

### 이전 벤치마크

이전 리포트는 참고 링크만 남기며 위 표에 옛 수치를 재사용하지 않습니다: [v1.2.17](docs/perf/v1.2.17/README.md), [v1.2.16](docs/perf/v1.2.16/README.md), [v1.2.15](docs/perf/v1.2.15/README.md), [v1.2.14](docs/perf/v1.2.14/README.md), [v1.2.13](docs/perf/v1.2.13/README.md), [v1.2.12](docs/perf/v1.2.12/README.md), [v1.2.9](docs/perf/v1.2.9/README.md), [v1.2.5](docs/perf/v1.2.5/README.md), [v1.2.3](docs/perf/v1.2.3/README.md), [v1.2.2](docs/perf/v1.2.2/README.md), [v1.2.1](docs/perf/v1.2.1/README.md), [v1.2.0](docs/perf/v1.2.0/README.md), 그리고 [`docs/perf/`](docs/perf/README.md) 아래 1.1.x·비교 아카이브.

---

"""


def why_en() -> str:
    def pair(s: str, bots: int) -> str:
        return "DNF" if not ok(s, bots) else f"{COMP[(s, bots)]['joinP50']:,.0f} ms"

    r100_others = " · ".join(f"{s.capitalize()} {pair(s, 100)}" for s in ["paper", "folia", "purpur", "leaf"])
    r400_others = " · ".join(f"{s.capitalize()} {pair(s, 400)}" for s in ["paper", "purpur", "leaf"]) + f" · Folia {pair('folia', 400)}"
    return f"""## Why Ferrite is faster

Fresh same-host external run (2026-12-21, Ferrite v1.2.19 release LTO vs Paper 26.3, Folia 26.3, Purpur 26.3 and Leaf 26.3; clean worlds, view-distance 8, seed 0, 100 and 400 bots, one run per load point). No older snapshot is mixed into this section; method and limits are in [Performance](#compared-with-paper-folia-purpur-and-leaf).

### The evidence, reason by reason

| # | Claim | v1.2.19 measurement | Reason (code location) |
|---|---|---|---|
| 1 | Joins stay fast under load | 100 bots join p50 **{cv('ferrite', 100, 'joinP50', '{:.1f}')} ms** vs {r100_others}. 400 bots: **{cv('ferrite', 400, 'joinP50', '{:.1f}')} ms** vs {r400_others} | Rust server has no JIT warmup; accepts are cheap and the client harness sees play-ready quickly. Join definition differs from a real client's loading screen; JVM servers do more chunk work before that packet. |
| 2 | Small memory footprint | External peak RSS at 100 bots: **{rss('ferrite', 100)} MiB** vs Paper {rss('paper', 100)}, Folia {rss('folia', 100)}, Purpur {rss('purpur', 100)}, Leaf {rss('leaf', 100)} MiB. At 400 bots: **{rss('ferrite', 400)} MiB** vs Paper {rss('paper', 400)} and {rss('purpur', 400)} / {rss('leaf', 400)} MiB (Purpur/Leaf) | Native binary with `mimalloc`, lazy registry tables, no JVM heap. JVMs ran with `-Xms1G -Xmx4G`, so part of their RSS is configured heap. |
| 3 | Tick stays inside budget | 800 bots/view 10: **{H['avgMspt']:.2f} ms average, {H['p99Mspt']:.2f} ms p99, max {H['maxMspt']:.1f} ms, {H['tickOver50Ms']} ticks over 50 ms**; 1,000 bots/view 2: {K['avgMspt']:.2f} ms average, {K['p99Mspt']:.2f} ms p99; 200 bots/view 16: {S['fix200v16']['avgMspt']:.2f} ms average, {S['fix200v16']['p99Mspt']:.2f} ms p99 | Regionized parallel ticking means a busy area does not hold one global tick lock (`ferrite-region` scheduler, region-owned entities/fluids/redstone). In-process numbers include bot client CPU; no cross-server MSPT claim is made. |
| 4 | Server CPU stays modest in the external test | 400-bot server process average CPU: **{cv('ferrite', 400, 'cpuPct', '{:.0f}')}%** vs {comp_servers_cpu(400)}; 100-bot: **{cv('ferrite', 100, 'cpuPct', '{:.0f}')}%** vs {comp_servers_cpu(100)}. In-process matrix 800/view 10 reports {H['cpuPct']:.0f}% including bot clients | Native threads, no GC/JIT threads, batched shared packet encoding. CPU is measured as process utime+stime over wall time in the external run; it is bursty during joins and this is not a per-core saturation profile. |
| 5 | Worldgen is pure Rust and parallel | 12 threads **{SCALING[12]['cps']:.1f} chunks/s** (1 thread {SCALING[1]['cps']:.1f}; {SCALING[12]['speedup']:.2f}×, {SCALING[12]['efficiency']:.1f}% efficiency), Nether {DIMS['Nether']['12']['cps']:,.1f} cps, End {DIMS['End']['12']['cps']:,.1f} cps, terrain {TERRAIN['medianUs'] / 1000:.3f} ms/chunk, bit-identical hash `{TERRAIN['hash']}` | Chunk generation is plain Rust with dense feature tiles, fused density tables, memoized bounds/structure starts and SIMD-batched noise. No other-server worldgen numbers exist in this repo, so no comparison is made. |

### Where Ferrite is not better

- **Worldgen is below target.** The 1,000 chunks/s goal is not reached: {SCALING[12]['cps']:.1f} Overworld chunks/s on 12 threads, {SCALING[12]['speedup']:.2f}× over one thread ({SCALING[12]['efficiency']:.1f}% efficiency). At one thread, p50 is {SCALING[1]['p50']:.2f} ms and p99 {SCALING[1]['p99']:.2f} ms per chunk.
- **No tick-time or TPS win over Paper/Purpur/Leaf/Folia is claimed in this run.** The external comparison measures join, server RSS/CPU and received throughput only; it has no server-side TPS/MSPT probe for the JVM servers. Tick times in this README are Ferrite's in-process matrix.
- **Join latency has definition limits.** The harness stops the join timer at the first play-ready packet, which is not the same as a client's loading screen; JVM servers generate and stream more chunks before that point. Folia 400-bot run did not complete joining ({'timed out connections' if not ok('folia', 400) else 'see table'}); Paper 400 joined much more slowly than Ferrite and its p99 reached {cv('paper', 400, 'joinP99', '{:,.0f}')} ms.
- **CPU measurement is average-only and shared-host.** Process CPU is averaged over the run (boot excluded), not peak per-core utilization; the matrix host load ranged {M['session']['loadMin']:.1f}–{M['session']['loadMax']:.1f}. A host with fewer cores or memory still limits how much the parallel scheduler can exploit.
- **Single run per comparison point.** The 2026-12-21 comparison is one fresh run per server per bot load (100 and 400), not a tuned A/B; JVM flags were fixed at `-Xms1G -Xmx4G` and no server was tuned beyond the recorded settings.
- **Plugin coverage is partial.** The embedded JVM host covers 100% of non-NMS methods across 10 core Bukkit/Paper API classes, not the whole ecosystem; NMS plugins are out of scope.
- **The desktop app is Windows only.** There is no Linux desktop GUI; Linux runs `--headless`.
- Sources: [v1.2.19 report](docs/perf/v1.2.19/README.md), [metrics.json](docs/perf/v1.2.19/metrics.json), and raw logs in `docs/perf/v1.2.19/raw/`. Earlier reports are link-only under [Previous benchmarks](#previous-benchmarks).

---

"""


def why_ko() -> str:
    def pair(s: str, bots: int) -> str:
        return "DNF" if not ok(s, bots) else f"{COMP[(s, bots)]['joinP50']:,.0f} ms"

    r100_others = " · ".join(f"{s.capitalize()} {pair(s, 100)}" for s in ["paper", "folia", "purpur", "leaf"])
    r400_others = " · ".join(f"{s.capitalize()} {pair(s, 400)}" for s in ["paper", "purpur", "leaf"]) + f" · Folia {pair('folia', 400)}"
    return f"""## Ferrite가 더 빠른 이유

2026-12-21 같은 호스트에서 새로 실행한 외부 비교입니다(Ferrite v1.2.19 릴리스 LTO 대 Paper 26.3·Folia 26.3·Purpur 26.3·Leaf 26.3; 깨끗한 월드, view-distance 8, seed 0, 100·400봇, 부하별 1회). 이 섹션에는 이전 스냅샷 수치를 섞지 않았고, 방법과 한계는 위 성능 섹션의 비교 파트에 있습니다.

### 이유별 근거

| # | 주장 | v1.2.19 측정값 | 이유 (코드 위치) |
|---|---|---|---|
| 1 | 부하가 늘어도 접속이 빠름 | 100봇 접속 p50 **{cv('ferrite', 100, 'joinP50', '{:.1f}')} ms** 대 {r100_others}. 400봇: **{cv('ferrite', 400, 'joinP50', '{:.1f}')} ms** 대 {r400_others} | Rust 서버는 JIT 워밍업이 없고 접속 수락이 저렴해 클라이언트 하니스가 플레이 준비를 빨리 봅니다. 접속 정의는 실제 클라이언트 로딩 화면과 다르며 JVM 서버는 그 패킷 전에 더 많은 청크 작업을 합니다. |
| 2 | 작은 메모리 | 외부 100봇 피크 RSS: **{rss('ferrite', 100)} MiB** 대 Paper {rss('paper', 100)}, Folia {rss('folia', 100)}, Purpur {rss('purpur', 100)}, Leaf {rss('leaf', 100)} MiB. 400봇: **{rss('ferrite', 400)} MiB** 대 Paper {rss('paper', 400)}, Purpur {rss('purpur', 400)}, Leaf {rss('leaf', 400)} MiB | `mimalloc` 네이티브 바이너리, 지연 로딩 레지스트리, JVM 힙 없음. JVM은 `-Xms1G -Xmx4G`로 실행했으므로 RSS 일부는 설정된 힙입니다. |
| 3 | 틱이 예산 안에 머무름 | 800봇/view 10: **평균 {H['avgMspt']:.2f} ms, p99 {H['p99Mspt']:.2f} ms, 최대 {H['maxMspt']:.1f} ms, 50 ms 초과 {H['tickOver50Ms']}회**; 1,000봇/view 2: 평균 {K['avgMspt']:.2f} ms, p99 {K['p99Mspt']:.2f} ms; 200봇/view 16: 평균 {S['fix200v16']['avgMspt']:.2f} ms, p99 {S['fix200v16']['p99Mspt']:.2f} ms | 리전 병렬 틱이라 붐비는 구역이 전역 틱 락을 잡지 않습니다(`ferrite-region` 스케줄러, 리전 소유 엔티티·유체·레드스톤). 인프로세스 수치는 봇 CPU를 포함하며 서버 간 MSPT 우위를 주장하지 않습니다. |
| 4 | 외부 테스트에서 서버 CPU가 낮음 | 400봇 서버 프로세스 평균 CPU: **{cv('ferrite', 400, 'cpuPct', '{:.0f}')}%** 대 {comp_servers_cpu(400)}; 100봇: **{cv('ferrite', 100, 'cpuPct', '{:.0f}')}%** 대 {comp_servers_cpu(100)}. 인프로세스 매트릭스 800/view 10은 봇 포함 {H['cpuPct']:.0f}% | 네이티브 스레드, GC/JIT 스레드 없음, 공유 패킷 배치 인코딩. CPU는 외부 실행에서 프로세스 utime+stime/벽시계로 측정했고 접속 구간에 몰리며 코어별 포화 프로필은 아닙니다. |
| 5 | 월드젠이 순수 Rust 병렬 | 12스레드 **{SCALING[12]['cps']:.1f} chunks/s**(1스레드 {SCALING[1]['cps']:.1f}; {SCALING[12]['speedup']:.2f}×, 효율 {SCALING[12]['efficiency']:.1f}%), 네더 {DIMS['Nether']['12']['cps']:,.1f} cps, 엔드 {DIMS['End']['12']['cps']:,.1f} cps, 지형 {TERRAIN['medianUs'] / 1000:.3f} ms/청크, 비트 동일 해시 `{TERRAIN['hash']}` | 청크 생성이 JVM 없는 순수 Rust이며 조밀 피처 타일, 합쳐진 밀도 테이블, 메모화 경계·구조 시작점, SIMD 배치 노이즈를 씁니다. 저장소에 다른 서버 월드젠 수치가 없어 비교하지 않습니다. |

### Ferrite가 더 낫지 않은 부분

- **월드젠은 목표 미달입니다.** 1,000 chunks/s 목표는 못 달성했습니다: 12스레드 오버월드 {SCALING[12]['cps']:.1f} chunks/s, 1스레드 대비 {SCALING[12]['speedup']:.2f}×(효율 {SCALING[12]['efficiency']:.1f}%). 1스레드 p50 {SCALING[1]['p50']:.2f} ms, p99 {SCALING[1]['p99']:.2f} ms/청크입니다.
- **이번 실행에서 Paper·Purpur·Leaf·Folia 대비 틱 시간·TPS 우위는 주장하지 않습니다.** 외부 비교는 접속, 서버 RSS/CPU, 수신 처리량만 측정하며 JVM 서버의 서버 측 TPS/MSPT 프로브는 없습니다. 이 문서의 틱 시간은 Ferrite 인프로세스 매트릭스입니다.
- **접속 지연 정의의 한계.** 하니스는 첫 플레이 준비 패킷에서 접속 타이머를 멈추므로 실제 클라이언트 로딩 화면과 같지 않고, JVM 서버는 그 전에 더 많은 청크를 생성·전송합니다. Folia 400봇 실행은 접속을 완료하지 못했고(연결 타임아웃), Paper 400봇도 Ferrite보다 훨씬 느리게 접속했으며 p99가 {cv('paper', 400, 'joinP99', '{:,.0f}')} ms였습니다.
- **CPU는 평균값이며 공유 호스트입니다.** 프로세스 CPU는 실행 전체 평균(부팅 제외)이고 코어별 피크가 아니며, 매트릭스 호스트 부하는 {M['session']['loadMin']:.1f}~{M['session']['loadMax']:.1f}였습니다. 코어·메모리가 적은 호스트에서는 병렬 스케줄러의 이점이 제한됩니다.
- **비교 지점당 1회 실행.** 2026-12-21 비교는 서버·부하(100·400봇)별 새 실행 1회이며 튜닝한 A/B가 아닙니다. JVM 플래그는 `-Xms1G -Xmx4G`로 고정했고 기록한 설정 외 튜닝은 하지 않았습니다.
- **플러그인 범위는 부분적입니다.** 내장 JVM 호스트는 핵심 Bukkit/Paper API 10개 클래스의 비-NMS 메서드 100%를 덮지만 전체 생태계는 아니며 NMS 플러그인은 범위 밖입니다.
- **데스크톱 앱은 Windows 전용입니다.** Linux 데스크톱 GUI는 없고 Linux는 `--headless`로 실행합니다.
- 출처: [v1.2.19 리포트](docs/perf/v1.2.19/README.md), [metrics.json](docs/perf/v1.2.19/metrics.json), `docs/perf/v1.2.19/raw/` 원시 로그. 이전 리포트는 [이전 벤치마크](#이전-벤치마크)에 링크만 남깁니다.

---

"""


def comp_servers_cpu(bots: int) -> str:
    parts = []
    for s in ["paper", "folia", "purpur", "leaf"]:
        if ok(s, bots):
            parts.append(f"{s.capitalize()} {cv(s, bots, 'cpuPct', '{:.0f}')}%")
        else:
            parts.append(f"{s.capitalize()} DNF")
    return ", ".join(parts)


def feature_table() -> str:
    return f"""| Dimension | **Ferrite v1.2.19** | Paper 26.3 | Folia 26.3 | Purpur 26.3 | Leaf 26.3 |
|---|---|---|---|---|---|
| **Language & Runtime** | **Pure Rust** (`mimalloc`, zero GC) | Java (HotSpot JVM) | Java (HotSpot JVM) | Java (HotSpot JVM) | Java (HotSpot JVM) |
| **Tick Threading** | **Folia-style parallel regions** + lock-free handoff | Single main tick thread | Regionized multithreading | Single main tick thread | Single main tick thread |
| **External 100-bot join p50 / peak RSS** | **{cv('ferrite', 100, 'joinP50', '{:.1f}')} ms / {rss('ferrite', 100)} MiB** | {cv('paper', 100, 'joinP50', '{:,.0f}')} ms / {rss('paper', 100)} MiB | {cv('folia', 100, 'joinP50', '{:,.0f}')} ms / {rss('folia', 100)} MiB | {cv('purpur', 100, 'joinP50', '{:,.0f}')} ms / {rss('purpur', 100)} MiB | {cv('leaf', 100, 'joinP50', '{:,.0f}')} ms / {rss('leaf', 100)} MiB |
| **External 400-bot join p50 / peak RSS** | **{cv('ferrite', 400, 'joinP50', '{:.1f}')} ms / {rss('ferrite', 400)} MiB** | {cv('paper', 400, 'joinP50', '{:,.0f}')} ms / {rss('paper', 400)} MiB | {'DNF' if not ok('folia', 400) else f"{cv('folia', 400, 'joinP50', '{:,.0f}')} ms / {rss('folia', 400)} MiB"} | {cv('purpur', 400, 'joinP50', '{:,.0f}')} ms / {rss('purpur', 400)} MiB | {cv('leaf', 400, 'joinP50', '{:,.0f}')} ms / {rss('leaf', 400)} MiB |
| **Worldgen Parity** | **Bit-exact 26.3** (`{TERRAIN['hash']}`), pure Rust (**{SCALING[12]['cps']:.1f} ch/s** at 12T) | Vanilla JVM | Vanilla JVM | Vanilla JVM | Vanilla JVM |
| **Chunk Fan-out** | **Zero-copy `SharedFramedBytes`** + TLS `encode_to_arc` | Per-connection / netty | Per-connection / netty | Per-connection / netty | Per-connection / netty |
| **Storage Format** | **`.fworld` v4** (incremental zstd/LZ4 + xxh32) & Anvil | Anvil (`.mca`) | Anvil (`.mca`) | Anvil (`.mca`) | Anvil (`.mca`) |
| **Plugin Ecosystem** | **Dual-path**: Embedded JVM (`.jar`) + auto `.jar` → **Rust C-ABI v2** | Bukkit / Spigot / Paper `.jar` | Folia-compatible `.jar` | Bukkit / Spigot / Paper `.jar` | Paper-compatible `.jar` |
| **Operations & UI** | **Tauri 2 Windows App**, Prometheus `/metrics`, RCON, `/profile` | CLI + Spark | CLI + Spark | CLI + Spark | CLI + Spark |"""


def feature_block(lang: str) -> str:
    if lang == "en":
        return f"""#### Architecture & Feature Comparison

{feature_table()}

The like-for-like numbers are from the fresh 2026-12-21 same-host external run (clean worlds, view-distance 8, seed 0, same bot client, one run per load point); see [Performance](#compared-with-paper-folia-purpur-and-leaf) for method and limits. JVM servers ran `-Xms1G -Xmx4G`.

"""
    return f"""#### 아키텍처 및 기능 비교

{feature_table()}

같은 조건의 수치는 2026-12-21 동일 호스트 외부 실행(깨끗한 월드, view-distance 8, seed 0, 같은 봇 클라이언트, 부하별 1회)에서 가져왔습니다. 방법과 한계는 위 성능 섹션의 비교 파트를 참고하세요. JVM 서버는 `-Xms1G -Xmx4G`로 실행했습니다.

"""


def replace_section(text: str, start: str, end: str, new: str) -> str:
    i = text.index(start)
    j = text.index(end, i)
    return text[:i] + new + text[j:]


def main() -> None:
    en = (ROOT / "README.md").read_text()
    en = replace_section(en, "## Key results\n", "---\n\n## Quick Start & Deployment", key_en())
    en = replace_section(en, "## Performance\n", "---\n\n## Why Ferrite is faster", performance_en())
    en = replace_section(en, "## Why Ferrite is faster\n", "---\n\n## The Windows App", why_en())
    row = "| [`docs/perf/v1.2.19/README.md`](docs/perf/v1.2.19/README.md) | `v1.2.19` 릴리스 LTO 전체 매트릭스: 13개 봇 시나리오, 월드젠 1~12스레드·전 차원, 지형 5회, Paper/Folia/Purpur/Leaf 동일 호스트 100/400봇 비교 |"
    if "docs/perf/v1.2.19/README.md`]" not in en:
        anchor = "| [`docs/perf/v1.2.17/README.md`](docs/perf/v1.2.17/README.md) |"
        en = en.replace(anchor, row + "\n" + anchor, 1)
        en = en.replace("`v1.2.17` 릴리스 LTO 전체 매트릭스:", "`v1.2.17` 이전 전체 매트릭스:", 1)
    en = en.replace("---\n\n---\n\n", "---\n\n")
    (ROOT / "README.md").write_text(en)

    ko = (ROOT / "README.ko.md").read_text()
    ko = replace_section(ko, "## 핵심 결과\n", "---\n\n## 빠른 시작 및 배포", key_ko())
    ko = replace_section(ko, "## 성능\n", "---\n\n## Ferrite가 더 빠른 이유", performance_ko())
    ko = replace_section(ko, "## Ferrite가 더 빠른 이유\n", "---\n\n## 윈도우 앱", why_ko())
    if "docs/perf/v1.2.19/README.md`]" not in ko:
        anchor = "| [`docs/perf/v1.2.17/README.md`](docs/perf/v1.2.17/README.md) |"
        ko = ko.replace(anchor, row + "\n" + anchor, 1)
        ko = ko.replace("`v1.2.17` 릴리스 LTO 전체 매트릭스:", "`v1.2.17` 이전 전체 매트릭스:", 1)
    ko = ko.replace("---\n\n---\n\n", "---\n\n")
    (ROOT / "README.ko.md").write_text(ko)
    print("updated README.md and README.ko.md")


if __name__ == "__main__":
    main()
