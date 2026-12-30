# Extreme 2 성능 측정

시작 커밋은 PR 43의 `eeb2d47f95c68fc67757de027741b24a0b9d1a19`다. 12 논리 CPU Xeon Platinum 8358 Linux에서 기본 release LTO로 빌드했다. [진행 기록](PROGRESS.md) · [기준 바이너리 SHA-256](raw/baseline.sha256)

## 기준과 목표

중앙값과 괄호 안 최소–최대를 사용한다. 기준과 후보는 같은 머신에서 실행 순서를 AB/BA로 뒤집어 측정한다. 게임플레이 지표는 가장 느린 리전의 `ferrite_region_mspt_10s`다. 1.2.23은 무작위 틱과 유체 작업이 틱 계측 구간 바깥에 있었다.

| 부하 | 시작 실측 | 최종 실측 | 목표 |
|---|---:|---:|---:|
| 2,000봇 흩어짐, 리전 평균 / p99 | 45.19 (43.38–47.30) / 136.67 (105.99–148.70)ms | — | ≤27 / ≤50ms |
| 2,000봇 전투, 리전 평균 / p99 | 38.53 (36.97–40.45) / 344.83 (335.87–444.19)ms | — | ≤25 / ≤50ms |
| 800봇 fixture 시야 10, 평균 틱 | 11.121 (10.902–11.206)ms | — | ≤6ms |
| 400봇 1ms 접속 폭주, 접속 p99 | 24.200 (22.535–24.443)ms | — | ≤8ms |
| 2,000봇 모임, 서버 CPU | 1.62 (1.55–1.69)코어 | — | ≤1.1코어 |
| 2,000봇 모임 / 전투, 최대 RSS | 1,094.7 (1,045.7–1,118.6)MiB / 1,256.3 (1,242.3–1,287.5)MiB | — | ≤750 / ≤870MiB |
| 1만 청크 미리 생성, 최대 RSS | 716.1 (715.4–718.3)MiB | — | ≤550MiB |
| 오버월드 12스레드, x=0 / 3000 / −1500 / 700, 두 구역 합산 | 368.47 (357.07–375.47) / 350.19 (343.83–355.51) / 402.72 (387.87–406.18) / 460.76 (451.33–468.32)청크/초 | — | 각각 ≥500청크/초 |
| 새 월드, 첫 플레이어의 441청크 수신 | 1,541.6 (1,498.1–1,621.6)ms | — | ≤1,000ms |
| 3만 청크 월드, 파일 캐시가 비었을 때 상태 응답 | 1,416.0 (1,357.9–1,539.9)ms | — | ≤900ms |
| 3만 청크 월드, 256청크 추가 후 종료 | 564.7 (514.5–564.8)ms | — | ≤350ms |

[441청크 기준 원시 CSV](raw/first-441.csv). 포트가 열린 직후 접속하는 `tools/bench_start.py`에 시야 10을 적용했다. 기존 시작 시간 보고서는 상태 응답도 별도로 기록했다.

한국 시간 03:50~03:55(UTC 18:50~18:55)의 PR 43 측정 중첩을 사용자에게 확인했다. 이 구간과 겹친 전투 5회와 fixture 첫 3회는 기준에서 제외했다. 흩어짐 후반에도 외부 부하가 관측돼 [새 5회](raw/retest/external/spread-2000)로 기준을 대체했다. 실행 직전 1초 CPU idle은 93~97%였다. 초기 결과는 진단용으로 보존했다. 800봇은 [교체 3회와 중첩 이후 2회](raw/retest/matrix.csv)만 집계했다.

[2,000봇 초기 회차 CSV](raw/external.csv) · [흩어짐과 전투 재측정 CSV](raw/retest/external.csv). 모든 회차에서 봇 2,000개가 부하를 끝까지 실행했다. 중첩된 전투의 글로벌 틱 p99는 42.36ms, 가장 느린 리전은 326.34ms였다. 이 값은 목표 판정에서 제외한다. 리전 구간 계측의 전투 5회 중앙값은 플레이어 본체 246.1ms/s, 공격 처리 89.5ms/s다. 구간의 누적 시간은 개별 긴 틱의 원인을 분리하지 못한다.

[1만 청크 미리 생성](raw/pregen.csv)과 [3만 청크 시작·종료](raw/storage.csv)는 각 5회다. 3만 월드는 시드 0으로 미리 만들고 같은 저장본을 복사했다. 각 시작 전에 바이너리·월드 본문·블록 보고서의 파일 캐시 상주 합계가 0바이트임을 확인했다. 디렉터리와 시스템 라이브러리 캐시는 범위 밖이다. 종료는 저장본을 연 뒤 월드에 16×16 새 청크를 로드하고 콘솔 stop부터 프로세스 종료까지 기록했다.

## 검증과 한계

기준 측정을 완료했다. 채택한 제품 최적화는 아직 없다. 기존 로컬 바닐라 추출본은 필요한 `igniteOdds`가 없어 첫 빌드가 실패했고, 호환 추출본으로 기준판을 빌드했다. 시험 도구의 Python·Bash 구문 검사를 완료했다. 기준판 `tools/check.sh`는 711초에 통과했다. 워크스페이스 테스트 3,799건 통과, 16건 기본 제외다. 변경 전후 게임·패킷·저장 검증은 대기 중이다.

## 기준판 프로파일

비교 측정을 끝낸 바이너리로 별도 진단 회차를 열어 2,000봇 흩어짐과 전투를 기록했다. [CPU, off-CPU, 최고 p99 창 CSV](raw/profile-summary) · [프로파일 집계 도구](profile_summary.py)

- 전투에서 리전 스레드의 `OutboundSender::send`와 `ChunkObservers::index_remove`가 서버 전체 사용자 사이클 중 각각 5.09%와 2.74%였다. p99 479.74ms가 관측된 10초 창에서 가장 바쁜 1초 동안, 리전의 플레이어 구간 자체 시간이 합계 989.69ms였다. 이 구간은 한 틱이나 한 리전만을 나타내지 않는다.
- 흩어짐의 `Locator::sync_with`와 `run_tracking_chunk`는 사용자 사이클의 11.11%와 7.13%였다. 할당기 기호로 확인되는 자체 사이클은 흩어짐 약 3.31%, 전투 약 3.80%다. 인라인과 미해결 기호에 들어간 비용은 분리하지 못했다.
- 스레드 전환 쌍에서 선점된 리전 스레드의 off-CPU 합은 흩어짐 8.55초, 전투 2.92초였다. 나머지 off-CPU에는 유휴 대기, 락 대기, 깨우기 지연이 섞여 있다. 이 계정으로 futex 커널 tracepoint를 읽을 수 없어 락 대기 비중을 분리하지 못했다.
- 몹 2,116마리, 떨어진 아이템 4,096개, 호퍼 4,096개, 레드스톤, TNT 연쇄, 유체, 야간 경로 탐색의 기준 실행을 완료했다. 부하별로 새 월드를 만들고 초기 배치를 채운 뒤 측정했다. [리전 부하 CSV](raw/region) · [부하 재현 도구](region_load.py)

## 재현

저장소 루트에서 실행한다. `BASE`에는 위 SHA-256의 release 바이너리, `OUT`에는 새 출력 경로를 지정한다. EULA와 바닐라 추출본은 이미 준비한 로컬 파일을 사용한다. 공식 서버 JAR은 검증에만 필요하다.

```bash
export FERRITE_VANILLA_ROOT="$PWD/vanilla/26.3/generated"
export BOTS_FIXTURE_WORLD="$PWD/vanilla/26.3/fixture-world/world"
mkdir -p "$OUT"
ulimit -n 65535
for scenario in group spread combat; do
    python3 tools/external_load.py "$OUT/external" --scenario "$scenario" --loads 2000 \
        --seconds 22 --settle 4 --reps 5 --bots-nice 15 \
        --server "$BASE/ferrite-server" --bots "$BASE/ferrite-bench"
done
ONLY="fix800v10 storm" REPS=5 FIX800_REPS=5 BENCH_BIN="$BASE/ferrite-bench" \
    bash tools/bench_matrix_v1_2_20.sh "$OUT/matrix"
BENCH_START_VIEW=10 python3 tools/bench_start.py "$OUT/first-441.csv" 5 "baseline=$BASE/ferrite-server"
python3 docs/perf/worldgen-structure-choice/compare.py \
    "$BASE/worldgen_1t" "$BASE/worldgen_1t" "$OUT/worldgen.csv" 3
python3 docs/perf/extreme-2/storage.py "$OUT/storage" "$BASE/ferrite-server"
python3 docs/perf/extreme-2/region_load.py "$BASE/ferrite-server" "$OUT/region"
python3 docs/perf/extreme-2/load_summary.py "$OUT" "$OUT/summary"
```

두 빌드를 비교할 땐 external에 `--baseline-server`를 지정한다. 매트릭스는 `ONLY="fix800v10 storm" FIX800_REPS=1 REPS=5`와 기준 `BASE_BIN`, 후보 `BENCH_BIN`으로 `tools/bench_matrix_v1_3_0.sh`를 실행한다. 프로파일은 별도 회차의 `--profile`을 사용한다. 전체 검사 전에는 벤치마크 환경을 해제하고, worktree 밖의 기본 임시 디렉터리를 사용한다.
