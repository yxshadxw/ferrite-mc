<div align="center">

<img src="docs/assets/ferrite-hero.svg" width="100%" alt="Ferrite — Rust로 작성한 Minecraft Java 26.3 서버">

<p>
  <a href="https://github.com/yxshadxw/ferrite-mc/releases"><img src="https://img.shields.io/badge/release-v1.2.20-e11d48?style=flat-square" alt="v1.2.20"></a>
  <a href="https://www.rust-lang.org"><img src="https://img.shields.io/badge/Rust-Edition%202024-3f3f46?style=flat-square&logo=rust&logoColor=white" alt="Rust Edition 2024"></a>
  <a href="https://minecraft.net"><img src="https://img.shields.io/badge/Minecraft-26.3%20%C2%B7%20Proto%20777-3f3f46?style=flat-square" alt="Minecraft 26.3, 프로토콜 777"></a>
  <a href="#워크스페이스-28개-크레이트"><img src="https://img.shields.io/badge/workspace-28%20crates-3f3f46?style=flat-square" alt="28개 워크스페이스 크레이트"></a>
  <a href="crates/ferrite-server/ui"><img src="https://img.shields.io/badge/Windows-Tauri%202-3f3f46?style=flat-square" alt="Windows 데스크톱 앱"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0--or--later-3f3f46?style=flat-square" alt="GPL-3.0-or-later"></a>
</p>

<p>
  <a href="#핵심-결과">핵심 결과</a> ·
  <a href="#빠른-시작-및-배포">빠른 시작</a> ·
  <a href="#핵심-특징">핵심 특징</a> ·
  <a href="#성능">성능</a> ·
  <a href="#ferrite가-더-빠른-이유">빠른 이유</a> ·
  <a href="#윈도우-앱">윈도우 앱</a> ·
  <a href="#아키텍처">아키텍처</a> ·
  <a href="#바닐라-패리티">바닐라 패리티</a> ·
  <a href="#워크스페이스-28개-크레이트">크레이트</a> ·
  <a href="docs/README.md">문서</a> ·
  <a href="README.md">English</a>
</p>

</div>

> [!NOTE]
> **Ferrite**는 순수 Rust로 처음부터 작성한 비공식 **Minecraft Java 26.3 (프로토콜 777)** 서버입니다.
> 월드를 독립된 리전으로 나누어 Folia 방식으로 병렬 틱합니다.
> 바닐라 동작은 공식 26.3 서버 jar에서 추출한 데이터로 그대로 재현합니다.

## 핵심 결과

아래 모든 행은 2026-12-26 같은 공유 12-vCPU Xeon 8358에서 새로 측정한 **v1.2.20** 값입니다. 봇 행은 릴리스 LTO 13개 시나리오 매트릭스(지표별 2회 중앙값, 800/view 10은 3회), 월드젠·지형 행은 같은 호스트의 릴리스 LTO 실행입니다. 월드젠을 제외하면 낮을수록 좋습니다.

| 지표 | **v1.2.20** | 참고 |
|---|---:|---|
| 800봇 · view 10, 평균 틱 | **9.08 ms** | p99 **17.89 ms** · 최대 30.2 ms · 피크 RSS **973.8 MiB** · 스레드 81개 |
| 800봇 · view 10, 느린 틱 | **50 ms 초과 0회** | 중앙값 실행 601샘플 중 100 ms 초과 0회 |
| 1,000봇 · view 2, 평균 / 피크 RSS | **4.71 ms / 829 MiB** | p99 9.95 ms · 최대 16.4 ms |
| 월드젠, 1 / 12스레드 (`worldgen_bench`, 오버월드) | **182.0 / 1,071.7 cps** | 12스레드 5.89× (효율 49.1%) · 네더 2,886.4, 엔드 27,636.1 cps (12T) |
| 지형+표면 (`terrain_bench`) | **1.64 ms/청크** (중앙값) | 5회 1.622–1.669 ms · 해시 `33a9ff429848d85d` |
| 100봇 · 슈퍼플랫 접속 p50 (인프로세스 하니스) | **1.76 ms** | 접속 p99 3.33 ms · 피크 RSS 135.9 MiB (서버+봇) |
| 외부 100봇 접속 p50 / 피크 RSS | **2.76 ms / 676 MiB** | 같은 호스트, 일반 월드, view 8: Paper 2,278 / 2,456 ms · Folia 5,363 / 9,466 ms · Purpur 2,293 / 2,507 ms · Leaf 2,212 / 2,408 ms (RSS는 아래 표) |
| 외부 400봇 접속 p50 | **10.81 ms** | Paper 11,498 / 21,389 ms · Folia DNF · Purpur 10,853 / 18,553 ms · Leaf 6,357 / 17,231 ms (400봇 결과는 아래 표) |

v1.2.20(릴리스 LTO)은 v1.2.19 이후 바닐라와 같은 월드젠 블록, 울타리·유리판·벽·유리 연결 수정, 틱당 한 번 계산하는 레드스톤 와이어 네트워크, 시청자가 요청할 때만 인코딩하는 청크 패킷, 청크당 한 번만 만드는 네더/엔드 지형을 포함합니다. 이전 값을 이월하지 않고 전체 스위트를 다시 측정했습니다: 13개 시나리오 봇 매트릭스(27회), 전 차원 포함 1~12스레드 월드젠 스케일링, 지형+표면 5회, Paper 26.3·Folia 26.3·Purpur 26.3·Leaf 26.3과의 동일 호스트 100/400봇 외부 비교. 800봇/view 10 시나리오는 평균 9.08 ms(p99 17.89 ms, 최대 30.2 ms, 50 ms 초과 0회), 피크 RSS 973.8 MiB였고, 1,000봇 view 2는 평균 4.71 ms(p99 9.95 ms, 829 MiB), 200봇 view 16은 평균 4.58 ms(p99 8.25 ms, 455 MiB)였습니다. 순수 Rust 월드젠은 12스레드에서 1,071.7 cps(1스레드 대비 5.89×), 지형+표면은 1.64 ms/청크(해시 `33a9ff429848d85d`)이며 `worldgen_hash` md5는 `d6066ba9b363437855e3f96cc4832be3`입니다. 이번 릴리스에서 월드젠 출력이 바닐라 블록과 일치하도록 의도적으로 바뀌어 지형·월드젠 해시가 v1.2.19와 다릅니다. 800봇/view 10 평균은 v1.2.19 리포트(7.32 ms)보다 높고 지형+표면도 청크당 더 느립니다(v1.2.19 1.47 ms). 두 세션의 호스트 부하가 달랐으므로 릴리스 간 증감은 이 점을 감안해 읽어야 합니다. 매트릭스는 1분 부하가 0.5~5.39로 변한 공유 호스트에서 실행했으며, 값은 여러 회차의 중앙값입니다.

최신 릴리즈 노트: [v1.2.20 릴리즈 노트](docs/release-notes-v1.2.20.md) · 전체 리포트: [v1.2.20 성능 리포트](docs/perf/v1.2.20/README.md) · 원본 데이터: [metrics.json](docs/perf/v1.2.20/metrics.json). 이전 리포트는 Previous benchmarks에 링크만 남기며, 그 수치는 이 문서에 섞지 않았습니다.

**Paper·Folia·Purpur·Leaf와 동일 호스트 비교** (2026-12-26 새 측정; 깨끗한 월드, view-distance 8, seed 0, 같은 외부 봇 클라이언트; 상세는 아래):

| 지표 | Ferrite | Paper 26.3 | Folia 26.3 | Purpur 26.3 | Leaf 26.3 |
|---|---:|---:|---:|---:|---:|
| 100봇 · 접속 p50 (ms) | **2.76** | 2,278.31 | 5,363.13 | 2,293.43 | 2,211.59 |
| 100봇 · 피크 RSS (MiB) | **676** | 1,654 | 1,635 | 1,693 | 1,674 |
| 400봇 · 접속 p50 (ms) | **10.81** | 11,498.08 | DNF | 10,852.96 | 6,356.52 |
| 400봇 · 피크 RSS (MiB) | **904** | 2,443 | DNF | 3,200 | 3,382 |

JVM 서버는 `-Xms1G -Xmx4G`로 실행했고 Ferrite는 릴리스 LTO 바이너리입니다. CPU·RSS는 `/proc`에서 읽은 서버 프로세스 값이며 봇 클라이언트는 별도 프로세스입니다. 부하별 1회 실행이며 튜닝한 A/B가 아닙니다. 접속 시간은 하니스 정의(연결~플레이 준비 완료)이고, Folia 400봇은 접속 단계를 완료하지 못했습니다. 100봇에서 p99는 100개 표본 중 99번째(두 번째로 느린 봇) 값이라 max에 가깝고, 400봇에서는 400개 중 396번째입니다. 전체 리포트에 p50/p90/p99/max가 있습니다.

---

## 빠른 시작 및 배포

```sh
source tools/env.sh                          # Linux / Git Bash  (PowerShell: . .\tools\env.ps1)
cargo run -p ferrite-fetch                   # 최초 빌드 부트스트랩: 26.3 바닐라 데이터 로컬 추출
cargo run --release -p ferrite-server -- fetch  # 통합 서버 CLI로 바닐라 데이터 갱신
cargo run --release -p ferrite-server -- --headless --storage fworld --lighting-pool
```

최초 실행 시 `eula.txt`를 생성하고 종료합니다. [Minecraft EULA](https://aka.ms/MinecraftEULA)를
확인한 뒤 `eula=true`로 설정하고 다시 실행하세요.

`fetch`, `convert`, `plugin-convert`는 모두 `ferrite-server` 하위 명령입니다. 별도 `ferrite-fetch` 바이너리는
최초 빌드 부트스트랩용으로만 남아 있습니다. 서버 크레이트가 컴파일 시점에 `vanilla/`를 읽으므로
새 체크아웃에서는 데이터 추출이 먼저 필요합니다.

**요구 사항:** Rust stable(Edition 2024), Java 25 JDK(소스 체크아웃에서는 `ferrite-server` 빌드 전에 바닐라 26.3 데이터를 로컬 `vanilla/`에 최초 1회 추출, 릴리스 패키지는 첫 실행 시 자동 추출), WebView2(Windows GUI 전용, `--headless` 및 Linux 불필요).

**Docker:** 포함된 [`Dockerfile`](Dockerfile)은 `ferrite-server`(`fetch`, `convert`, `plugin-convert` 하위 명령 포함)를 경량 `debian:bookworm-slim`
이미지로 빌드하며 `:25565`(게임), `:25575`(RCON), `:9100`(Prometheus `/metrics`) 포트를 노출합니다.
Linux 서버용 보안 강화 유닛 파일은 [`deploy/ferrite.service`](deploy/ferrite.service)에 있습니다.

```sh
docker build -t ferrite-mc .
docker run -d --name ferrite \
  -p 25565:25565 -p 25575:25575 -p 9100:9100 \
  -v ferrite-data:/data \
  ferrite-mc
```

<details>
<summary><b>검증, PGO 빌드, Windows 소스 실행</b></summary>

<br>

```sh
# 검증 및 PGO 릴리스 빌드
cargo test --workspace --release
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
bash tools/pgo-release.sh                    # Windows: pwsh -File tools/pgo-release.ps1
```

```powershell
# Windows 소스 빌드 실행 (GUI는 WebView2 필요, --headless로 콘솔 전용 실행)
cargo run --release -p ferrite-server
cargo run --release -p ferrite-server -- --headless --storage fworld --lighting-pool
```

</details>

<details>
<summary><b>주요 <code>ferrite.toml</code> 설정 항목</b> — 전체 가이드는 <a href="docs/CONFIG.md">docs/CONFIG.md</a></summary>

<br>

[`ferrite.toml.example`](ferrite.toml.example)을 실행 디렉터리의 `ferrite.toml`로 복사해 사용하세요(모든 키 생략 가능):

| 키 | 기본값 | 설명 |
|---|---|---|
| `bind-address` | `"0.0.0.0:25565"` | 게임 서버 바인드 주소 |
| `online-mode` / `enforce-secure-profile` | `true` / `true` | Mojang 정품 인증 및 서명 채팅 강제 |
| `storage` / `compression` | `"fworld"` / `"auto"` | `"fworld"`(zstd/LZ4 + xxh32) 또는 `"anvil"`(`.mca`) |
| `generator` | `"rust"` | `"rust"`(순수 Rust 26.3 월드젠) 또는 `"superflat"` |
| `threads` / `lighting-pool` | `0` / `false` | 워커 스레드(`0` = 자동) 및 병렬 라이팅 풀 |
| `forwarding` | `"none"` | `"none"`, `"velocity"`, `"bungee"` 프록시 포워딩 |
| `network.send-queue-bytes` | `2097152` | 연결당 송신 큐 한도(고시야 부하 시 `16–32 MiB` 권장) |
| `network.writer-offload-bytes` | `4096` | 임계치 이상 배치의 압축·암호화 워커 오프로드 |
| `plugins.enabled` / `plugins.auto-convert-native` | `false` / `false` | 임베디드 JVM 호스트 및 `.jar` → Rust C-ABI v2 자동 변환 |

</details>

---

## 핵심 특징

| 영역 | Ferrite의 차별점 |
|---|---|
| **Folia 스타일 리전 멀티스레딩** | 활성 청크는 엔티티·유체·레드스톤·블록 업데이트를 소유하는 독립 리전에 속합니다. 각 리전은 자체 스케줄러 스레드에서 틱하며, 리전 경계를 넘는 이동·유체·레드스톤·포탈은 전역 틱 락 없이 핸드오프 프로토콜로 처리합니다. |
| **바닐라 26.3이 곧 명세** | 지형, 바이옴, 구조물 52종, 전리품 테이블, 조합법, 아이템 컴포넌트, 블록 규칙이 공식 26.3 데이터 리포트에서 구동됩니다. 월드젠은 시드 `777` 바닐라 오라클과 블록 단위로 대조 검증합니다. |
| **엔드-투-엔드 순수 Rust 엔진** | 프로토콜 777 코덱, AES/CFB8 암호화, SIMD 배치 밀도 연산 및 2D 캐시 프리워밍 월드젠, ScalableLux 스타일 병렬 라이팅(`--lighting-pool`), `.fworld` v4 증분 zstd 스토리지가 JVM 없이 단일 정적 바이너리에서 동작합니다. |
| **이중 플러그인 생태계** | 임베디드 JVM 호스트로 Paper/Spigot/Folia `.jar` 플러그인을 실행(핵심 Bukkit/Paper API 10개 클래스의 비-NMS 메서드 **100%** 커버)하거나, 호환 플러그인을 의존성 없는 Rust C-ABI v2 네이티브 `cdylib`로 자동 변환해 핫로드할 수 있습니다. |
| **운영 도구 및 데스크톱 UX 내장** | 프레임리스 **Tauri 2 Windows 앱**(실시간 대시보드, 콘솔, 안전한 설정, 5개 언어), Docker·`systemd` 배포 구성, Velocity/BungeeCord 포워딩, RCON(`25575`), Prometheus `/metrics`(`9100`), `/profile` HTML 플레임그래프를 기본 제공합니다. |

---

## 성능

이 섹션의 모든 차트와 표는 2026-12-26 공유 12-vCPU Xeon 8358에서 새로 측정한 **v1.2.20 전용** 값입니다. 원본 데이터: [metrics.json](docs/perf/v1.2.20/metrics.json), 상세 표: [v1.2.20 리포트](docs/perf/v1.2.20/README.md), 원시 로그: `docs/perf/v1.2.20/raw/`. 이전 릴리스 값은 이 표에 이월하지 않았습니다.

### 시나리오별 틱 시간

<p align="center">
  <img src="docs/perf/v1.2.20/latency-tail.png" alt="v1.2.20 13개 시나리오 평균 및 p99 틱 시간: 800봇 view 10 평균 9.08 ms, p99 17.89 ms" width="100%">
</p>

*13개 시나리오 전체, 2회 중앙값(800/view 10은 3회). 800봇/view 10은 50 ms 초과 0회, 100 ms 초과 0회(최대 30.2 ms); 1,000봇/view 2 최대 16.4 ms; 200봇/view 16은 평균 4.58 ms, p99 8.25 ms. 실행 시작 시 공유 호스트 부하는 0.5~5.39였습니다.*

### 봇 접속 지연

<p align="center">
  <img src="docs/perf/v1.2.20/bench-join.png" alt="v1.2.20 13개 시나리오 접속 지연 p50·p99" width="100%">
</p>

*13개 시나리오의 봇별 연결~플레이 준비 완료 지연(인프로세스 하니스; 슈퍼플랫 100봇 p50 1.76 ms, p99 3.33 ms). 모든 봇이 접속 폭주를 소화하고 전원이 접속한 뒤 걷기 시작하므로 접속 p99에 걷기 부하가 섞이지 않으며, 봇 수가 많을 때는 시차 연결 구간의 수용 부하를 반영합니다(800/view 10: p50 2.2 ms, p99 9.3 ms).*

### 피크 RSS와 CPU

<p align="center">
  <img src="docs/perf/v1.2.20/bench-resources.png" alt="v1.2.20 13개 시나리오 피크 RSS와 CPU 비율" width="100%">
</p>

*서버와 인프로세스 봇이 한 프로세스를 공유하므로 RSS·CPU에 봇 클라이언트가 포함됩니다. 최고 피크는 974 MiB(800 bots / Fixture view 10), 800/view 10은 974 MiB입니다. 서버 프로세스만 분리한 값은 아래 외부 비교에 있습니다.*

### 시간이 어디로 가는가

<p align="center">
  <img src="docs/perf/v1.2.20/bench-stages.png" alt="v1.2.20 800봇 view 10 주요 틱 단계 self 시간" width="100%">
</p>

*800/view 10 중앙값 실행의 주요 틱 단계 self 시간: `region-tick/players` 646.7 ms, `global-tick/entity-tracking` 327.2 ms, `region-fluids/advance` 291.2 ms, `region-tick/region/refresh` 79.1 ms. 전체 단계 표는 원시 로그에 있습니다.*

### 월드젠

<p align="center">
  <img src="docs/perf/v1.2.20/bench-worldgen.png" alt="v1.2.20 오버월드 월드젠 스레드 스케일링과 차원별 초당 청크" width="100%">
</p>

*`worldgen_bench` v1.2.20(seed 12345, 지형+구조+장식 전체): 오버월드 1T 182.0, 2T 344.5, 3T 502.8, 4T 635.1, 5T 797.5, 6T 922.1, 7T 931.1, 8T 954.6, 9T 1,007.1, 10T 1,040.6, 11T 1,013.8, 12T 1,071.7 cps; 네더 442.4 / 1,746.8 / 2,886.4 cps(1T/4T/12T); 엔드 5,094.9 / 18,593.3 / 27,636.1 cps. 지형+표면은 5회 중앙값 1.637 ms/청크(1.622–1.669 ms), 해시 `33a9ff429848d85d`, `worldgen_hash` md5 `d6066ba9b363437855e3f96cc4832be3`. 1,000 cps 목표는 12스레드에서 달성했습니다(9스레드에서 처음 넘음). 1스레드 최소 42.7 cps는 공유 호스트의 느린 1회 실행이며 중앙값은 182.0입니다.*

### Paper·Folia·Purpur·Leaf와 비교

<p align="center">
  <img src="docs/perf/v1.2.20/compare-bukkit.png" alt="동일 호스트 외부 비교: Ferrite v1.2.20 대 Paper, Folia, Purpur, Leaf 100·400봇" width="100%">
</p>

| 서버 | 100봇: 접속 p50 / p99 (ms) | 100봇: 피크 RSS (MiB) | 100봇: CPU (%) | 400봇: 접속 p50 / p99 (ms) | 400봇: 피크 RSS (MiB) | 400봇: CPU (%) | 400봇: 결과 |
|---|---:|---:|---:|---:|---:|---:|---|
| **Ferrite v1.2.20** | 2.8 / 18.1 | 676 | 40 | 10.8 / 164.8 | 904 | 59 | 성공 · 23.32 MiB/s |
| Paper 26.3 (26.3-251) | 2,278 / 2,456 | 1,654 | 264 | 11,498 / 21,389 | 2,443 | 452 | 성공 · 18.43 MiB/s |
| Folia 26.3 (26.3-26) | 5,363 / 9,466 | 1,635 | 229 | DNF | DNF | DNF | DNF (접속 타임아웃) |
| Purpur 26.3 | 2,293 / 2,507 | 1,693 | 268 | 10,853 / 18,553 | 3,200 | 438 | 성공 · 18.71 MiB/s |
| Leaf 26.3 | 2,212 / 2,408 | 1,674 | 258 | 6,357 / 17,231 | 3,382 | 430 | 성공 · 19.31 MiB/s |

#### 비교 방법과 한계

- **동일 호스트·새 월드.** 각 서버는 `.depot/compare-v1.2.20/` 아래 정리된 디렉터리에서 `online-mode=false`, `white-list=false`, `enforce-whitelist=false`, `view-distance=8`, `simulation-distance=8`, `level-seed=0`, `max-players=500`, `spawn-protection=0`, `127.0.0.1:25650`으로 실행했습니다. JVM은 `-Xms1G -Xmx4G`(OpenJDK 25), Ferrite는 릴리스 LTO `ferrite-server --headless`입니다.
- **같은 클라이언트, 두 부하.** 릴리스 `ferrite-bench --cli N` 외부 클라이언트로 100·400봇을 5 ms 간격으로 접속시키고 10초 안정화 후 30초 동안 초당 1회 미세 이동과 `client_tick_end`를 보냈습니다. 바닐라 계열 서버가 반복 이동을 허용하도록 외부 클라이언트 경로에 `client_tick_end`를 추가했습니다(Ferrite는 무시).
- **측정 항목.** 접속 시간은 봇별 TCP 연결부터 클라이언트 하니스가 본 플레이 준비 완료까지입니다. 피크 RSS는 `VmHWM`, CPU는 `/proc/<pid>/stat` utime+stime을 벽시계로 나눈 값(부팅 제외, 부팅 시간은 별도 기록)입니다. 처리량은 모든 봇이 받은 바이트를 전체 경과 시간(접속·안정화·주행)으로 나눈 값입니다. 봇 프로세스는 측정 대상 서버 프로세스 밖에서 돕니다.
- **측정하지 않은 것·한계.** 공유 호스트에서 서버·부하별 1회 실행이며, JVM JIT 워밍업은 접속 시간에 포함되지 않지만 100/400봇 실행 중 워밍업은 포함됩니다. Ferrite 외 서버의 TPS/MSPT는 별도 프로브를 쓰지 않았습니다. 접속 시간은 실제 클라이언트 로딩 화면과 같지 않으며 JVM 서버는 플레이 준비 패킷 전에 더 많은 청크를 생성·전송합니다. Folia 400봇은 접속 단계를 끝내지 못했습니다(연결 타임아웃 후 하니스 중단). 2026-12-26 새 측정이며 튜닝한 최적 설정이 아닙니다. 100봇에서 p99는 100개 표본 중 99번째(두 번째로 느린 봇) 값이라 max에 가깝고, 400봇에서는 400개 중 396번째입니다. 전체 리포트에 p50/p90/p99/max가 있습니다.

#### 아키텍처 및 기능 비교

| Dimension | **Ferrite v1.2.20** | Paper 26.3 | Folia 26.3 | Purpur 26.3 | Leaf 26.3 |
|---|---|---|---|---|---|
| **Language & Runtime** | **Pure Rust** (`mimalloc`, zero GC) | Java (HotSpot JVM) | Java (HotSpot JVM) | Java (HotSpot JVM) | Java (HotSpot JVM) |
| **Tick Threading** | **Folia-style parallel regions** + lock-free handoff | Single main tick thread | Regionized multithreading | Single main tick thread | Single main tick thread |
| **External 100-bot join p50 / peak RSS** | **2.8 ms / 676 MiB** | 2,278 ms / 1,654 MiB | 5,363 ms / 1,635 MiB | 2,293 ms / 1,693 MiB | 2,212 ms / 1,674 MiB |
| **External 400-bot join p50 / peak RSS** | **10.8 ms / 904 MiB** | 11,498 ms / 2,443 MiB | DNF | 10,853 ms / 3,200 MiB | 6,357 ms / 3,382 MiB |
| **Worldgen Parity** | **Bit-exact 26.3** (`33a9ff429848d85d`), pure Rust (**1,071.7 ch/s** at 12T) | Vanilla JVM | Vanilla JVM | Vanilla JVM | Vanilla JVM |
| **Chunk Fan-out** | **Zero-copy `SharedFramedBytes`** + TLS `encode_to_arc` | Per-connection / netty | Per-connection / netty | Per-connection / netty | Per-connection / netty |
| **Storage Format** | **`.fworld` v4** (incremental zstd/LZ4 + xxh32) & Anvil | Anvil (`.mca`) | Anvil (`.mca`) | Anvil (`.mca`) | Anvil (`.mca`) |
| **Plugin Ecosystem** | **Dual-path**: Embedded JVM (`.jar`) + auto `.jar` → **Rust C-ABI v2** | Bukkit / Spigot / Paper `.jar` | Folia-compatible `.jar` | Bukkit / Spigot / Paper `.jar` | Paper-compatible `.jar` |
| **Operations & UI** | **Tauri 2 Windows App**, Prometheus `/metrics`, RCON, `/profile` | CLI + Spark | CLI + Spark | CLI + Spark | CLI + Spark |

같은 조건의 수치는 2026-12-26 동일 호스트 외부 실행(깨끗한 월드, view-distance 8, seed 0, 같은 봇 클라이언트, 부하별 1회)에서 가져왔습니다. 방법과 한계는 위 성능 섹션의 비교 파트를 참고하세요. JVM 서버는 `-Xms1G -Xmx4G`로 실행했습니다.

<details>
<summary><b>전체 릴리스 매트릭스</b> — v1.2.20 13개 봇 시나리오</summary>

<br>

| 시나리오 | 평균 | p99 | 피크 RSS | 스레드 | 접속 p50 / p99 | CPU |
|---|---:|---:|---:|---:|---:|---:|
| **800봇 · Fixture view 10** | 9.08 ms | 17.89 ms | 974 MiB | 81 | 2.2 / 9 ms | 333% |
| 800봇 · Fixture view 6 | 5.77 ms | 13.09 ms | 906 MiB | 80 | 2.1 / 8 ms | 250% |
| 400봇 · Fixture view 10 | 5.46 ms | 10.56 ms | 551 MiB | 80 | 2.1 / 7 ms | 136% |
| 1,000봇 · Fixture view 2 | 4.71 ms | 9.95 ms | 829 MiB | 74 | 2.5 / 8 ms | 275% |
| 200봇 · Fixture view 16 | 4.58 ms | 8.25 ms | 455 MiB | 80 | 2.9 / 11 ms | 81% |
| 400봇 · Fixture view 6 | 3.29 ms | 8.44 ms | 504 MiB | 80 | 2.0 / 5 ms | 92% |
| 800봇 · standing still | 3.27 ms | 5.93 ms | 691 MiB | 80 | 2.1 / 8 ms | 94% |
| 400봇 · forceload ×10 | 3.26 ms | 7.61 ms | 534 MiB | 80 | 2.0 / 6 ms | 93% |
| 400봇 · Fixture view 2 | 1.78 ms | 4.18 ms | 365 MiB | 74 | 2.1 / 5 ms | 62% |
| 400봇 · 1 ms join storm | 1.72 ms | 4.13 ms | 350 MiB | 88 | 2.2 / 10 ms | 64% |
| 400봇 · Superflat | 0.78 ms | 1.90 ms | 274 MiB | 78 | 1.9 / 7 ms | 47% |
| 100봇 · Fixture view 2 | 0.74 ms | 1.76 ms | 175 MiB | 66 | 2.0 / 4 ms | 15% |
| 100봇 · Superflat | 0.28 ms | 0.62 ms | 136 MiB | 65 | 1.8 / 3 ms | 10% |

</details>

<details>
<summary><b>마이크로벤치마크 및 월드젠 참고</b> — v1.2.20 릴리스 LTO</summary>

<br>

| 작업 | v1.2.20 |
|---|---:|
| 오버월드 스케일링 1–12스레드 (`worldgen_bench`) | 1T 182.0, 2T 344.5, 3T 502.8, 4T 635.1, 5T 797.5, 6T 922.1, 7T 931.1, 8T 954.6, 9T 1,007.1, 10T 1,040.6, 11T 1,013.8, 12T 1,071.7 cps; 12T 5.89×, 효율 49.1%, 12T p50/p99 9.85/21.86 ms |
| 12스레드 네더 / 엔드 | 2,886.4 / 27,636.1 cps |
| 지형만, 64청크 | 중앙값 1.637 ms/청크 (5회: 1.6403, 1.6360, 1.6220, 1.6373, 1.6690), 해시 `33a9ff429848d85d` |
| `worldgen_hash` md5 | `d6066ba9b363437855e3f96cc4832be3` |

이전 저장소·SLP·프리젠·팬아웃 마이크로벤치는 [`docs/perf/`](docs/perf/README.md)에 보관되어 있으며 v1.2.20 표에 이월하지 않습니다.

</details>

### 이전 벤치마크

이전 리포트는 참고 링크만 남기며 위 표에 옛 수치를 재사용하지 않습니다: [v1.2.19](docs/perf/v1.2.19/README.md), [v1.2.17](docs/perf/v1.2.17/README.md), [v1.2.16](docs/perf/v1.2.16/README.md), [v1.2.15](docs/perf/v1.2.15/README.md), [v1.2.14](docs/perf/v1.2.14/README.md), [v1.2.13](docs/perf/v1.2.13/README.md), [v1.2.12](docs/perf/v1.2.12/README.md), [v1.2.9](docs/perf/v1.2.9/README.md), [v1.2.5](docs/perf/v1.2.5/README.md), [v1.2.3](docs/perf/v1.2.3/README.md), [v1.2.2](docs/perf/v1.2.2/README.md), [v1.2.1](docs/perf/v1.2.1/README.md), [v1.2.0](docs/perf/v1.2.0/README.md), 그리고 [`docs/perf/`](docs/perf/README.md) 아래 1.1.x·비교 아카이브.

---

## Ferrite가 더 빠른 이유

2026-12-26 같은 호스트에서 새로 실행한 외부 비교입니다(Ferrite v1.2.20 릴리스 LTO 대 Paper 26.3·Folia 26.3·Purpur 26.3·Leaf 26.3; 깨끗한 월드, view-distance 8, seed 0, 100·400봇, 부하별 1회). 이 섹션에는 이전 스냅샷 수치를 섞지 않았고, 방법과 한계는 위 성능 섹션의 비교 파트에 있습니다.

### 이유별 근거

| # | 주장 | v1.2.20 측정값 | 이유 (코드 위치) |
|---|---|---|---|
| 1 | 부하가 늘어도 접속이 빠름 | 100봇 접속 p50 **2.8 ms** vs Paper 2,278 ms · Folia 5,363 ms · Purpur 2,293 ms · Leaf 2,212 ms. 400봇: **10.8 ms** vs Paper 11,498 ms · Purpur 10,853 ms · Leaf 6,357 ms · Folia DNF | Rust 서버는 JIT 워밍업이 없고 accept 비용이 낮아 클라이언트 하니스가 플레이 준비 완료를 빨리 봅니다. 접속 정의는 실제 클라이언트 로딩 화면과 다르며, JVM 서버는 그 패킷 전에 더 많은 청크 작업을 합니다. |
| 2 | 작은 메모리 | 외부 100봇 피크 RSS: **676 MiB** vs Paper 1,654, Folia 1,635, Purpur 1,693, Leaf 1,674 MiB. 400봇: **904 MiB** vs Paper 2,443, Purpur/Leaf 3,200 / 3,382 MiB | 네이티브 바이너리, `mimalloc`, 지연 레지스트리 테이블, JVM 힙 없음. JVM은 `-Xms1G -Xmx4G`로 실행해 RSS 일부가 설정된 힙입니다. |
| 3 | 틱이 예산 안에 머무름 | 800봇/view 10: **평균 9.08 ms, p99 17.89 ms, 최대 30.2 ms, 50 ms 초과 0회**; 1,000봇/view 2: 평균 4.71 ms, p99 9.95 ms; 200봇/view 16: 평균 4.58 ms, p99 8.25 ms | 리전화된 병렬 틱 덕분에 바쁜 지역이 전역 틱 락을 잡지 않습니다(`ferrite-region` 스케줄러, 리전 소유 엔티티/유체/레드스톤). 인프로세스 수치에는 봇 클라이언트 CPU가 포함되며 서버 간 MSPT 주장은 하지 않습니다. |
| 4 | 외부 테스트에서 서버 CPU가 낮음 | 400봇 서버 프로세스 평균 CPU: **59%** vs Paper 452% · Folia DNF · Purpur 438% · Leaf 430%; 100봇: **40%** vs Paper 264% · Folia 229% · Purpur 268% · Leaf 258%. 인프로세스 매트릭스 800/view 10은 봇 클라이언트 포함 333% | 네이티브 스레드, GC/JIT 스레드 없음, 공유 패킷 일괄 인코딩. CPU는 외부 실행에서 프로세스 utime+stime을 경과 시간으로 나눈 값이며 접속 중 변동이 크고 코어별 포화 프로파일이 아닙니다. |
| 5 | 월드젠이 순수 Rust 병렬 | 12스레드 **1,071.7 chunks/s** (1스레드 182.0; 5.89×, 효율 49.1%), 네더 2,886.4 cps, 엔드 27,636.1 cps, 지형 1.637 ms/청크, 해시 `33a9ff429848d85d` (바닐라 블록 일치를 위해 의도적으로 변경) | 청크 생성은 순수 Rust이며 밀집 피처 타일, 융합 밀도 테이블, 메모이즈된 경계/구조 시작점, SIMD 배치 노이즈를 씁니다. 다른 서버의 월드젠 수치는 이 저장소에 없어 비교하지 않습니다. |

### Ferrite가 더 낫지 않은 부분

- **월드젠 스케일링은 완만해집니다.** 1,000 chunks/s 목표는 상단에서만 달성했습니다: 12스레드 오버월드 1,071.7 chunks/s(9스레드에서 처음 1,000 초과), 1스레드 대비 5.89×(효율 49.1%). 1스레드에서 청크당 p50 5.05 ms, p99 11.85 ms입니다.
- **이번 실행에서 Paper·Purpur·Leaf·Folia 대비 틱 시간·TPS 우위는 주장하지 않습니다.** 외부 비교는 접속, 서버 RSS/CPU, 수신 처리량만 측정하며 JVM 서버의 서버 측 TPS/MSPT 프로브는 없습니다. 이 문서의 틱 시간은 Ferrite 인프로세스 매트릭스입니다.
- **접속 지연 정의의 한계.** 하니스는 첫 플레이 준비 패킷에서 접속 타이머를 멈추므로 실제 클라이언트 로딩 화면과 같지 않고, JVM 서버는 그 전에 더 많은 청크를 생성·전송합니다. Folia 400봇 실행은 접속을 완료하지 못했고(연결 타임아웃), Paper 400봇도 Ferrite보다 훨씬 느리게 접속했으며 p99가 21,389 ms였습니다.
- **CPU는 평균값이며 공유 호스트입니다.** 프로세스 CPU는 실행 전체 평균(부팅 제외)이고 코어별 피크가 아니며, 매트릭스 호스트 부하는 0.5~5.39였습니다. 코어·메모리가 적은 호스트에서는 병렬 스케줄러의 이점이 제한됩니다.
- **비교 지점당 1회 실행.** 2026-12-26 비교는 서버·부하(100·400봇)별 새 실행 1회이며 튜닝한 A/B가 아닙니다. JVM 플래그는 `-Xms1G -Xmx4G`로 고정했고 기록한 설정 외 튜닝은 하지 않았습니다.
- **플러그인 범위는 부분적입니다.** 내장 JVM 호스트는 핵심 Bukkit/Paper API 10개 클래스의 비-NMS 메서드 100%를 덮지만 전체 생태계는 아니며 NMS 플러그인은 범위 밖입니다.
- **데스크톱 앱은 Windows 전용입니다.** Linux 데스크톱 GUI는 없고 Linux는 `--headless`로 실행합니다.
- 출처: [v1.2.20 리포트](docs/perf/v1.2.20/README.md), [metrics.json](docs/perf/v1.2.20/metrics.json), `docs/perf/v1.2.20/raw/` 원시 로그. 이전 리포트는 [이전 벤치마크](#이전-벤치마크)에 링크만 남깁니다.

---

## 윈도우 앱

Windows에서는 `ferrite-server.exe`에 네이티브 **Tauri 2 데스크톱 창**(`1080×720` 프레임리스 셸)이
내장됩니다. 웹뷰는 11개 IPC 명령으로 Rust와 통신하고, 게임 루프는 별도 스레드와 독립 Tokio
런타임에서 실행되므로 화면 리페인트나 콘솔 종료가 틱을 막지 않습니다.

<p align="center">
  <img src="docs/assets/ui/ui-console-dark.png" alt="Ferrite 윈도우 앱 콘솔: 실시간 로그, 텔레메트리 칩, 필터, 명령어 독" width="100%">
</p>

<sub>화면은 실제 [`crates/ferrite-server/ui`](crates/ferrite-server/ui) 프론트엔드를 헤드리스 브라우저에서 데모 데이터로 렌더링한 이미지입니다.</sub>

<details>
<summary><b>화면별 주요 기능</b> — 콘솔, 플러그인, 플레이어, 프리젠, 대시보드, 설정, 편집기, 다국어</summary>

<br>

| 화면 | 주요 기능 |
|---|---|
| **콘솔** | 전체 창 ANSI 제거 로그 뷰어(애니메이션 프레임 배치, 최대 2,500행 제한), 플로팅 텔레메트리 바(주소·프로토콜·버전·실시간 TPS/MSPT), 레벨 필터(`ALL`/`WARN+`/`ERROR`), `Ctrl+F` 검색, 원클릭 명령(`list`, `tps`, `mspt`, `save-all`, 난이도, 시간, 날씨, `plugins`, `help`), `↑`/`↓` 히스토리. |
| **플러그인** | 실제 jar 메타데이터·아이콘, JVM/네이티브 런타임과 로드·실패 상태, JVM 호스트 핫 on/off, `config.yml` 편집, 수동 Rust 변환의 대기/실행/완료 상태. |
| **플레이어** | 체력·배고픔·XP·게임모드·차원·좌표와 41칸 인벤토리를 실시간 표시. 수정은 콘솔과 같은 명령으로 실행하며, 입력 중인 필드는 1초 갱신이 덮어쓰지 않습니다. |
| **월드 프리젠** | 시작 청크 좌표·개수·차원을 직접 지정하고 초당 청크·진행률·ETA를 표시. 생성분은 256청크마다 해당 차원의 Anvil/FWorld에 flush됩니다. |
| **실시간 대시보드** | Rust 메트릭 1 Hz 스냅샷으로 6개 KPI 카드(5초 TPS, 평균 MSPT, p95/p99 MSPT, 연결 수, RX/TX, 월드젠 속도)와 120초 히스토리 캔버스 차트 4종·누적 카운터 표시. |
| **충돌 없는 설정** | `.fworld`/Anvil 스토리지, 압축, 워커 스레드, `--lighting-pool`, `--gpu-accel`, 네트워크 파이프라인 설정을 벤토 그리드로 제공. 실행 중 위험 항목은 잠금 처리되며 저장 시 검증 후 `ferrite.toml.bak` 백업 유지. **스냅샷 백업**으로 `backups/`에 즉시 저장(최소 6개 보관). |
| **고급 편집기** | `ferrite.toml` 원문 편집(`Ctrl+S` 저장, `Tab` 공백 2칸). 실제 Rust `Config` 파서로 사전 검증 후 교체. |
| **다국어 및 셸** | UI와 서버 로그 모두 **5개 언어**(한국어·영어·일본어·중국어·스페인어) 실시간 전환(`set_log_language`), 다크/라이트 글래스 테마, 최초 실행 EULA 안내, 30초 워치독이 포함된 안전 종료. |

1.1.3부터는 콘솔이 스테이지 안에서 스크롤되어 로그가 쌓여도 명령어 독이 화면 밖으로 밀리지 않고,
웹뷰를 리로드해도 실행 중인 서버 단계와 가동 시간을 복원합니다. 대시보드 차트는 높이만 바뀌는
리사이즈에도 backing store를 맞추고, 벤치 앱은 테마·언어를 저장하고, 부분 업로드를 중복 없이
재시도하며, Alt+F4에서 자식 프로세스를 정리합니다.

</details>

<details>
<summary><b>추가 스크린샷 및 단축키</b> — 대시보드, 설정, TOML 편집기, 라이트 테마</summary>

<br>

<p align="center">
  <img src="docs/assets/ui/ui-dashboard-dark.png" alt="Ferrite 실시간 대시보드: TPS, MSPT, 네트워크, 월드젠 차트 및 누적 카운터" width="100%">
</p>
<p align="center">
  <img src="docs/assets/ui/ui-settings-dark.png" alt="Ferrite 윈도우 설정: 스토리지, 스레딩, 네트워크 파이프라인, 스냅샷 제어" width="100%">
</p>
<p align="center">
  <img src="docs/assets/ui/ui-config-dark.png" alt="Ferrite 고급 ferrite.toml 편집기 및 검증 상태 배지" width="100%">
</p>
<p align="center">
  <img src="docs/assets/ui/ui-plugins-dark.png" alt="Ferrite 윈도우 앱 플러그인: JVM/네이티브 카드, 핫 on/off, Rust 변환 상태, config.yml 편집기" width="100%">
</p>
<p align="center">
  <img src="docs/assets/ui/ui-players-dark.png" alt="Ferrite 윈도우 앱 플레이어: 실시간 체력·배고픔·XP·게임모드와 41칸 인벤토리 편집" width="100%">
</p>
<p align="center">
  <img src="docs/assets/ui/ui-world-dark.png" alt="Ferrite 윈도우 앱 월드 프리젠: 시작 청크·개수·차원, 속도·진행률·ETA" width="100%">
</p>

<p align="center">
  <img src="docs/assets/ui/ui-console-light.png" alt="Ferrite 라이트 테마 콘솔" width="100%">
</p>

| 단축키 | 동작 |
|---|---|
| `Ctrl+F` | 로그 검색창 포커스 |
| `Ctrl+L` | 콘솔 로그 비우기 |
| `Ctrl+S` | 고급 편집기에서 `ferrite.toml` 검증 후 저장 |
| `↑` / `↓` | 명령어 히스토리 탐색 |
| `Esc` | 검색 초기화 후 명령어 입력줄로 복귀 |
| `Tab` | TOML 편집기에서 공백 2칸 삽입 |

</details>

---

## 아키텍처

```mermaid
flowchart LR
  C["Minecraft 26.3 클라이언트<br/>프로토콜 777"] --> N["ferrite-net<br/>프레이밍 · CFB8 · SharedFrame · 속도 제한"]
  N --> R["ferrite-region<br/>Folia 스타일 리저나이저 + 병렬 스케줄러"]

  R --> E["ferrite-entity<br/>몹 90종 · AI · 경로탐색"]
  R --> W["ferrite-world<br/>청크 · .fworld v4 / Anvil"]
  R --> L["ferrite-light<br/>ScalableLux 스타일 풀"]
  R --> G["ferrite-worldgen<br/>SIMD 밀도 · 구조물 52종"]

  W --> D[("월드 데이터<br/>.fworld / .mca")]
  P["Paper / Spigot / Folia .jar"] --> H["ferrite-plugin-host<br/>JVM 호스트 + C-ABI v2 네이티브"]
  H --> R
  R --> O["관측성<br/>/tps · /mspt · /profile · :9100 /metrics"]
```

<details>
<summary><b>핵심 서브시스템</b> — 리전, 스토리지, 네트워크, 라이팅, 관측성</summary>

<br>

| 서브시스템 | 설계 특징 |
|---|---|
| **리전 멀티스레딩** | 활성 청크가 엔티티·유체·레드스톤·예약 틱을 소유하는 리전으로 동적 병합/분할됩니다. 리전 간 경계 작업은 전역 틱 락 없이 비동기 핸드오프 시그널(`FluidPlace`, `NeighborUpdate`, `RedstoneChange`, 포탈/텔레포트)로 전달합니다. |
| **스토리지 및 `ferrite-server convert`** | 기본 **`.fworld`(`FWRD` v4)**는 청크별 zstd 레코드와 `xxh32` 체크섬으로 원자적 증분 저장(`1.78 ms` / 4청크)과 롤링 스냅샷을 제공합니다. 표준 **Anvil(`.mca`)** 호환 및 `ferrite-server convert`(`anvil-to-fworld`, `fworld-to-anvil`, `snapshot`, `verify`, `recompress`)를 포함합니다. |
| **네트워크 및 보안** | `SharedFrame`이 다중 수신자 패킷을 한 번만 인코딩·압축하며, `4 KiB` 이상 배치는 압축과 CFB8 암호화를 블로킹 워커로 오프로드합니다. Mojang 인증, 서명 채팅, Velocity/BungeeCord 포워딩, 토큰 버킷 스팸 제한 및 O(1) IP당 연결 제한을 지원합니다. |
| **라이팅 및 월드젠** | `--lighting-pool`은 워커 로컬 엔진으로 결정적 전체 높이 라이팅을 수행합니다. 순수 Rust 월드젠은 `Noise`/`ShiftedNoise`/`ShiftA`/`ShiftB`/`Spline`을 AVX2/SIMD 배치로 처리하고 `5×5` 셀 코너의 2D `Cached` 노드를 프리워밍합니다. |
| **관측성** | 내장 `/tps`, `/mspt`, `/profile`(대화형 HTML 플레임그래프 내보내기), `:25575` RCON, `:9100` Prometheus `/metrics` 엔드포인트를 제공합니다. |

</details>

<details>
<summary><b>이중 플러그인 생태계</b> — 임베디드 JVM 호스트 또는 네이티브 Rust C-ABI v2</summary>

<br>

| 방식 | 크레이트 | 동작 방식 | 적합한 용도 |
|---|---|---|---|
| **임베디드 JVM 호스트** | `ferrite-plugin-host`, `ferrite-jvm` | 수정 없는 Paper/Spigot/Folia `.jar` 플러그인을 프로세스 내 JVM에서 실행. 핵심 Bukkit/Paper API 10개 클래스의 비-NMS 메서드 **100%** 커버. | 대형·서드파티 `.jar` 플러그인 |
| **네이티브 Rust C-ABI v2** | `ferrite-plugin-convert`, `ferrite-dynamic-plugins` | `.jar` 바이트코드를 의존성 없는 Rust `cdylib`로 트랜스파일(C-ABI v1/v2 훅 19종). 핫로드 및 대형 플러그인 JVM 자동 폴백(`auto-convert-native`) 지원. | JVM 오버헤드 없는 고성능 확장 |

</details>

---

## 바닐라 패리티

월드젠은 공식 26.3 서버 오라클(시드 `777`, [월드젠 핸드오프](docs/handoff/2026-12-01-worldgen-complete.md))과 블록·바이옴 단위로 대조 검증하며, 구조물은 **52 / 52** 일치합니다.

<details>
<summary><b>월드젠 오라클 검증 표</b></summary>

<br>

| 영역 | 바닐라 26.3 대조 대상 | 일치율 |
|---|---|---:|
| 엔드, 106청크 | `end_stone`, `obsidian`, `iron_bars`, `bedrock` | **100.0000%** (`821,337 / 821,337`) |
| 네더 바이옴, 225청크 | 230,400 바이옴 셀 | **100.0000%** |
| 네더 블록, 49청크 | glowstone, quartz, gold, debris, blackstone | **100.00% 재현율** |
| 얼어붙은 바다, 81청크 | snow, ice, packed/blue ice | **99.67–100%** |
| 오버월드 지표, 15청크 | 비-마을 3,840컬럼 | **100.0000%** (`3,840 / 3,840`) |
| 구조물 | 직소 + 비-직소 20종 전체 | **52 / 52** |

<sub>바닐라 자체도 청크 로드 순서에 따라 데코레이션 순서가 달라지므로 저장된 오라클은 진단 지표로 활용합니다.</sub>

</details>

<details>
<summary><b>게임플레이 및 프로토콜 777 커버리지</b> — 몹 90/90, 엔티티 161/161, 명령어 94/94</summary>

<br>

| 도메인 | 구현 범위 |
|---|---|
| **프로토콜 777 및 아이템** | Play/Configuration/Login/Status 코덱, AES/CFB8, 서명 채팅, `PlayPingRequest`/`PlayPongResponse`, `GameRuleValues`/`SetGameRule`, `DamageEvent`, 모루 `CustomName` 텍스트 컴포넌트, 26.3 아이템 컴포넌트 와이어 인코딩(`firework_explosion`, `fireworks`, `pot_decorations`, `block_state`, `suspicious_stew_effects` 등). |
| **몹 및 엔티티** | 몹 **90/90** (26.3 `Creaking` + `creaking_heart` 수명주기, `HappyGhast`, `CopperGolem`, `SulfurCube`, `Warden`, `Breeze`, `Armadillo`, `Bogged`, `EnderDragon`, `Wither` 포함), 엔티티 **161/161**, 주민 거래/가십/스케줄, 교배, 끈, 탈것, 철퇴(Mace)·돌풍(Wind Burst) 전투. |
| **월드 메커니즘** | 블록 엔티티 **49/49**, 인챈트 **43/43**, 상태 효과 **40/40**, 레드스톤, 피스톤, 호퍼, 양조, 신호기, 금고(Vault), 유체, 불, 중력, `SculkPatch` 깊은 어둠 확산, 네더·엔드 차원 포탈. |
| **전리품·조합·명령어** | 데이터 기반 26.3 전리품 테이블(확장 `location_check`, `set_item`, `set_fireworks`, `set_custom_model_data`, `set_random_dyes`), 전체 조합/대장장이/석재 절단/화로/양조, 명령어 루트 **94/94** 및 게임 규칙([`COMMANDS-STATUS.md`](docs/COMMANDS-STATUS.md)). |

</details>

---

## 워크스페이스 (28개 크레이트)

<details>
<summary><b>계층별 크레이트 맵</b></summary>

<br>

| 계층 | 크레이트 | 역할 |
|---|---|---|
| **프로토콜·네트워크** | `ferrite-protocol`, `ferrite-net`, `ferrite-text` | 26.3/777 패킷 코덱, 프레이밍, CFB8 암호화, `SharedFrame`, 라이터 오프로드, 속도 제한, 텍스트 컴포넌트 |
| **리전 코어** | `ferrite-region`, `ferrite-math` | Folia 스타일 리저나이저, 병렬 리전 스케줄러, AABB/벡터/레이캐스트 수학 |
| **월드·월드젠** | `ferrite-world`, `ferrite-worldgen`, `ferrite-light`, `ferrite-nbt`, `ferrite-data`, `ferrite-fetch` | 청크, `.fworld`/Anvil IO, SIMD 밀도/바이옴/구조물, 병렬 라이팅 풀, NBT/SNBT, 바닐라 26.3 데이터 테이블·순수 Rust 추출기 |
| **게임플레이** | `ferrite-entity`, `ferrite-fluid`, `ferrite-inventory`, `ferrite-item`, `ferrite-recipe`, `ferrite-loot` | 몹·AI, 유체, 컨테이너 메뉴, 아이템 컴포넌트·와이어 코덱, 조합법, 전리품 테이블 |
| **명령·운영** | `ferrite-command`, `ferrite-admin`, `ferrite-profiler`, `ferrite-config`, `ferrite-console` | Brigadier 디스패처, 게임 규칙, 밴/OP/화이트리스트, `/tps`/`/mspt`/플레임그래프, TOML 설정, 콘솔 |
| **플러그인** | `ferrite-plugin-host`, `ferrite-jvm`, `ferrite-dynamic-plugins`, `ferrite-plugin-convert`, `ferrite-plugin-meta` | 임베디드 JVM Paper/Spigot 호스트, JNI 브리지, C-ABI v2 네이티브 로더, `.jar` 바이트코드 변환기, 메타데이터 |
| **서버 바이너리** | `ferrite-server` | CLI 및 Windows Tauri 2 데스크톱 앱, 월드 루프 배선, RCON, Prometheus `/metrics`, `fetch`·`convert`·`plugin-convert` 하위 명령 |

</details>

---

## 현재 상태 및 문서

| 상태 | 내용 |
|---|---|
| ✅ **자동 검증 완료** | 프로토콜 26.3/777, 암호화, 서명 채팅, Velocity/Bungee, 리전 멀티스레딩, `.fworld`/Anvil IO, 병렬 라이팅, 전 차원 순수 Rust 월드젠(구조물 52/52), 몹 90/90, 엔티티 161/161, 블록 엔티티 49/49, 인챈트 43/43, 상태 효과 40/40, 레드스톤/피스톤/호퍼/양조/신호기, 네더·엔드 보스전, 명령어 루트 94/94, 비-NMS Paper/Bukkit API 커버리지, Ubuntu/Windows PGO 릴리스. |
| ⛔ **수동 확인 대기** | 실제 Minecraft 26.3 클라이언트 화면/UI 검증([`docs/manual-checklist.md`](docs/manual-checklist.md)) 및 물리 Windows 데스크톱 Tauri 2 창 확인. |

<details>
<summary><b>문서 및 벤치마크 아카이브 색인</b></summary>

<br>

| 문서 | 내용 |
|---|---|
| [`docs/README.md`](docs/README.md) | 전체 문서 색인 |
| [`docs/CONFIG.md`](docs/CONFIG.md) · [`docs/CONFIG-PAPER.md`](docs/CONFIG-PAPER.md) | `ferrite.toml` 및 Paper/Bukkit 설정 레퍼런스 |
| [`docs/COMMANDS-STATUS.md`](docs/COMMANDS-STATUS.md) | 94개 명령어 루트 구현 현황 |
| [`docs/OPTIMIZATIONS.md`](docs/OPTIMIZATIONS.md) | 성능 최적화 및 핫패스 개선 이력 |
| [`docs/perf/v1.2.20/README.md`](docs/perf/v1.2.20/README.md) | `v1.2.20` 릴리스 LTO 전체 매트릭스: 13개 봇 시나리오, 월드젠 1~12스레드·전 차원, 지형 5회, Paper/Folia/Purpur/Leaf 동일 호스트 100/400봇 비교 |
| [`docs/perf/v1.2.17/README.md`](docs/perf/v1.2.17/README.md) | `v1.2.17` 이전 전체 매트릭스: 13개 봇 시나리오, 월드젠 1~12스레드·전 차원, 지형 5회, Paper/Folia/Purpur/Leaf 동일 호스트 100/400봇 비교 |
| [`docs/perf/v1.2.16/README.md`](docs/perf/v1.2.16/README.md) | `v1.2.16` 릴리스 LTO 전체 매트릭스: 13개 봇 시나리오, 월드젠 1~12스레드·전 차원, 지형 5회, Paper/Folia/Purpur/Leaf 동일 호스트 100/400봇 비교 |
| [`docs/perf/v1.2.14/README.md`](docs/perf/v1.2.14/README.md) | `v1.2.14` 전체 매트릭스: 13개 봇 시나리오, 접속/RSS/CPU 차트, 틱 단계, 1~12스레드 월드젠 스케일링, 전 차원, 지형 해시 및 Bukkit 계열 서버 비교 |
| [`docs/perf/v1.2.13/README.md`](docs/perf/v1.2.13/README.md) | `v1.2.13` 전체 매트릭스 (이전 기준선) |
| [`docs/perf/v1.2.12/README.md`](docs/perf/v1.2.12/README.md) | `v1.2.12` 전체 매트릭스: 13개 봇 시나리오, 스레드/RSS/접속 차트, 월드젠 스케일링, 지형 해시 및 1.2.9 대비 델타 |
| [`docs/perf/v1.2.9/README.md`](docs/perf/v1.2.9/README.md) | `v1.2.9` 전체 매트릭스: 13개 봇 시나리오, 틱 단계, 월드젠, 지형 해시 및 1.2.5 대비 델타 |
| [`docs/perf/v1.2.5/README.md`](docs/perf/v1.2.5/README.md) | `v1.2.4` 전체 매트릭스: 13개 봇 시나리오, 틱 단계, 접속/RSS/CPU, 월드젠 스케일링, 지형 해시 및 1.2.3 대비 델타(저장·SLP·프리젠은 이월) |
| [`docs/perf/v1.2.3/README.md`](docs/perf/v1.2.3/README.md) | `v1.2.3` 전체 매트릭스: 13개 봇 시나리오, 7개 차트, 틱 단계, 접속/RSS/CPU, 월드젠, 지형 해시 및 1.2.2 대비 델타(아카이브) |
| [`docs/perf/v1.2.2/README.md`](docs/perf/v1.2.2/README.md) | `v1.2.2` 전체 매트릭스: 13개 봇 시나리오, 8개 차트, 틱 단계, 접속/RSS/CPU, 월드젠, 프리젠, 스토리지, SLP (아카이브) |
| [`docs/perf/v1.2.1/README.md`](docs/perf/v1.2.1/README.md) | `v1.2.1` 릴리스 매트릭스 (아카이브): 13개 봇 시나리오, 월드젠 A/B, p99.9/피크 RSS/CPU 및 1.2.0 대비 델타 |
| [`docs/perf/v1.2.0/README.md`](docs/perf/v1.2.0/README.md) | `v1.2.0` 전체 매트릭스: 13개 봇 시나리오, 틱 단계별 시간, 월드젠, SLP, 스토리지 및 1.1.4 대비 델타 |
| [`docs/perf/v1.1.4/README.md`](docs/perf/v1.1.4/README.md) | `v1.1.4` 릴리스 매트릭스 (아카이브): 13개 봇 시나리오, 틱 단계별 시간, 월드젠, SLP, 스토리지 및 1.1.3 대비 델타 |
| [`docs/perf/v1.1.3/README.md`](docs/perf/v1.1.3/README.md) | `v1.1.3` 릴리스 매트릭스 (아카이브): 13개 봇 시나리오, 틱 단계별 시간, 월드젠, SLP, 스토리지 및 델타 |
| [`docs/perf/v1.1.1/README.md`](docs/perf/v1.1.1/README.md) | `v1.1.1` 릴리스 매트릭스: 13개 봇 시나리오, 틱 단계별 시간, 월드젠, SLP 및 스토리지 |
| [`docs/perf/v1.1.0/README.md`](docs/perf/v1.1.0/README.md) | `v1.1.0` 릴리스 매트릭스: 100–1,000봇, 수신 처리량, 월드젠 및 SLP (이전) |
| [`docs/perf/v1.0.9/README.md`](docs/perf/v1.0.9/README.md) · [`v1.0.9-extreme`](docs/perf/v1.0.9-extreme/README.md) | `v1.0.9` 벤치마크, 5개 버전 성능 추이 및 1,000봇 극한 부하 아카이브. |
| [`docs/perf/v1.0.6/README.md`](docs/perf/v1.0.6/README.md) · [`v1.0.6-extreme`](docs/perf/v1.0.6-extreme/README.md) | `v1.0.6` 벤치마크 및 극한 부하 아카이브. |
| [`docs/perf/2026-12-07/README.md`](docs/perf/2026-12-07/README.md) | 로케이터 바 샤딩 A/B (400/800봇, 교차 실행, 원시 로그) |
| [`docs/BACKLOG.md`](docs/BACKLOG.md) | 미완료 과제 및 마일스톤 기록 |

</details>

---

## 법적 고지

Ferrite는 Mojang의 코드나 에셋을 배포하지 않습니다. 바닐라 데이터는 공식 서버 jar에서 로컬
`vanilla/` 디렉터리(gitignore 처리)로 추출해 사용합니다. Minecraft는 Mojang Studios의 상표이며,
Ferrite는 Mojang 또는 Microsoft와 제휴하지 않은 비공식 프로젝트입니다.

**GPL-3.0-or-later** 라이선스로 배포됩니다([`LICENSE`](LICENSE)). 서드파티 고지는 [`NOTICE.md`](NOTICE.md)를 참고하세요.
