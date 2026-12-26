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
  <a href="#한눈에-보기">한눈에 보기</a> ·
  <a href="#1220에서-달라진-점">달라진 점</a> ·
  <a href="#장점과-단점">장단점</a> ·
  <a href="#비교">비교</a> ·
  <a href="#벤치마크">벤치마크</a> ·
  <a href="#빠른-시작-및-배포">빠른 시작</a> ·
  <a href="#윈도우-앱">윈도우 앱</a> ·
  <a href="#아키텍처">아키텍처</a> ·
  <a href="docs/README.md">문서</a> ·
  <a href="README.md">English</a>
</p>

</div>

> [!NOTE]
> **Ferrite**는 Rust로 처음부터 작성한 비공식 **Minecraft Java 26.3 (프로토콜 777)** 서버입니다.
> 월드를 독립된 리전으로 나눠 병렬로 틱하고(Folia 방식), 바닐라 동작은 공식 26.3 서버 jar에서 추출한
> 데이터로 재현합니다. Mojang 코드와 에셋은 배포하지 않습니다.

## 한눈에 보기

| ⚡ 부팅 | 👥 800봇, view 10 | 🌍 월드젠 12스레드 | 🚪 100봇 접속 p50 |
|:---:|:---:|:---:|:---:|
| **1초** | 틱당 **9.08 ms** | 초당 **1,072** 청크 | **2.8 ms** |
| Paper: 11초 | 틱 예산은 50 ms | 1스레드: 182 | Paper: 2,278 ms |

**이럴 때 맞습니다:** 가볍고 빨리 켜지는 26.3 서버가 필요하고 NMS 플러그인이 없어도 될 때.
**아직 맞지 않습니다:** NMS 플러그인에 의존하거나, Linux GUI가 필요하거나, 모든 세부 동작이 바닐라와 같다는 보증이 필요할 때.

## 1.2.20에서 달라진 점

| 영역 | 변경 |
|---|---|
| 🌍 월드젠 | 바닐라 26.3과 같은 블록을 생성. 네더/엔드 지형은 청크당 한 번만 생성 |
| 🧱 블록 | 울타리·유리판·벽이 바닐라처럼 연결. 부착 블록을 유리 위에 설치 가능 |
| 🔴 레드스톤 | 유리 위 와이어에 전원이 들어오고 유지됨. 와이어 네트워크는 틱당 한 번 계산 |
| 📦 청크 | 청크 패킷은 시청자가 요청할 때만 인코딩 |
| 📌 Forceload | 접속자가 없어도 강제 로드 청크가 로드됨 |
| 🛠️ 릴리스 | Linux 서버 빌드에 PGO 기본 적용 |

자세한 내용: [릴리즈 노트](docs/release-notes-v1.2.20.md).

### 성능 변화: 1.2.19 → 1.2.20

<p align="center">
  <img src="docs/perf/v1.2.20/improvement.png" alt="1.2.19 대비 1.2.20 배율 차트: 월드젠은 1.75~7배 빨라졌고 일부 틱 시간과 메모리는 나빠짐" width="100%">
</p>

| 지표 | 1.2.19 | 1.2.20 | 변화 |
|---|---:|---:|:---:|
| 오버월드 월드젠 12스레드 (cps) | 611.7 | **1,071.7** | 🟢 +75% |
| 오버월드 월드젠 1스레드 (cps) | 99.9 | **182.0** | 🟢 +82% |
| 네더 월드젠 12스레드 (cps) | 872.5 | **2,886.4** | 🟢 +231% |
| 엔드 월드젠 12스레드 (cps) | 3,920.2 | **27,636.1** | 🟢 +605% |
| 100봇 접속 p50 (ms) | 4.77 | **2.76** | 🟢 -42% |
| 400봇 접속 p50 (ms) | 9.43 | **10.81** | 🔴 +15% |
| 지형+표면 (ms/청크) | 1.47 | **1.64** | 🔴 +11% |
| 100봇 피크 RSS, 서버만 (MiB) | 459 | **676** | 🔴 +47% |
| 400봇 피크 RSS, 서버만 (MiB) | 703 | **904** | 🔴 +29% |

13개 봇 시나리오의 평균 틱 시간은 **8개 개선, 3개 악화, 2개는 3% 이내**입니다([전체 표](#13개-봇-시나리오-전체)).

> [!IMPORTANT]
> 두 릴리스는 부하가 다른 공유 호스트에서 다른 날 측정했으므로 짝지은 A/B 비교가 아닙니다.
> 느려진 틱 시간과 늘어난 메모리의 원인은 아직 확인하지 못했습니다.

## 장점과 단점

### ✅ 장점

| 강점 | 근거 | 이유 |
|---|---|---|
| 거의 즉시 켜짐 | 부팅 1.0초, Java 서버는 10~11초 | 네이티브 바이너리, JVM·JIT 워밍업 없음 |
| 빠른 접속 | 100봇 p50 2.8 ms, 다른 서버는 2,212 ms 이상 | 가벼운 accept 경로, 청크 패킷 공유 |
| 작은 메모리 | 100봇에서 676 MiB, 다른 서버는 1,635 MiB 이상 | JVM 힙 없음, 지연 레지스트리 테이블 |
| 병렬 틱 | 800봇에서 50 ms 초과 0회 | Folia 방식 리전, 전역 틱 락 없음 |
| 빠른 월드젠 | 12스레드 오버월드 초당 1,072 청크 | 순수 Rust, SIMD 노이즈, 구조 조회 메모이제이션 |
| 두 가지 플러그인 경로 | Paper/Spigot/Folia `.jar`를 내장 JVM에서 실행하거나 네이티브 Rust로 자동 변환 | 핵심 Bukkit/Paper API 10개 클래스의 비-NMS 메서드 100% |
| 운영 도구 내장 | 윈도우 앱, `/profile` 플레임그래프, Prometheus, RCON, Velocity/Bungee | 바이너리 하나 |

### ❌ 단점

| 약점 | 내용 |
|---|---|
| 고부하 틱 시간 퇴보 | 800봇/view 10 평균 7.32 → 9.08 ms, p99 11.73 → 17.89 ms |
| 메모리 증가 | 서버 단독 피크 RSS 459 → 676 MiB(100봇), 703 → 904 MiB(400봇) |
| 월드젠 스케일링 둔화 | 12스레드에서 5.9배(효율 49%) |
| NMS 플러그인 미지원 | 플러그인 호환은 부분적이며 전체 생태계가 아님 |
| GUI는 Windows 전용 | Linux는 `--headless`로 실행 |
| 클라이언트 확인은 수동 | 실제 26.3 클라이언트 화면 확인이 남아 있음([체크리스트](docs/manual-checklist.md)) |
| 비공식·초기 프로젝트 | Mojang과 무관. 실사용 전 월드 백업 필요 |

## 비교

### 같은 호스트에서 측정

같은 장비, 새 월드, view distance 8, seed 0, 같은 봇 클라이언트, 지점당 1회. JVM은 `-Xms1G -Xmx4G`.
접속은 p50 / p99 ms, RSS는 MiB, CPU는 서버 프로세스 평균입니다.

| 서버 | 부팅 | 접속 100 | RSS 100 | CPU 100 | 접속 400 | RSS 400 | CPU 400 |
|---|---:|---:|---:|---:|---:|---:|---:|
| **Ferrite 1.2.20** | 1.0 s | **2.8 / 18** | 676 | 40% | **10.8 / 165** | 904 | 59% |
| Paper 26.3 | 11.1 s | 2,278 / 2,456 | 1,654 | 264% | 11,498 / 21,389 | 2,443 | 452% |
| Folia 26.3 | 10.1 s | 5,363 / 9,466 | 1,635 | 229% | DNF | DNF | DNF |
| Purpur 26.3 | 11.1 s | 2,293 / 2,507 | 1,693 | 268% | 10,853 / 18,553 | 3,200 | 438% |
| Leaf 26.3 | 11.1 s | 2,212 / 2,408 | 1,674 | 258% | 6,357 / 17,231 | 3,382 | 430% |

<p align="center">
  <img src="docs/perf/v1.2.20/compare-bukkit.png" alt="100봇과 400봇에서 Ferrite 1.2.20과 Paper, Folia, Purpur, Leaf 비교" width="100%">
</p>

> [!WARNING]
> 튜닝한 A/B가 아닙니다. Java 서버의 TPS/MSPT는 측정하지 **않았으므로** 틱 시간 우위는 주장하지 않습니다.
> "접속"은 첫 플레이 준비 패킷에서 끝나며 Java 서버는 그 전에 더 많은 청크를 보냅니다. Folia는 400봇 접속을 끝내지 못했습니다(DNF).

### 기능

| | **Ferrite** | Paper | Folia | Purpur / Leaf |
|---|---|---|---|---|
| 언어 | Rust, GC 없음 | Java | Java | Java |
| 틱 | 병렬 리전 | 단일 메인 스레드 | 병렬 리전 | 단일 메인 스레드 |
| 월드 저장 | `.fworld` v4와 Anvil | Anvil | Anvil | Anvil |
| Bukkit 플러그인 | 부분(비-NMS) | 전체 | Folia 대응만 | 전체(Paper 호환) |
| 바닐라 성숙도 | 재구현, 검증 중 | 성숙 | 성숙 | 성숙 |
| 관리 UI | 윈도우 앱 + 콘솔 | 콘솔 | 콘솔 | 콘솔 |

## 벤치마크

**환경:** 공유 12-vCPU Xeon 8358, RAM 62 GiB, 릴리스 LTO, 2026-12-26, 1분 부하 0.5~5.39.
봇 수치는 2회 중앙값(800/view 10은 3회)입니다. 이 매트릭스는 서버와 봇이 한 프로세스라 RSS·CPU에 봇이 포함됩니다.
전체 리포트: [v1.2.20](docs/perf/v1.2.20/README.md) · 원본: [metrics.json](docs/perf/v1.2.20/metrics.json) · 로그: `docs/perf/v1.2.20/raw/`.

### 13개 봇 시나리오 전체

틱 시간(ms), `1.2.19 → 1.2.20`. 🟢 개선 · 🔴 악화 · ⚪ 3% 이내.

| 시나리오 | 평균 | Δ | p99 | Δ | 피크 RSS MiB | CPU |
|---|---:|:---:|---:|:---:|---:|---:|
| 800봇 · view 10 | 7.32 → **9.08** | 🔴 +24% | 11.73 → **17.89** | 🔴 +53% | 974 | 333% |
| 800봇 · view 6 | 5.56 → **5.77** | 🔴 +4% | 12.05 → **13.09** | 🔴 +9% | 906 | 250% |
| 400봇 · view 10 | 5.95 → **5.46** | 🟢 -8% | 10.36 → **10.56** | ⚪ +2% | 551 | 136% |
| 1,000봇 · view 2 | 4.33 → **4.71** | 🔴 +9% | 8.92 → **9.95** | 🔴 +11% | 829 | 275% |
| 200봇 · view 16 | 4.75 → **4.58** | 🟢 -3% | 9.09 → **8.25** | 🟢 -9% | 455 | 81% |
| 400봇 · view 6 | 3.72 → **3.29** | 🟢 -12% | 8.00 → **8.44** | 🔴 +5% | 504 | 92% |
| 800봇 · 정지 | 3.21 → **3.27** | ⚪ +2% | 5.30 → **5.93** | 🔴 +12% | 691 | 94% |
| 400봇 · forceload ×10 | 3.52 → **3.26** | 🟢 -8% | 7.36 → **7.61** | 🔴 +3% | 534 | 93% |
| 400봇 · view 2 | 1.99 → **1.78** | 🟢 -10% | 4.26 → **4.18** | ⚪ -2% | 365 | 62% |
| 400봇 · 1 ms 접속 폭주 | 1.96 → **1.72** | 🟢 -12% | 4.50 → **4.13** | 🟢 -8% | 350 | 64% |
| 400봇 · 슈퍼플랫 | 0.91 → **0.78** | 🟢 -14% | 1.98 → **1.90** | 🟢 -4% | 274 | 47% |
| 100봇 · view 2 | 0.78 → **0.74** | 🟢 -5% | 2.14 → **1.76** | 🟢 -18% | 175 | 15% |
| 100봇 · 슈퍼플랫 | 0.29 → **0.28** | ⚪ -1% | 0.60 → **0.62** | ⚪ +3% | 136 | 10% |

<details>
<summary><b>차트: 틱 시간, 접속 지연, 자원 사용, 틱 단계</b></summary>
<br>

<p align="center">
  <img src="docs/perf/v1.2.20/latency-tail.png" alt="13개 시나리오 평균·p99 틱 시간" width="100%">
</p>
<p align="center">
  <img src="docs/perf/v1.2.20/bench-join.png" alt="접속 지연 p50·p99" width="100%">
</p>
<p align="center">
  <img src="docs/perf/v1.2.20/bench-resources.png" alt="피크 RSS와 CPU" width="100%">
</p>
<p align="center">
  <img src="docs/perf/v1.2.20/bench-stages.png" alt="800봇 view 10 주요 틱 단계" width="100%">
</p>

</details>

### 월드젠

| 초당 청크 | 1스레드 | 4스레드 | 12스레드 |
|---|---:|---:|---:|
| Overworld | 179 | 644 | 1,024 |
| Nether | 442 | 1,747 | 2,886 |
| End | 5,095 | 18,593 | 27,636 |

> 월드젠 수치는 두 번의 `worldgen_bench` 실행에서 가져왔습니다. 위 차원별 표(128청크×3회)의 Overworld는 179.3 / 644.3 / 1,023.8 cps이고, 아래 오버월드 스레드 스케일링 표(256청크×5회)는 182.0 / 635.1 / 1,071.7 cps로 각각 중앙값입니다.

<p align="center">
  <img src="docs/perf/v1.2.20/bench-worldgen.png" alt="월드젠 스레드 스케일링과 차원별 처리량" width="100%">
</p>

<details>
<summary><b>오버월드 1~12스레드 스케일링 (256청크×5회)</b></summary>
<br>

| 스레드 | 청크/초 | 배속 | 효율 | p50 ms | p99 ms |
|---:|---:|---:|---:|---:|---:|
| 1 | 182.0 | 1.00× | 100% | 5.05 | 11.85 |
| 2 | 344.5 | 1.89× | 95% | 5.33 | 11.75 |
| 3 | 502.8 | 2.76× | 92% | 5.47 | 12.11 |
| 4 | 635.1 | 3.49× | 87% | 5.70 | 14.26 |
| 5 | 797.5 | 4.38× | 88% | 5.66 | 12.40 |
| 6 | 922.1 | 5.07× | 84% | 5.90 | 14.02 |
| 7 | 931.1 | 5.12× | 73% | 6.63 | 15.48 |
| 8 | 954.6 | 5.24× | 66% | 7.77 | 17.14 |
| 9 | 1,007.1 | 5.53× | 62% | 8.40 | 18.37 |
| 10 | 1,040.6 | 5.72× | 57% | 8.86 | 21.04 |
| 11 | 1,013.8 | 5.57× | 51% | 9.57 | 23.50 |
| 12 | 1,071.7 | 5.89× | 49% | 9.85 | 21.86 |

</details>

지형+표면만: **1.637 ms/청크**(5회 중앙값), 해시 `33a9ff429848d85d`; `worldgen_hash` md5 `d6066ba9b363437855e3f96cc4832be3`.
생성 블록을 바닐라에 맞춰 바꿨기 때문에 두 해시 모두 1.2.19와 다릅니다.

### 재현 방법

```sh
source tools/env.sh
export FERRITE_VANILLA_ROOT=$PWD/vanilla/26.3/generated
cargo build --release -p ferrite-bench --bin ferrite-bench -p ferrite-server --bin ferrite-server
tools/bench_matrix_v1_2_20.sh docs/perf/v1.2.20/raw/full/reps
cargo run --release -p ferrite-server --example worldgen_bench -- docs/perf/v1.2.20/worldgen-1220.csv
tools/bench_compare_v1_2_20.sh docs/perf/v1.2.20/raw/compare
python3 tools/bench_metrics_v1_2_20.py && python3 tools/bench_charts_v1_2_20.py && python3 tools/bench_improve_v1_2_20.py
```

이전 리포트: [v1.2.19](docs/perf/v1.2.19/README.md) · [v1.2.18](docs/perf/v1.2.18/README.md) · [v1.2.17](docs/perf/v1.2.17/README.md) · [v1.2.16](docs/perf/v1.2.16/README.md) · [v1.2.15](docs/perf/v1.2.15/README.md) · [v1.2.14](docs/perf/v1.2.14/README.md) · [v1.2.13](docs/perf/v1.2.13/README.md) · [v1.2.12](docs/perf/v1.2.12/README.md) · [v1.2.9](docs/perf/v1.2.9/README.md) · [v1.2.5](docs/perf/v1.2.5/README.md).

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

문서: [목록](docs/README.md) · [설정](docs/CONFIG.md) · [명령어](docs/COMMANDS-STATUS.md) · [최적화 기록](docs/OPTIMIZATIONS.md) · [백로그](docs/BACKLOG.md) · [벤치 아카이브](docs/perf/README.md)

---

## 법적 고지

Ferrite는 Mojang의 코드나 에셋을 배포하지 않습니다. 바닐라 데이터는 공식 서버 jar에서 로컬
`vanilla/` 디렉터리(gitignore 처리)로 추출해 사용합니다. Minecraft는 Mojang Studios의 상표이며,
Ferrite는 Mojang 또는 Microsoft와 제휴하지 않은 비공식 프로젝트입니다.

**GPL-3.0-or-later** 라이선스로 배포됩니다([`LICENSE`](LICENSE)). 서드파티 고지는 [`NOTICE.md`](NOTICE.md)를 참고하세요.
