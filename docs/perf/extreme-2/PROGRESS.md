# Extreme 2 진행 기록

## 0. 기준 측정 진행 중

- 시작 커밋 `eeb2d47f95c68fc67757de027741b24a0b9d1a19`. 시작 시 PR 43은 열려 있었고 head가 이 커밋이었다. 별도 worktree에서 `codex/extreme-2`를 만들었다.
- 기존 EULA 동의 파일을 복사했다. 최초 빌드에서는 원래 worktree의 추출본에 `igniteOdds`가 없어 실패했다. PR 43 측정용 추출본을 읽도록 링크를 바꿨다. 추출본과 비교 서버는 수정하지 않았다.
- 12 논리 CPU Xeon Platinum 8358의 Linux에서 기본 release LTO로 빌드한다. PGO나 CPU 전용 플래그를 추가하지 않았다.
- 비교 시작 전에 동일 바이너리를 `target/extreme-2/baseline`에 보관한다. 1.2.23은 무작위 틱과 유체를 측정 구간 바깥에서 실행했다. 게임플레이는 가장 느린 리전의 `ferrite_region_mspt_10s`를 사용한다.
- 다음 실행은 2,000봇 모임·흩어짐·전투, 800봇 fixture 시야 10, 400봇 접속 폭주, 4개 원점 월드 생성, 441청크, 1만 미리 생성, 3만 기존 월드 cold 시작·종료다. 제품 코드 채택·기각은 아직 없다.

기준 입력은 시야 10의 실제 소켓 부하(2,000봇, 22초, 준비 4초, 봇 niceness 15), 기존 fixture 매트릭스 설정, 시드 0의 `.fworld`, `worldgen_1t`의 맞닿은 16×16 두 구역이다.

- 기준 실행 세션 `90130`은 빌드 잠금 해제 후 순서대로 진행한다. 종료 코드는 `target/extreme-2/baseline-run.log`, 성능 로그와 CSV는 `target/extreme-2/raw/`에 있다. 빌드 세션 `62301` 로그는 `/tmp/extreme-2-build.log`에 있다.
- Python 구문 검사와 Bash 구문 검사를 통과했다. 이전 PR 43 측정 바이너리로 TNT 부하와 25청크 미리 생성의 실행 경로를 확인했다. 그 출력은 기준 성능 표본에서 제외한다.
- `perf`의 cycles 및 switch-event 기록은 쓸 수 있다. 커널 tracepoint의 futex 이벤트는 일반 계정으로 읽을 수 없었다. CPU 표본, 기존 구간 계측, 스레드 전환 기록을 함께 읽고 대기 분류의 한계를 기록할 예정이다.

- 시작 커밋 release 빌드가 끝났다. `target/extreme-2/baseline/`에 바이너리 5개를 별도로 보관했고 [SHA-256](raw/baseline.sha256)을 남겼다.
- 새 월드, 시야 10, warm cache의 [441청크 수신 5회](raw/first-441.csv)는 중앙값 1,541.6ms, 범위 1,498.1–1,621.6ms였다. 목표는 1,000ms다.
- 세션 `82873`은 `90130` 이후 fixture 추가 표본, perf, 리전 부하, `tools/check.sh`를 실행한다. 빌드가 측정과 겹치지 않게 순서를 고정했다.
