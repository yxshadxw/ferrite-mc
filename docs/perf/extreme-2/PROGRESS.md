# Extreme 2 진행 기록

## 0. 기준 측정 진행 중

- 시작 커밋 `eeb2d47f95c68fc67757de027741b24a0b9d1a19`. 시작 시 PR 43은 열려 있었고 head가 이 커밋이었다. 별도 worktree에서 `codex/extreme-2`를 만들었다.
- 기존 EULA 동의 파일을 복사했다. 최초 빌드에서는 원래 worktree의 추출본에 `igniteOdds`가 없어 실패했다. PR 43 측정용 추출본을 읽도록 링크를 바꿨다. 추출본과 비교 서버는 수정하지 않았다.
- 12 논리 CPU Xeon Platinum 8358의 Linux에서 기본 release LTO로 빌드한다. PGO나 CPU 전용 플래그를 추가하지 않았다.
- 비교 시작 전에 동일 바이너리를 `target/extreme-2/baseline`에 보관한다. 1.2.23은 무작위 틱과 유체를 측정 구간 바깥에서 실행했다. 게임플레이는 가장 느린 리전의 `ferrite_region_mspt_10s`를 사용한다.
- 다음 실행은 2,000봇 모임·흩어짐·전투, 800봇 fixture 시야 10, 400봇 접속 폭주, 4개 원점 월드 생성, 441청크, 1만 미리 생성, 3만 기존 월드 cold 시작·종료다. 제품 코드 채택·기각은 아직 없다.
