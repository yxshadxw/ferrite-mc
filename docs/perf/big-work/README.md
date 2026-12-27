# big-work 검증 기록

시작점은 03d9bde2440691b0a81d0f874b327570b0462403이다. Linux x86_64, 12 CPU, Rust stable 1.100.0, Java 25 환경이다. ferrite-fetch가 기존 캐시를 사용해 stepSound가 누락되었고 tools/fetch_vanilla.py의 run_extractor로 로컬 jar에서 재추출했다.

## 데이터팩

FunctionStore가 읽던 리소스에 한해 폴더와 ZIP의 순서 및 비활성화 설정을 공유한다. ZIP당 65,536개 항목과 해제 후 256 MiB 제한이 있다. 121.0 형식 범위의 오버레이를 순서대로 읽는다. 잘못된 메타데이터나 압축 파일은 함수 저장소 교체를 막는다. 기존 로더가 개별 파일 오류를 무시하는 경우는 남아 있다.

filter, 전체 태그 및 전리품·조합법·발전 과제 로더 통합, 전체 데이터의 일괄 교체, 접속자 재동기화, 커스텀 레지스트리와 차원 생명주기 및 공식 서버 대조는 미완료다. 기존 로더별 캐시와 접속 시점 레지스트리를 함께 교체하는 경로가 필요하다.

## 생성 기준

각 txt는 시작점의 release worldgen_hash로 차원별 격자 8을 실행한 결과다. 1 및 12스레드의 출력이 모두 일치했다. 각 줄은 시드, 원점, 네트워크 섹션과 블록 엔티티 수의 FNV 해시다.

### 병합 전 CPU 표본

시작 바이너리로 `perf record -F 199 -e cycles:u -- worldgen_hash overworld 8 THREADS`를 실행했다. 모든 해시가 기준과 일치했다. 아래는 perf report의 자체 사이클 비율(%)이며 행은 서로 중복될 수 있다. 워크스페이스 테스트가 동시에 실행되어 처리량 비교에는 사용하지 않았다.

|기호|1|4|12|
|---|---:|---:|---:|
|ferrite_worldgen 포함|71.75|72.68|75.05|
|LegacyNetherNoise get_avx2|12.99|14.38|14.10|
|MaterialSystem build_surface|8.55|9.05|9.45|
|FloatPerlin get_8x_xz_avx2|8.47|8.13|6.72|
|DensityFunction compute_cached_peeled|7.90|8.27|8.57|
|alloc::alloc, malloc, free, alloc::raw_vec 포함|0.74|0.59|0.59|

할당 관련 기호 합계는 인라인된 할당과 메모리 접근 비용을 분리하지 못한다. 락 대기, 대역폭, 중복 생성 비율은 측정하지 못했다. 단일 병목을 확인하지 못해 생성 경로는 변경하지 않았다. 따라서 전후 교대 측정, p99와 메모리 개선 및 SIMD 없는 CPU 검증은 미완료다. `bash tools/check_worldgen_grid.sh`가 정순과 역순, 두 스레드 설정을 모두 비교한다.
