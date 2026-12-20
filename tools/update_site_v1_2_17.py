#!/usr/bin/env python3
"""Refresh the static site performance section, i18n strings, charts and official baseline
with fresh v1.2.17 measurements from docs/perf/v1.2.17/metrics.json."""
from __future__ import annotations

import json
import re
import shutil
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "docs" / "perf" / "v1.2.17"
SITE = ROOT / "site"
M = json.loads((OUT / "metrics.json").read_text())
S = {s["id"].split("-", 1)[1]: s for s in M["scenarios"]}
COMP = {(r["server"], r["bots"]): r for r in M["comparison"]}
H, K = S["fix800v10"], S["fix1000v2"]
WG = M["worldgen"]
SCALING = {r["threads"]: r for r in WG["scaling"]}
DIMS = {d["dimension"]: d for d in WG["dimensions"]}
TERRAIN = M["terrain"]
LOAD_MIN, LOAD_MAX = M["session"]["loadMin"], M["session"]["loadMax"]

LABELS = {
    "sf100": "100 · Superflat",
    "sf400": "400 · Superflat",
    "fix100": "100 · Fixture view 2",
    "fix400v2": "400 · Fixture view 2",
    "fix400v6": "400 · Fixture view 6",
    "fix800v6": "800 · Fixture view 6",
    "fix400v10": "400 · Fixture view 10",
    "fix800v10": "800 · view 10",
    "fix200v16": "200 · Fixture view 16",
    "fix1000v2": "1,000 · view 2",
    "storm": "400 · 1 ms join storm",
    "still": "800 · standing still",
    "forceload": "400 · forceload ×10",
}


def ok(s: str, b: int) -> bool:
    r = COMP.get((s, b))
    return bool(r and r["status"] == "ok")


def j(s: str, b: int, field: str, fmt: str) -> str:
    return fmt.format(COMP[(s, b)][field]) if ok(s, b) else "DNF"


def main() -> None:
    # --- charts ---
    assets = SITE / "assets"
    swaps = {
        "bench-latency-tail.png": "latency-tail.png",
        "bench-stages.png": "bench-stages.png",
        "bench-worldgen.png": "bench-worldgen.png",
        "bench-micro.png": "compare-bukkit.png",
        "compare-bukkit.png": "compare-bukkit.png",
    }
    for dst, src in swaps.items():
        shutil.copyfile(OUT / src, assets / dst)
    print("copied charts")

    # --- index.html ---
    html = (SITE / "index.html").read_text()
    html = html.replace("v1.2.16", "v1.2.17").replace("v1216", "v1217")

    # meta tags
    desc = (f'<meta name="description" content="Ferrite는 Minecraft Java 26.3(protocol 777)을 위한 '
            f'Folia-style 리전 멀티스레딩 Rust 서버입니다. 800봇 view 10에서 {H["avgMspt"]:.2f} ms, '
            f'월드젠 {SCALING[12]["cps"]:.1f} ch/s, Paper·Folia·Purpur·Leaf와 동일 호스트 비교.">')
    html = re.sub(r'<meta name="description" content="[^"]*">', lambda _: desc, html, count=1)
    og = (f'<meta property="og:description" content="Folia-style 리전 멀티스레딩, 순수 Rust 월드젠과 '
          f'.fworld v4 zstd 스토리지. v1.2.17 전체 실측 벤치마크와 Paper·Folia·Purpur·Leaf 동일 호스트 비교.">')
    html = re.sub(r'<meta property="og:description" content="[^"]*">', lambda _: og, html, count=1)
    html = html.replace('assets/bench-latency-tail.png?v=1215', 'assets/bench-latency-tail.png?v=1217')
    html = html.replace('assets/styles.css?v=1215', 'assets/styles.css?v=1217')
    html = html.replace('assets/logo.svg?v=1215b', 'assets/logo.svg?v=1217')
    html = html.replace('assets/i18n.js?v=1215', 'assets/i18n.js?v=1217')
    html = html.replace('assets/app.js?v=1215', 'assets/app.js?v=1217')

    # hero terminal
    old_pre = re.search(r'<pre class="terminal-body">.*?</pre>', html, re.S)
    assert old_pre
    new_pre = f'''<pre class="terminal-body"><span class="dim">$</span> BOTS_ONLY_FIXTURE=1 BOTS_SERVER_VIEW=10 BOTS_VIEW=10 \\
  BOTS_SEND_QUEUE_BYTES=16777216 BOTS_STAGGER_MS=5 \\
  ./ferrite-bench 800

<span class="dim">fixture workload:</span> bots=800, joined=800/800
<span class="dim">fixture join phase:</span> {800 / H["joinsPerSec"]:.2f} s, {H["joinsPerSec"]:.1f} joins/s
<span class="dim">fixture mspt distribution:</span>
  p50=<span class="ok">{H["p50Mspt"]:.2f}</span>  p90=<span class="ok">{H["p90Mspt"]:.2f}</span>
  p99=<span class="warn">{H["p99Mspt"]:.2f}</span>
<span class="dim">fixture:</span> bots=800, avg_mspt=<span class="hot">{H["avgMspt"]:.2f}</span>,
  rss_peak_mb={H["rssPeakMb"]:.1f}, samples={H["tickSamples"]}
<span class="dim">terrain+surface:</span> <span class="ok">{TERRAIN["medianUs"] / 1000:.3f} ms/ch</span> (hash {TERRAIN["hash"]})</pre>'''
    html = html[:old_pre.start()] + new_pre + html[old_pre.end():]
    old_foot = re.search(r'<div class="terminal-foot">.*?</div>', html, re.S)
    assert old_foot
    html = (
        html[:old_foot.start()]
        + f'<div class="terminal-foot">\n            <span><b>{H["avgMspt"]:.2f} ms</b> avg MSPT</span>\n            <span><b>{H["p99Mspt"]:.2f} ms</b> p99</span>\n            <span class="ok" data-i18n="hero.finished">800/800 완주</span>\n          </div>'
        + html[old_foot.end():]
    )

    # stats cards
    cards = f'''<section class="stats" aria-label="주요 수치" data-i18n-aria="stats.aria">
      <div class="stat glass">
        <span class="stat-k" data-i18n="stats.800.label">800봇 · view 10</span>
        <strong>{H["avgMspt"]:.2f}<span>ms</span></strong>
        <span class="stat-sub" data-i18n="stats.800.sub">평균 MSPT · p99 {H["p99Mspt"]:.2f} ms</span>
      </div>
      <div class="stat glass">
        <span class="stat-k" data-i18n="stats.1000.label">1,000봇 · view 2</span>
        <strong>{K["avgMspt"]:.2f}<span>ms</span></strong>
        <span class="stat-sub" data-i18n="stats.1000.sub">평균 MSPT · p99 {K["p99Mspt"]:.2f} ms · {K["rssPeakMb"]:,.0f} MiB</span>
      </div>
      <div class="stat glass">
        <span class="stat-k" data-i18n="stats.fanout.label">피크 RSS · 800봇</span>
        <strong>{H["rssPeakMb"]:,.0f}<span>MiB</span></strong>
        <span class="stat-sub" data-i18n="stats.fanout.sub">view 10 · 서버+봇 · {H["tickOver50Ms"]} ticks &gt; 50 ms</span>
      </div>
      <div class="stat glass">
        <span class="stat-k" data-i18n="stats.worldgen.label">월드젠 · 12 threads</span>
        <strong>{SCALING[12]["cps"]:.1f}<span>ch/s</span></strong>
        <span class="stat-sub" data-i18n="stats.worldgen.sub">Overworld 12T · 1T {SCALING[1]["cps"]:.1f} · 순수 Rust</span>
      </div>
    </section>'''
    new_cards = re.sub(r'<section class="stats".*?</section>', cards, html, count=1, flags=re.S)
    assert new_cards != html or 'data-i18n-aria="stats.aria"' in html
    html = new_cards

    html = html.replace('공식 v1.2.16 전체 매트릭스 기록이 기준선으로 포함됩니다.', '공식 v1.2.17 전체 매트릭스 기록이 기준선으로 포함됩니다.')
    # performance section
    rows = []
    for key in sorted(S, key=lambda k: -S[k]["avgMspt"]):
        s = S[key]
        cls = ' class="highlight"' if key == "fix800v10" else ""
        badge = '<span class="row-badge">EXTREME</span>' if key == "fix800v10" else ""
        rows.append(
            f'              <tr{cls}><td>{badge}{LABELS[key]}</td><td>{s["avgMspt"]:.2f} ms</td>'
            f'<td>{s["p99Mspt"]:.2f} ms</td><td>{s["rssPeakMb"]:,.1f} MiB</td></tr>'
        )
    matrix_html = "\n".join(rows)

    comp_rows = []
    server_labels = {
        "ferrite": "Ferrite v1.2.17",
        "paper": "Paper 26.3",
        "folia": "Folia 26.3",
        "purpur": "Purpur 26.3",
        "leaf": "Leaf 26.3",
    }
    for s in ["ferrite", "paper", "folia", "purpur", "leaf"]:
        j100 = f"{COMP[(s, 100)]['joinP50']:.1f} ms" if s == "ferrite" and ok(s, 100) else (f"{COMP[(s, 100)]['joinP50']:,.0f} ms" if ok(s, 100) else "DNF")
        j400 = f"{COMP[(s, 400)]['joinP50']:.1f} ms" if s == "ferrite" and ok(s, 400) else (f"{COMP[(s, 400)]['joinP50']:,.0f} ms" if ok(s, 400) else "DNF")
        r100 = f"{COMP[(s, 100)]['rssPeakMb']:,.0f} MiB" if ok(s, 100) else "DNF"
        r400 = f"{COMP[(s, 400)]['rssPeakMb']:,.0f} MiB" if ok(s, 400) else "DNF"
        cls = ' class="highlight"' if s == "ferrite" else ""
        if s == "ferrite":
            j100, j400 = f"<b>{j100}</b>", f"<b>{j400}</b>"
            r100, r400 = f"<b>{r100}</b>", f"<b>{r400}</b>"
        comp_rows.append(
            f'            <tr{cls}><td>{server_labels[s]}</td><td>{j100}</td><td>{r100}</td>'
            f'<td>{j400}</td><td>{r400}</td></tr>'
        )
    comp_html = "\n".join(comp_rows)

    perf = f'''<section class="section" id="performance">
      <div class="section-head split">
        <div>
          <span class="kicker">MEASURED, NOT MARKETED</span>
          <h2 data-i18n="perf.title">v1.2.17 실측 성능</h2>
        </div>
        <p data-i18n-html="perf.lede">공유 12-vCPU Xeon 8358, <code>--release</code>, <code>lto = "fat"</code>. 절대값은 세션마다 흔들리며, 원시 로그와 재측정을 모두 공개합니다.</p>
      </div>

      <p class="fineprint" data-i18n-html="perf.v1217">
        v1.2.17은 v1.2.16 이후의 후속 릴리스로 제작 결과·인벤토리 동기화 수정, 물고기 수중 호흡 틱 수정, 월드젠 고정 높이맵·피처 지형 캐시 수정, 로케이터 소스 프레임 캐시를 포함합니다.
        2026-12-20 릴리스 LTO 재실행에서 800봇 view 10은 평균 {H["avgMspt"]:.2f} ms·p99 {H["p99Mspt"]:.2f} ms·피크 RSS {H["rssPeakMb"]:,.0f} MiB(50 ms 초과 {H["tickOver50Ms"]}회), 1,000봇 view 2는 평균 {K["avgMspt"]:.2f} ms·p99 {K["p99Mspt"]:.2f} ms·{K["rssPeakMb"]:,.0f} MiB였습니다.
        월드젠은 1스레드 {SCALING[1]["cps"]:.1f} → 12스레드 {SCALING[12]["cps"]:.1f} ch/s({SCALING[12]["speedup"]:.2f}×), 지형+표면은 {TERRAIN["medianUs"] / 1000:.3f} ms/청크(5회 중앙값, 해시 동일)이며 1,000 ch/s 목표는 아직 미달입니다.
        같은 호스트에서 Paper 26.3·Folia 26.3·Purpur 26.3·Leaf 26.3과 100/400봇 외부 비교도 새로 측정했습니다.
        <a href="https://github.com/yxshadxw/ferrite-mc/blob/main/docs/perf/v1.2.17/README.md" target="_blank" rel="noreferrer">v1.2.17 전체 리포트 →</a> ·
        <a href="https://github.com/yxshadxw/ferrite-mc/blob/main/docs/release-notes-v1.2.17.md" target="_blank" rel="noreferrer">릴리즈 노트 →</a>
      </p>

      <div class="perf-charts">
        <figure class="perf-chart glass">
          <img src="assets/bench-latency-tail.png?v=1217" alt="Ferrite v1.2.17 13개 시나리오의 평균·p99 틱 시간" width="2200" height="1810" loading="lazy">
          <figcaption data-i18n="perf.chart.latency">13개 전체 시나리오의 평균·p99 틱 시간(v1.2.17 전용). 800봇 view 10은 평균 {H["avgMspt"]:.2f} ms·p99 {H["p99Mspt"]:.2f} ms입니다.</figcaption>
        </figure>
      </div>

      <div class="compare glass">
        <h3 data-i18n="perf.compare.title">다른 서버와 비교</h3>
        <table>
          <thead>
            <tr><th data-i18n="perf.compare.server">서버</th><th data-i18n="perf.compare.join">100봇 접속 p50</th><th data-i18n="perf.compare.rss">100봇 피크 RSS</th><th data-i18n="perf.compare.join400">400봇 접속 p50</th><th data-i18n="perf.compare.rss400">400봇 피크 RSS</th></tr>
          </thead>
          <tbody>
{comp_html}
          </tbody>
        </table>
        <p data-i18n="perf.compare.note">2026-12-20 같은 호스트에서 깨끗한 월드·view-distance 8·seed 0·같은 외부 봇 클라이언트로 새로 측정했습니다. 100봇 접속 p50 Ferrite {j('ferrite', 100, 'joinP50', '{:.1f}')} ms 대 Paper {j('paper', 100, 'joinP50', '{:,.0f}')} ms·Folia {j('folia', 100, 'joinP50', '{:,.0f}')} ms·Purpur {j('purpur', 100, 'joinP50', '{:,.0f}')} ms·Leaf {j('leaf', 100, 'joinP50', '{:,.0f}')} ms, 피크 RSS {j('ferrite', 100, 'rssPeakMb', '{:,.0f}')} MiB 대 Paper {j('paper', 100, 'rssPeakMb', '{:,.0f}')}·Folia {j('folia', 100, 'rssPeakMb', '{:,.0f}')}·Purpur {j('purpur', 100, 'rssPeakMb', '{:,.0f}')}·Leaf {j('leaf', 100, 'rssPeakMb', '{:,.0f}')} MiB입니다. 400봇은 Ferrite {j('ferrite', 400, 'joinP50', '{:.1f}')} ms·{j('ferrite', 400, 'rssPeakMb', '{:,.0f}')} MiB이며 Folia는 접속 단계를 끝내지 못했습니다. JVM은 -Xms1G -Xmx4G로 실행한 부하별 1회 측정이며 튜닝한 A/B가 아닙니다.</p>
      </div>

      <div class="perf-charts two">
        <figure class="perf-chart glass">
          <img src="assets/bench-stages.png?v=1217" alt="800봇 view 10의 v1.2.17 틱 단계별 self 시간" width="2200" height="1710" loading="lazy">
          <figcaption data-i18n="perf.chart.stages">800봇 view 10의 틱 시간을 단계별 self 시간으로 분해했습니다(v1.2.17 중앙값 실행).</figcaption>
        </figure>
        <figure class="perf-chart glass">
          <img src="assets/bench-worldgen.png?v=1217" alt="v1.2.17 월드젠 스레드 스케일링과 차원별 처리량, 시드 12345" width="2200" height="1120" loading="lazy">
          <figcaption data-i18n="perf.chart.worldgen">월드젠 스레드 스케일링(1–12스레드)과 차원별 처리량. 시드 12345, 지형·구조물·데코레이션 포함, v1.2.17 릴리스 LTO.</figcaption>
        </figure>
      </div>

      <div class="perf-layout">
        <div class="perf-table glass">
          <table>
            <caption class="sr-only" data-i18n="perf.caption">Ferrite v1.2.17 봇 부하별 평균 및 p99 MSPT</caption>
            <thead>
              <tr><th data-i18n="perf.th.scenario">시나리오</th><th data-i18n="perf.th.avg">평균</th><th data-i18n="perf.th.p99">p99</th><th data-i18n="perf.th.rss">피크 RSS</th></tr>
            </thead>
            <tbody>
{matrix_html}
            </tbody>
          </table>
          <div class="table-foot">
            <span data-i18n="perf.foot">30초 주행 · 시나리오별 서버 view 표기 · 인프로세스 하니스</span>
            <a href="https://github.com/yxshadxw/ferrite-mc/blob/main/docs/perf/v1.2.17/README.md" target="_blank" rel="noreferrer" data-i18n="perf.report">전체 리포트 →</a>
          </div>
        </div>

        <div class="perf-cards">
          <div class="mini glass">
            <span class="mini-k" data-i18n="perf.mini.stream.k">800봇 · view 10</span>
            <strong>{H["avgMspt"]:.2f} <em>ms</em></strong>
            <p data-i18n="perf.mini.stream.body">평균 {H["avgMspt"]:.2f} ms, p99 {H["p99Mspt"]:.2f} ms. 50 ms 초과 {H["tickOver50Ms"]}회, 스레드 {H["threads"]}개입니다.</p>
          </div>
          <div class="mini glass">
            <span class="mini-k" data-i18n="perf.mini.worldgen.k">월드젠 · 12스레드</span>
            <strong>{SCALING[12]["cps"]:.1f} <em>ch/s</em></strong>
            <p data-i18n="perf.mini.worldgen.body">Overworld 12스레드. 1스레드 {SCALING[1]["cps"]:.1f} ch/s, 네더 {DIMS["Nether"]["12"]["cps"]:,.1f} cps, 엔드 {DIMS["End"]["12"]["cps"]:,.1f} cps입니다. 지형 해시는 바닐라와 비트 동일합니다.</p>
          </div>
          <div class="mini glass">
            <span class="mini-k" data-i18n="perf.mini.storage.k">지형+표면 · 64청크</span>
            <strong>{TERRAIN["medianUs"] / 1000:.3f} <em>ms</em></strong>
            <p data-i18n="perf.mini.storage.body">v1.2.17 지형+표면 5회 중앙값({min(TERRAIN["runsUs"]) / 1000:.3f}–{max(TERRAIN["runsUs"]) / 1000:.3f} ms/청크), 해시 {TERRAIN["hash"]}.</p>
          </div>
          <div class="mini glass">
            <span class="mini-k" data-i18n="perf.mini.slp.k">1,000봇 · view 2</span>
            <strong>{K["avgMspt"]:.2f} <em>ms</em></strong>
            <p data-i18n="perf.mini.slp.body">평균 MSPT, p99 {K["p99Mspt"]:.2f} ms, 피크 RSS {K["rssPeakMb"]:,.0f} MiB입니다.</p>
          </div>
          <div class="mini glass">
            <span class="mini-k" data-i18n="perf.mini.pregen.k">200봇 · view 16</span>
            <strong>{S["fix200v16"]["avgMspt"]:.2f} <em>ms</em></strong>
            <p data-i18n="perf.mini.pregen.body">평균 MSPT, p99 {S["fix200v16"]["p99Mspt"]:.2f} ms, 피크 RSS {S["fix200v16"]["rssPeakMb"]:,.0f} MiB입니다.</p>
          </div>
        </div>
      </div>

      <p class="fineprint" data-i18n="perf.fineprint">
        v1.2.17 13개 시나리오 매트릭스는 2026-12-20 공유 12-vCPU Xeon 8358에서 지표별 중앙값(시나리오당 2회, 800/view 10은 3회)으로 새로 측정했습니다.
        800/view 10은 평균 {H["avgMspt"]:.2f} ms·p99 {H["p99Mspt"]:.2f} ms·최대 {H["maxMspt"]:.1f} ms·피크 RSS {H["rssPeakMb"]:,.0f} MiB(50 ms 초과 {H["tickOver50Ms"]}회), 1,000/view 2는 평균 {K["avgMspt"]:.2f} ms·p99 {K["p99Mspt"]:.2f} ms·{K["rssPeakMb"]:,.0f} MiB, 200/view 16은 평균 {S["fix200v16"]["avgMspt"]:.2f} ms·p99 {S["fix200v16"]["p99Mspt"]:.2f} ms입니다.
        월드젠은 12스레드 {SCALING[12]["cps"]:.1f} ch/s(1스레드 {SCALING[1]["cps"]:.1f}, 네더 {DIMS["Nether"]["12"]["cps"]:,.1f}, 엔드 {DIMS["End"]["12"]["cps"]:,.1f}; {SCALING[12]["speedup"]:.2f}×), 지형+표면은 {TERRAIN["medianUs"] / 1000:.3f} ms/청크(5회 중앙값)이며 1,000 ch/s 목표는 아직 미달입니다.
        외부 비교는 Ferrite v1.2.17 릴리스 LTO 대 Paper/Folia/Purpur/Leaf 26.3을 같은 호스트에서 100·400봇으로 부하별 1회 측정한 값이며, Folia 400봇은 접속을 완료하지 못했습니다. 시작 시점 1분 부하 {LOAD_MIN:.1f}–{LOAD_MAX:.1f}의 공유 호스트이므로 원시 로그와 함께 읽어야 합니다.
      </p>

      <div class="perf-charts">
        <figure class="perf-chart glass">
          <img src="assets/compare-bukkit.png?v=1217" alt="동일 호스트 외부 비교: Ferrite v1.2.17 대 Paper, Folia, Purpur, Leaf 100·400봇" width="2200" height="1560" loading="lazy">
          <figcaption data-i18n="perf.chart.compare">같은 호스트 외부 비교: Ferrite v1.2.17과 Paper·Folia·Purpur·Leaf의 100/400봇 접속 지연, 피크 RSS, CPU, 처리량입니다.</figcaption>
        </figure>
      </div>
    </section>'''
    perf_re = re.compile(r'<section class="section" id="performance">.*?</section>', re.S)
    assert perf_re.search(html)
    html = perf_re.sub(lambda _: perf, html, count=1)
    (SITE / "index.html").write_text(html)
    print("updated site/index.html")

    # --- i18n ---
    path = SITE / "assets" / "i18n.js"
    js = (
        path.read_text()
        .replace('"perf.v1216"', '"perf.v1217"')
        .replace("v1.2.16", "v1.2.17")
        .replace("v1216", "v1217")
    )
    en_part, ko_part = js.split("  const KO = {", 1)
    ko_block, tail = ko_part.split("  const meta = {", 1)

    en = {
        "meta.description": f"Ferrite is a Folia-style regionized multithreaded Minecraft Java 26.3 (protocol 777) server written in Rust. {H['avgMspt']:.2f} ms at 800 bots view 10, {SCALING[12]['cps']:.1f} chunks/s worldgen at 12 threads, fresh Paper/Folia/Purpur/Leaf comparison.",
        "meta.ogDescription": "Folia-style region multithreading, pure-Rust worldgen and .fworld v4 zstd storage. v1.2.17 full benchmark matrix and same-host Paper/Folia/Purpur/Leaf comparison.",
        "hero.finished": "800/800 finished",
        "stats.800.label": "800 bots · view 10",
        "stats.800.sub": f"Avg MSPT · p99 {H['p99Mspt']:.2f} ms",
        "stats.1000.label": "1,000 bots · view 2",
        "stats.1000.sub": f"Avg MSPT · p99 {K['p99Mspt']:.2f} ms · {K['rssPeakMb']:,.0f} MiB",
        "stats.fanout.label": "Peak RSS · 800 bots",
        "stats.fanout.sub": f"view 10 · server+bots · {H['tickOver50Ms']} ticks > 50 ms",
        "stats.worldgen.label": "Worldgen · 12 threads",
        "stats.worldgen.sub": f"Overworld 12T · 1T {SCALING[1]['cps']:.1f} · pure Rust",
        "perf.title": "v1.2.17 measured performance",
        "perf.lede": "Shared 12-vCPU Xeon 8358, <code>--release</code>, <code>lto = \\\"fat\\\"</code>. Absolute values move between sessions; raw logs and reruns are public.",
        "perf.v1217": f"v1.2.17 is a follow-up to v1.2.16 with crafting result and inventory sync fixes, a fish air-tick fix, worldgen frozen-heightmap and feature-terrain cache fixes, and a locator source-frame cache. The 2026-12-20 release-LTO rerun measured {H['avgMspt']:.2f} ms average / {H['p99Mspt']:.2f} ms p99 / {H['rssPeakMb']:,.0f} MiB peak RSS at 800 bots view 10 ({H['tickOver50Ms']} ticks > 50 ms), {K['avgMspt']:.2f} ms / {K['p99Mspt']:.2f} ms / {K['rssPeakMb']:,.0f} MiB at 1,000 bots view 2, worldgen {SCALING[1]['cps']:.1f} cps at 1T and {SCALING[12]['cps']:.1f} cps at 12T ({SCALING[12]['speedup']:.2f}×), terrain+surface {TERRAIN['medianUs'] / 1000:.3f} ms/chunk (5-run median, same hash), and a fresh same-host external comparison against Paper/Folia/Purpur/Leaf at 100 and 400 bots. <a href=\\\"https://github.com/yxshadxw/ferrite-mc/blob/main/docs/perf/v1.2.17/README.md\\\" target=\\\"_blank\\\" rel=\\\"noreferrer\\\">Full v1.2.17 report →</a> · <a href=\\\"https://github.com/yxshadxw/ferrite-mc/blob/main/docs/release-notes-v1.2.17.md\\\" target=\\\"_blank\\\" rel=\\\"noreferrer\\\">release notes →</a>",
        "perf.caption": "Ferrite v1.2.17 average, p99 and peak RSS by bot load",
        "perf.foot": "30 s walk · server view noted per scenario · in-process harness",
        "perf.report": "Full report →",
        "perf.mini.stream.k": "800 bots · view 10",
        "perf.mini.stream.body": f"Average {H['avgMspt']:.2f} ms, p99 {H['p99Mspt']:.2f} ms. {H['tickOver50Ms']} ticks > 50 ms, {H['threads']} threads.",
        "perf.mini.worldgen.k": "Worldgen · 12 threads",
        "perf.mini.worldgen.body": f"Overworld {SCALING[12]['cps']:.1f} ch/s at 12 threads; one thread {SCALING[1]['cps']:.1f} ch/s, Nether {DIMS['Nether']['12']['cps']:,.1f} cps, End {DIMS['End']['12']['cps']:,.1f} cps. Bit-exact vanilla terrain hash.",
        "perf.mini.storage.k": "Terrain+surface · 64 chunks",
        "perf.mini.storage.body": f"v1.2.17 terrain+surface 5-run median {TERRAIN['medianUs'] / 1000:.3f} ms/chunk ({min(TERRAIN['runsUs']) / 1000:.3f}–{max(TERRAIN['runsUs']) / 1000:.3f} ms), hash {TERRAIN['hash']}.",
        "perf.mini.slp.k": "1,000 bots · view 2",
        "perf.mini.slp.body": f"Average MSPT {K['avgMspt']:.2f} ms, p99 {K['p99Mspt']:.2f} ms, peak RSS {K['rssPeakMb']:,.0f} MiB.",
        "perf.mini.pregen.k": "200 bots · view 16",
        "perf.mini.pregen.body": f"Average MSPT {S['fix200v16']['avgMspt']:.2f} ms, p99 {S['fix200v16']['p99Mspt']:.2f} ms, peak RSS {S['fix200v16']['rssPeakMb']:,.0f} MiB.",
        "perf.chart.latency": f"All 13 scenarios: average and p99 tick time (v1.2.17 only). 800 bots view 10 is {H['avgMspt']:.2f} ms average, {H['p99Mspt']:.2f} ms p99.",
        "perf.chart.stages": "800 bots/view 10 tick-stage self time from the v1.2.17 median run.",
        "perf.chart.worldgen": "Worldgen thread scaling (1–12 threads) and per-dimension throughput, seed 12345, terrain, structures and decoration, v1.2.17 release LTO.",
        "perf.chart.compare": "Same-host external comparison: Ferrite v1.2.17 vs Paper, Folia, Purpur and Leaf at 100 and 400 bots (join, peak RSS, CPU, throughput).",
        "perf.compare.title": "Compared with other servers",
        "perf.compare.server": "Server",
        "perf.compare.join": "100-bot join p50",
        "perf.compare.rss": "100-bot peak RSS",
        "perf.compare.join400": "400-bot join p50",
        "perf.compare.rss400": "400-bot peak RSS",
        "perf.compare.note": f"Fresh 2026-12-20 same-host run with clean worlds, view-distance 8, seed 0 and the same external bot client. At 100 bots Ferrite joins in {j('ferrite', 100, 'joinP50', '{:.1f}')} ms p50 with {j('ferrite', 100, 'rssPeakMb', '{:,.0f}')} MiB peak RSS vs Paper {j('paper', 100, 'joinP50', '{:,.0f}')} ms / {j('paper', 100, 'rssPeakMb', '{:,.0f}')} MiB, Folia {j('folia', 100, 'joinP50', '{:,.0f}')} ms / {j('folia', 100, 'rssPeakMb', '{:,.0f}')} MiB, Purpur {j('purpur', 100, 'joinP50', '{:,.0f}')} ms / {j('purpur', 100, 'rssPeakMb', '{:,.0f}')} MiB and Leaf {j('leaf', 100, 'joinP50', '{:,.0f}')} ms / {j('leaf', 100, 'rssPeakMb', '{:,.0f}')} MiB. At 400 bots Ferrite is {j('ferrite', 400, 'joinP50', '{:.1f}')} ms / {j('ferrite', 400, 'rssPeakMb', '{:,.0f}')} MiB; Folia did not complete the join phase. JVMs ran -Xms1G -Xmx4G; one run per load point, not a tuned A/B.",
        "perf.fineprint": f"The v1.2.17 13-scenario matrix was freshly measured on 2026-12-20 on the shared 12-vCPU Xeon 8358 as per-metric medians (2 runs per scenario; 3 for 800/view 10). Bots wait for the full join storm before walking, so join p99 is not mixed with walk load. 800/view 10 is {H['avgMspt']:.2f} / {H['p99Mspt']:.2f} ms (max {H['maxMspt']:.1f} ms, {H['tickOver50Ms']} ticks > 50 ms) with {H['rssPeakMb']:,.0f} MiB peak RSS; 1,000/view 2 is {K['avgMspt']:.2f} / {K['p99Mspt']:.2f} ms with {K['rssPeakMb']:,.0f} MiB; 200/view 16 is {S['fix200v16']['avgMspt']:.2f} / {S['fix200v16']['p99Mspt']:.2f} ms with {S['fix200v16']['rssPeakMb']:,.0f} MiB. Worldgen reached {SCALING[12]['cps']:.1f} ch/s at 12 threads (1T {SCALING[1]['cps']:.1f}, Nether {DIMS['Nether']['12']['cps']:,.1f}, End {DIMS['End']['12']['cps']:,.1f}; {SCALING[12]['speedup']:.2f}×; goal not reached) with terrain+surface {TERRAIN['medianUs'] / 1000:.3f} ms/chunk (5-run median) and an unchanged terrain hash ({TERRAIN['hash']}). The external comparison is one fresh run per server per load point (100/400 bots) against Paper/Folia/Purpur/Leaf 26.3; Folia 400-bot join did not finish. The recorded 1-minute load at run start ranged {LOAD_MIN:.1f}–{LOAD_MAX:.1f}; raw logs and metrics are in docs/perf/v1.2.17/.",
        "bench.status": "Official v1.2.17 full-matrix results are included as the baseline (latest release: v1.2.17). A ✓ marks a SHA-256 receipt or the official baseline.",
        "bench.officialBase": "Official results are the v1.2.17 full-matrix baseline measured on a shared 12-vCPU host. Lowest average MSPT wins.",
    }
    ko = {
        "meta.description": f"Ferrite는 Minecraft Java 26.3(protocol 777)을 위한 Folia-style 리전 멀티스레딩 Rust 서버입니다. 800봇 view 10에서 {H['avgMspt']:.2f} ms, 월드젠 {SCALING[12]['cps']:.1f} ch/s, Paper·Folia·Purpur·Leaf와 동일 호스트 비교.",
        "meta.ogDescription": "Folia-style 리전 멀티스레딩, 순수 Rust 월드젠과 .fworld v4 zstd 스토리지. v1.2.17 전체 실측 벤치마크와 Paper·Folia·Purpur·Leaf 동일 호스트 비교.",
        "hero.finished": "800/800 완주",
        "stats.800.label": "800봇 · view 10",
        "stats.800.sub": f"평균 MSPT · p99 {H['p99Mspt']:.2f} ms",
        "stats.1000.label": "1,000봇 · view 2",
        "stats.1000.sub": f"평균 MSPT · p99 {K['p99Mspt']:.2f} ms · {K['rssPeakMb']:,.0f} MiB",
        "stats.fanout.label": "피크 RSS · 800봇",
        "stats.fanout.sub": f"view 10 · 서버+봇 · {H['tickOver50Ms']} ticks > 50 ms",
        "stats.worldgen.label": "월드젠 · 12 threads",
        "stats.worldgen.sub": f"Overworld 12T · 1T {SCALING[1]['cps']:.1f} · 순수 Rust",
        "perf.title": "v1.2.17 실측 성능",
        "perf.lede": "공유 12-vCPU Xeon 8358, <code>--release</code>, <code>lto = \\\"fat\\\"</code>. 절대값은 세션마다 흔들리며, 원시 로그와 재측정을 모두 공개합니다.",
        "perf.v1217": f"v1.2.17은 v1.2.16 이후의 후속 릴리스로 제작 결과·인벤토리 동기화 수정, 물고기 수중 호흡 틱 수정, 월드젠 고정 높이맵·피처 지형 캐시 수정, 로케이터 소스 프레임 캐시를 포함합니다. 2026-12-20 릴리스 LTO 재실행에서 800봇 view 10은 평균 {H['avgMspt']:.2f} ms·p99 {H['p99Mspt']:.2f} ms·피크 RSS {H['rssPeakMb']:,.0f} MiB(50 ms 초과 {H['tickOver50Ms']}회), 1,000봇 view 2는 평균 {K['avgMspt']:.2f} ms·p99 {K['p99Mspt']:.2f} ms·{K['rssPeakMb']:,.0f} MiB였습니다. 월드젠은 1스레드 {SCALING[1]['cps']:.1f} → 12스레드 {SCALING[12]['cps']:.1f} ch/s({SCALING[12]['speedup']:.2f}×), 지형+표면은 {TERRAIN['medianUs'] / 1000:.3f} ms/청크(5회 중앙값, 해시 동일)이며 1,000 ch/s 목표는 아직 미달입니다. 같은 호스트에서 Paper 26.3·Folia 26.3·Purpur 26.3·Leaf 26.3과 100/400봇 외부 비교도 새로 측정했습니다. <a href=\\\"https://github.com/yxshadxw/ferrite-mc/blob/main/docs/perf/v1.2.17/README.md\\\" target=\\\"_blank\\\" rel=\\\"noreferrer\\\">v1.2.17 전체 리포트 →</a> · <a href=\\\"https://github.com/yxshadxw/ferrite-mc/blob/main/docs/release-notes-v1.2.17.md\\\" target=\\\"_blank\\\" rel=\\\"noreferrer\\\">릴리즈 노트 →</a>",
        "perf.caption": "Ferrite v1.2.17 봇 부하별 평균 및 p99 MSPT",
        "perf.foot": "30초 주행 · 시나리오별 서버 view 표기 · 인프로세스 하니스",
        "perf.report": "전체 리포트 →",
        "perf.mini.stream.k": "800봇 · view 10",
        "perf.mini.stream.body": f"평균 {H['avgMspt']:.2f} ms, p99 {H['p99Mspt']:.2f} ms. 50 ms 초과 {H['tickOver50Ms']}회, 스레드 {H['threads']}개입니다.",
        "perf.mini.worldgen.k": "월드젠 · 12스레드",
        "perf.mini.worldgen.body": f"Overworld 12스레드. 1스레드 {SCALING[1]['cps']:.1f} ch/s, 네더 {DIMS['Nether']['12']['cps']:,.1f} cps, 엔드 {DIMS['End']['12']['cps']:,.1f} cps입니다. 지형 해시는 바닐라와 비트 동일합니다.",
        "perf.mini.storage.k": "지형+표면 · 64청크",
        "perf.mini.storage.body": f"v1.2.17 지형+표면 5회 중앙값({min(TERRAIN['runsUs']) / 1000:.3f}–{max(TERRAIN['runsUs']) / 1000:.3f} ms/청크), 해시 {TERRAIN['hash']}.",
        "perf.mini.slp.k": "1,000봇 · view 2",
        "perf.mini.slp.body": f"평균 MSPT, p99 {K['p99Mspt']:.2f} ms, 피크 RSS {K['rssPeakMb']:,.0f} MiB입니다.",
        "perf.mini.pregen.k": "200봇 · view 16",
        "perf.mini.pregen.body": f"평균 MSPT, p99 {S['fix200v16']['p99Mspt']:.2f} ms, 피크 RSS {S['fix200v16']['rssPeakMb']:,.0f} MiB입니다.",
        "perf.chart.latency": f"13개 전체 시나리오의 평균·p99 틱 시간(v1.2.17 전용). 800봇 view 10은 평균 {H['avgMspt']:.2f} ms·p99 {H['p99Mspt']:.2f} ms입니다.",
        "perf.chart.stages": "800봇 view 10의 틱 시간을 단계별 self 시간으로 분해했습니다(v1.2.17 중앙값 실행).",
        "perf.chart.worldgen": "월드젠 스레드 스케일링(1–12스레드)과 차원별 처리량. 시드 12345, 지형·구조물·데코레이션 포함, v1.2.17 릴리스 LTO.",
        "perf.chart.compare": "같은 호스트 외부 비교: Ferrite v1.2.17과 Paper·Folia·Purpur·Leaf의 100/400봇 접속 지연, 피크 RSS, CPU, 처리량입니다.",
        "perf.compare.title": "다른 서버와 비교",
        "perf.compare.server": "서버",
        "perf.compare.join": "100봇 접속 p50",
        "perf.compare.rss": "100봇 피크 RSS",
        "perf.compare.join400": "400봇 접속 p50",
        "perf.compare.rss400": "400봇 피크 RSS",
        "perf.compare.note": f"2026-12-20 같은 호스트에서 깨끗한 월드·view-distance 8·seed 0·같은 외부 봇 클라이언트로 새로 측정했습니다. 100봇 접속 p50 Ferrite {j('ferrite', 100, 'joinP50', '{:.1f}')} ms 대 Paper {j('paper', 100, 'joinP50', '{:,.0f}')} ms·Folia {j('folia', 100, 'joinP50', '{:,.0f}')} ms·Purpur {j('purpur', 100, 'joinP50', '{:,.0f}')} ms·Leaf {j('leaf', 100, 'joinP50', '{:,.0f}')} ms, 피크 RSS {j('ferrite', 100, 'rssPeakMb', '{:,.0f}')} MiB 대 Paper {j('paper', 100, 'rssPeakMb', '{:,.0f}')}·Folia {j('folia', 100, 'rssPeakMb', '{:,.0f}')}·Purpur {j('purpur', 100, 'rssPeakMb', '{:,.0f}')}·Leaf {j('leaf', 100, 'rssPeakMb', '{:,.0f}')} MiB입니다. 400봇은 Ferrite {j('ferrite', 400, 'joinP50', '{:.1f}')} ms·{j('ferrite', 400, 'rssPeakMb', '{:,.0f}')} MiB이며 Folia는 접속 단계를 끝내지 못했습니다. JVM은 -Xms1G -Xmx4G로 실행한 부하별 1회 측정이며 튜닝한 A/B가 아닙니다.",
        "perf.fineprint": f"v1.2.17 13개 시나리오 매트릭스는 2026-12-20 공유 12-vCPU Xeon 8358에서 지표별 중앙값(시나리오당 2회, 800/view 10은 3회)으로 새로 측정했습니다. 모든 봇은 접속 폭주를 읽어내며 접속이 끝난 뒤 함께 걷기 때문에 접속 p99에 주행 부하가 섞이지 않습니다. 800/view 10은 평균 {H['avgMspt']:.2f} ms·p99 {H['p99Mspt']:.2f} ms·최대 {H['maxMspt']:.1f} ms·피크 RSS {H['rssPeakMb']:,.0f} MiB(50 ms 초과 {H['tickOver50Ms']}회), 1,000/view 2는 평균 {K['avgMspt']:.2f} ms·p99 {K['p99Mspt']:.2f} ms·{K['rssPeakMb']:,.0f} MiB, 200/view 16은 평균 {S['fix200v16']['avgMspt']:.2f} ms·p99 {S['fix200v16']['p99Mspt']:.2f} ms입니다. 월드젠은 12스레드 {SCALING[12]['cps']:.1f} ch/s(1스레드 {SCALING[1]['cps']:.1f}, 네더 {DIMS['Nether']['12']['cps']:,.1f}, 엔드 {DIMS['End']['12']['cps']:,.1f}; {SCALING[12]['speedup']:.2f}×), 지형+표면은 {TERRAIN['medianUs'] / 1000:.3f} ms/청크(5회 중앙값)이며 1,000 ch/s 목표는 아직 미달입니다. 외부 비교는 Ferrite v1.2.17 릴리스 LTO 대 Paper/Folia/Purpur/Leaf 26.3을 같은 호스트에서 100·400봇으로 부하별 1회 측정한 값이며, Folia 400봇은 접속을 완료하지 못했습니다. 시작 시점 1분 부하 {LOAD_MIN:.1f}–{LOAD_MAX:.1f}의 공유 호스트이므로 원시 로그와 함께 읽어야 합니다.",
        "bench.status": "공식 v1.2.17 전체 매트릭스 기록이 기준선으로 포함됩니다. ✓는 SHA-256 영수증 또는 공식 기준선을 뜻합니다.",
        "bench.officialBase": "공식 기록은 공유 12-vCPU 호스트에서 측정된 v1.2.17 전체 매트릭스 기준선입니다. 낮은 평균 MSPT가 1위입니다.",
    }

    def patch_block(block: str, entries: dict[str, str]) -> str:
        for key, val in entries.items():
            val = val.replace('\\"', '"')
            line = f'    "{key}": {json.dumps(val, ensure_ascii=False)},'
            pat = re.compile(r'^\s*"' + re.escape(key) + r'":.*$', re.M)
            if pat.search(block):
                block = pat.sub(lambda _: line, block, count=1)
            else:
                # insert before closing "  };", making sure the previous entry has a comma
                idx = block.rfind("\n  };")
                assert idx != -1
                before = block[:idx]
                lines = before.split("\n")
                for i in range(len(lines) - 1, -1, -1):
                    if lines[i].strip():
                        if not lines[i].rstrip().endswith(","):
                            lines[i] = lines[i].rstrip() + ","
                        break
                block = "\n".join(lines) + "\n" + line + block[idx:]
        # remove stale trend/micro keys if present
        for stale in ["perf.chart.trend", "perf.chart.micro"]:
            block = re.sub(r'^\s*"' + re.escape(stale) + r'":.*\n', "", block, flags=re.M)
        return block

    en_part = patch_block(en_part, en)
    ko_block = patch_block(ko_block, ko)
    js = en_part + "  const KO = {" + ko_block + "  const meta = {" + tail
    path.write_text(js)
    print("updated site/assets/i18n.js")

    # --- official baseline generator ---
    src = (ROOT / "tools" / "site_official_v1_2_16.py").read_text()
    src = src.replace("v1.2.16", "v1.2.17").replace("v1216-", "v1217-")
    src = src.replace('"version": "1.2.16"', '"version": "1.2.17"')
    (ROOT / "tools" / "site_official_v1_2_17.py").write_text(src)


if __name__ == "__main__":
    main()
