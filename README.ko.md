<div align="center">

<img src="docs/assets/ferrite-hero.svg" width="100%" alt="Ferrite — Rust로 작성한 Minecraft Java 26.3 서버">

<p>
  <a href="https://github.com/yxshadxw/ferrite-mc/releases"><img src="https://img.shields.io/badge/release-v1.2.23-d9480f?style=flat-square" alt="v1.2.23"></a>
  <a href="https://www.rust-lang.org"><img src="https://img.shields.io/badge/Rust-Edition%202024-3f3f46?style=flat-square&logo=rust&logoColor=white" alt="Rust Edition 2024"></a>
  <a href="https://minecraft.net"><img src="https://img.shields.io/badge/Minecraft-26.3%20%C2%B7%20Proto%20777-3f3f46?style=flat-square" alt="Minecraft 26.3, 프로토콜 777"></a>
  <a href="#워크스페이스-28개-크레이트"><img src="https://img.shields.io/badge/workspace-28%20crates-3f3f46?style=flat-square" alt="28개 워크스페이스 크레이트"></a>
  <a href="crates/ferrite-server/ui"><img src="https://img.shields.io/badge/Windows-Tauri%202-3f3f46?style=flat-square" alt="Windows 데스크톱 앱"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0--or--later-3f3f46?style=flat-square" alt="GPL-3.0-or-later"></a>
</p>

<p>
  <a href="#한눈에-보기">한눈에 보기</a> ·
  <a href="#1222에서-달라진-점">달라진 점</a> ·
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

| 👥 800봇, view 10 | 🧵 400봇 최악 틱 p99 | 🚪 100봇 접속 p50 | 💾 400봇 최대 메모리 |
|:---:|:---:|:---:|:---:|
| 틱당 **8.74 ms** | **2.3 ms** | **2.8 ms** | **696 MiB** |
| 틱 예산은 50 ms | 1.2.21: 4.2 ms | Paper: 2,092 ms | Paper: 2,252 MiB |

**이럴 때 맞습니다:** 가볍고 빨리 켜지는 26.3 서버가 필요하고 NMS 플러그인이 없어도 될 때.
**아직 맞지 않습니다:** NMS 플러그인에 의존하거나, Linux GUI가 필요하거나, 모든 세부 동작이 바닐라와 같다는 보증이 필요할 때.

## 1.2.23에서 달라진 점

| 영역 | 변경 |
|---|---|
| 🚪 첫 접속 | 첫 플레이어가 들어올 때 스폰 주변 청크가 이미 준비되어 있음 |
| 🐧 바쁜 Linux 기계 | 청크 스레드가 보통 우선순위를 유지해, 다른 프로그램에 밀려 멈추지 않음 |
| 🌍 월드젠 | 같은 블록을 만들면서, 청크 스레드가 기다리지 않고 서로 도움 |

자세한 내용: [릴리즈 노트](docs/release-notes-v1.2.23.md).

### 1.2.22 → 1.2.23

| | 1.2.22 | 1.2.23 |
|---|---:|---:|
| 🚪 새 월드의 첫 플레이어가 첫 청크를 받는 시간, 시작 1초 뒤 | 360 ms | **55 ms** |
| 🚪 다른 프로그램이 모든 코어를 쓸 때 접속한 플레이어가 169청크를 다 받는 시간 (Linux) | 5.0초 | **2.1초** |
| 🚪 바쁜 프로그램이 3배일 때 | 12.8초 | **4.2초** |
| 🌍 새 오버월드 지형, 12스레드 (256청크) | 초당 252청크 | **초당 292청크** |
| 🔥 네더, 12스레드 | 초당 402청크 | **초당 486청크** |
| 🌌 엔드, 12스레드 | 초당 3,047청크 | **초당 3,679청크** |
| 👥 400봇 접속 p50 / p90 / p99 | 3.1 / 14 / 40 ms | 3.0 / 17 / 40 ms (p90은 조금 나빠짐) |

이제 서버가 켜질 때 스폰 주변 청크를 미리 준비합니다. 포트가 열리자마자 접속하면 첫 청크까지 여전히 약 0.5초 걸립니다. 한가한 기계에서 이미 로드된 월드에 접속하는 시간은 전과 같습니다. 이 페이지의 나머지 수치는 1.2.22로 측정했습니다. [데이터와 측정 방법](docs/perf/v1.2.23/README.md).

## 1.2.22에서 달라졌던 점

| 영역 | 변경 |
|---|---|
| ⏱️ 틱 멈춤 | 플레이어 파일을 전용 스레드에서 저장해, 여러 명이 한꺼번에 나가도 틱이 막히지 않음 |
| 🚪 접속 | 이미 만들어진 청크와 플레이어 주변 청크를 먼저 생성 |
| 🌍 월드젠 | 같은 블록을 만들면서 오버월드 초당 청크 수 약 19% 증가 |
| 💾 메모리 | 주변까지 생성이 끝난 청크의 임시 데이터를 바로 버림 |
| 🖥️ 앱 | 대시보드 라벨이 다시 제 카드에 표시됨 |

자세한 내용: [릴리즈 노트](docs/release-notes-v1.2.22.md).

### 1.2.21 → 1.2.22

두 버전을 같은 호스트에서 같은 봇 클라이언트로 측정했습니다. 8% 이내 차이는 측정 편차(noise)로 표시합니다.

<p align="center">
  <img src="docs/perf/v1.2.22/improvement.svg" alt="1.2.21 대비 1.2.22: 틱 멈춤, 접속 지연, 메모리, CPU, 월드 생성" width="100%">
</p>

**400봇 접속 p99**는 이 측정에서 161 → 207 ms로 늘었습니다(각 3회 중앙값). 같은 조건의 접속 p50은 12.6 → 5.6 ms로 줄었습니다. 늘어난 몫은 대부분 봇 쪽입니다. 1.2.22가 청크를 더 빨리 보내서, 봇이 압축을 푸느라 CPU를 다 쓰는 동안 다른 봇이 접속했습니다. 읽는 부분만 푸는 봇으로 재면 접속 p99는 1.2.21이 40 ms, 1.2.22가 48 ms입니다(짧은 측정 각 4회 중앙값, 범위는 겹칩니다).

## 장점과 단점

### ✅ 장점

| 강점 | 근거 | 이유 |
|---|---|---|
| 거의 바로 켜짐 | 1초 안에 접속 가능. Java 서버는 10–11초 | 네이티브 바이너리, JVM/JIT 워밍업 없음 |
| 빠른 접속 | 100봇 p50 2.8 ms, 다른 서버는 1,931 ms 이상 | 가벼운 접속 경로, 청크 패킷 공유 |
| 적은 메모리 | 100봇에서 510 MiB, 다른 서버는 1,595 MiB 이상 | JVM 힙 없음, 지연 로딩 테이블 |
| 병렬 틱 | 800봇에서 50 ms를 넘는 틱 없음 | Folia 방식 리전, 전역 틱 락 없음 |
| 플러그인 두 가지 경로 | 내장 JVM의 Paper/Spigot/Folia `.jar`, 또는 자동 변환한 네이티브 Rust | 핵심 Bukkit/Paper API 10개 클래스의 비-NMS 메서드 100% |
| 운영 기능 내장 | 윈도우 앱, `/profile` 플레임그래프, Prometheus, RCON, Velocity/Bungee | 바이너리 하나 |

### ❌ 단점

| 약점 | 내용 |
|---|---|
| 400봇 접속 p99 | 207 ms (1.2.21은 161 ms). 대부분 봇의 CPU 사용 때문, 위 설명 참고 |
| 새 지형 생성이 가장 느린 구간 | 오버월드 1스레드 초당 54청크, 12스레드 252청크 (4.7배) |
| NMS 플러그인 미지원 | 플러그인 호환은 일부이며 생태계 전체가 아님 |
| GUI는 윈도우 전용 | Linux는 `--headless`로 실행 |
| 클라이언트 확인은 수동 | 실제 26.3 클라이언트 화면 검증이 남아 있음 ([체크리스트](docs/manual-checklist.md)) |
| 비공식이며 초기 단계 | Mojang과 무관. 쓰기 전에 월드를 백업할 것 |

## 비교

### 같은 호스트에서 측정

서버를 별도 프로세스로 띄우고, 새 월드, view distance 8, seed 0, 같은 봇 클라이언트를 사용했습니다. Ferrite는 3회 중앙값, Java 서버는 `-Xms1G -Xmx4G`로 1회씩입니다.
접속은 p50 / p99 (ms), RSS는 MiB, CPU는 서버 프로세스 평균입니다.

| 서버 | 접속, 100 | RSS, 100 | CPU, 100 | 접속, 400 | RSS, 400 | CPU, 400 |
|---|---:|---:|---:|---:|---:|---:|
| **Ferrite 1.2.22** | **2.8 / 13** | 510 | 34% | **5.6 / 207** | 696 | 50% |
| Ferrite 1.2.21 | 2.7 / 17 | 516 | 37% | 12.6 / 161 | 688 | 54% |
| Paper 26.3 | 2,092 / 2,264 | 1,659 | 264% | 11,209 / 22,309 | 2,252 | 448% |
| Folia 26.3 | 5,412 / 9,704 | 1,595 | 229% | DNF | DNF | DNF |
| Purpur 26.3 | 2,120 / 2,311 | 1,619 | 266% | 11,486 / 20,308 | 2,448 | 456% |
| Leaf 26.3 | 1,931 / 2,417 | 1,616 | 265% | 11,085 / 19,654 | 2,936 | 423% |

<p align="center">
  <img src="docs/perf/v1.2.22/compare.svg" alt="100봇과 400봇에서 Ferrite와 Paper, Folia, Purpur, Leaf 비교" width="100%">
</p>

> [!WARNING]
> 튜닝한 A/B 테스트가 아닙니다. Java 서버의 서버 측 TPS/MSPT는 **측정하지 않았으므로** 틱 시간에서 앞선다고 주장하지 않습니다.
> "접속"은 첫 플레이 준비 패킷까지이며, Java 서버는 그 전에 청크를 더 많이 보냅니다. Folia는 400봇 접속을 끝내지 못했습니다(DNF).

### 기능

| | **Ferrite** | Paper | Folia | Purpur / Leaf |
|---|---|---|---|---|
| 언어 | Rust, GC 없음 | Java | Java | Java |
| 틱 | 병렬 리전 | 단일 메인 스레드 | 병렬 리전 | 단일 메인 스레드 |
| 월드 저장 | `.fworld` v4, Anvil | Anvil | Anvil | Anvil |
| Bukkit 플러그인 | 일부(비-NMS) | 전체 | Folia 대응만 | 전체(Paper 호환) |
| 바닐라 성숙도 | 재구현, 검증 중 | 성숙 | 성숙 | 성숙 |
| 관리 UI | 윈도우 앱 + 콘솔 | 콘솔 | 콘솔 | 콘솔 |

## 벤치마크

**환경:** 공유 12 vCPU Xeon 8358, RAM 62 GiB, release LTO 빌드, 2026-12-26.
전체 보고서: [v1.2.22](docs/perf/v1.2.22/README.md) · 원시 데이터: [metrics.json](docs/perf/v1.2.22/metrics.json) · 로그: `docs/perf/v1.2.22/raw/`.

### 13개 봇 시나리오 전체

2회 중앙값(800봇 view 10은 6회)입니다. 여기서는 서버와 봇이 한 프로세스라 RSS와 CPU에 봇이 포함됩니다.

| 시나리오 | 평균 ms | p99 ms | 최대 RSS MiB | CPU |
|---|---:|---:|---:|---:|
| 800봇, view 10 | 8.74 | 17.55 | 989 | 331% |
| 800봇, view 6 | 5.50 | 12.49 | 926 | 249% |
| 400봇, view 10 | 5.35 | 10.54 | 552 | 134% |
| 200봇, view 16 | 4.46 | 7.68 | 460 | 80% |
| 1,000봇, view 2 | 4.45 | 9.62 | 794 | 265% |
| 400봇, view 6 | 3.35 | 8.31 | 512 | 93% |
| 400봇, forceload | 3.30 | 8.19 | 515 | 93% |
| 800봇, 정지 | 3.25 | 5.33 | 686 | 94% |
| 400봇, 접속 폭주 | 1.83 | 4.73 | 380 | 65% |
| 400봇, view 2 | 1.71 | 4.03 | 370 | 60% |
| 400봇, 평지 | 0.80 | 1.89 | 266 | 46% |
| 100봇, view 2 | 0.76 | 1.92 | 180 | 14% |
| 100봇, 평지 | 0.28 | 0.58 | 139 | 10% |

<details>
<summary><b>차트: 틱 시간, 접속 지연, 메모리</b></summary>
<br>

<p align="center">
  <img src="docs/perf/v1.2.22/ticks.svg" alt="13개 시나리오의 평균·p99 틱 시간" width="100%">
</p>
<p align="center">
  <img src="docs/perf/v1.2.22/join.svg" alt="13개 시나리오의 접속 지연 p50·p99" width="100%">
</p>
<p align="center">
  <img src="docs/perf/v1.2.22/resources.svg" alt="13개 시나리오의 최대 메모리, 1.2.21과 1.2.22" width="100%">
</p>

</details>

### 월드젠

새 지형의 전체 생성(지형, 구조물, 장식) 속도이며 단위는 초당 청크입니다.

| 초당 청크 | 1스레드 | 4스레드 | 12스레드 |
|---|---:|---:|---:|
| 오버월드 | 36 | 99 | 171 |
| 네더 | 84 | 264 | 402 |
| 엔드 | 699 | 1,985 | 3,047 |

차원별 표는 128청크 기준입니다. 아래의 256청크 오버월드 스케일링은 이웃을 공유하는 청크가 많아 54 → 252입니다.

<p align="center">
  <img src="docs/perf/v1.2.22/worldgen.svg" alt="스레드 수와 차원별 월드 생성 속도, 1.2.21과 1.2.22" width="100%">
</p>

> [!IMPORTANT]
> 이전 보고서의 수치는 훨씬 높았습니다(1.2.20 오버월드 초당 1,072청크). `worldgen_bench`가 한 생성기로 같은 좌표를 반복해, 두 번째부터는 대부분 캐시를 읽었기 때문입니다.
> 이제 반복마다 빈 생성기로 시작합니다. 이 수치를 예전 보고서와 비교하지 마세요.

오버월드·네더·엔드의 `worldgen_hash` 출력(8×8청크, 12스레드)은 1.2.21과 1.2.22가 같습니다.

### 재현 방법

```sh
source tools/env.sh
export FERRITE_VANILLA_ROOT=$PWD/vanilla/26.3/generated
cargo build --release -p ferrite-server --bin ferrite-server -p ferrite-bench --bin ferrite-bench
cargo build --release -p ferrite-server --example worldgen_bench
BASE_BIN=/path/to/1.2.21/ferrite-bench tools/bench_matrix_v1_2_22.sh
BASE_SERVER=/path/to/1.2.21/ferrite-server COMPARE_WORK=/tmp/compare JAVA_SERVERS=$HOME \
  tools/bench_compare_v1_2_22.sh docs/perf/v1.2.22/raw/compare "ferrite1221 ferrite" "100 400" -r1
target/release/examples/worldgen_bench docs/perf/v1.2.22/worldgen-1222-1.csv
python3 tools/bench_report_v1_2_22.py && python3 tools/readme_art.py
NODE_PATH=/path/to/node_modules node tools/ui_screenshots.js   # app screenshots (needs Playwright)
```

이전 보고서: [v1.2.20](docs/perf/v1.2.20/README.md) · [v1.2.19](docs/perf/v1.2.19/README.md) · [v1.2.18](docs/perf/v1.2.18/README.md) · [v1.2.17](docs/perf/v1.2.17/README.md) · [v1.2.16](docs/perf/v1.2.16/README.md) · [v1.2.15](docs/perf/v1.2.15/README.md) · [v1.2.14](docs/perf/v1.2.14/README.md) · [v1.2.13](docs/perf/v1.2.13/README.md) · [v1.2.12](docs/perf/v1.2.12/README.md) · [v1.2.9](docs/perf/v1.2.9/README.md) · [v1.2.5](docs/perf/v1.2.5/README.md).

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

<sub>화면은 실제 [`crates/ferrite-server/ui`](crates/ferrite-server/ui) 프론트엔드를 헤드리스 브라우저에서 데모 데이터로 렌더링한 이미지입니다. ([`tools/ui_screenshots.js`](tools/ui_screenshots.js))</sub>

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
