#!/usr/bin/env bash
# Every measurement of the v1.3.0 report. Each part can be run again by itself.
#
# Usage: OLD=/path/to/v1.2.23/target/release WORK=/scratch JAVA_SERVERS=$HOME \
#          tools/bench_v1_3_0.sh [matrix] [compare] [java] [worldgen] [start] [load]
# OLD holds ferrite-server, ferrite-bench and examples/worldgen_bench of v1.2.23, built the same
# way. Run from the repository root of a release build, on a quiet machine.
set -eu
: "${OLD:?release build folder of v1.2.23}" "${WORK:?scratch directory}"
OUT=docs/perf/v1.3.0
NEW=target/release
export FERRITE_VANILLA_ROOT="$PWD/vanilla/26.3/generated"
ulimit -n 65535 || echo "open file limit stays $(ulimit -n)" >&2
mkdir -p "$OUT/raw/load" "$WORK"
[ $# -gt 0 ] || set -- matrix compare java worldgen start load

for part in "$@"; do
  echo "== $part $(date -u +%H:%M:%SZ) load $(cut -d' ' -f1-3 /proc/loadavg)"
  case "$part" in
    matrix) BASE_BIN="$OLD/ferrite-bench" tools/bench_matrix_v1_3_0.sh ;;
    compare)
      for rep in 1 2 3; do
        order="ferrite1223 ferrite"
        [ "$rep" = 2 ] && order="ferrite ferrite1223"
        BASE_SERVER="$OLD/ferrite-server" COMPARE_WORK="$WORK/compare" \
          tools/bench_compare_v1_3_0.sh "$OUT/raw/compare" "$order" "100 400" "-r$rep"
      done ;;
    java)
      COMPARE_WORK="$WORK/compare" \
        tools/bench_compare_v1_3_0.sh "$OUT/raw/compare" "paper folia purpur leaf" "100 400" -r1 ;;
    worldgen)
      for rep in 1 2; do
        "$OLD/examples/worldgen_bench" "$OUT/worldgen-1223-$rep.csv" >"$OUT/worldgen-1223-$rep.log"
        "$NEW/examples/worldgen_bench" "$OUT/worldgen-1300-$rep.csv" >"$OUT/worldgen-1300-$rep.log"
      done ;;
    start)
      python3 tools/bench_start.py "$OUT/start.csv" 10 "1.2.23=$OLD/ferrite-server" \
        "1.3.0=$NEW/ferrite-server" | tee "$OUT/start.txt" ;;
    load)
      # 1.2.23 does not report region ticks, so only its global tick, memory and CPU appear.
      [ -e eula.txt ] || { echo "external_load.py needs eula.txt here" >&2; exit 1; }
      python3 tools/external_load.py "$WORK/load-group" --scenario group --loads 800 2000 --seconds 22 \
        --settle 4 --reps 5 --bots-nice 15 --baseline-server "$OLD/ferrite-server" \
        --server "$NEW/ferrite-server" --bots "$NEW/ferrite-bench" | tee "$OUT/raw/load/summary.txt"
      for scenario in spread combat; do
        python3 tools/external_load.py "$WORK/load-$scenario" --scenario "$scenario" --loads 800 2000 \
          --seconds 22 --settle 4 --reps 5 --bots-nice 15 --server "$NEW/ferrite-server" \
          --bots "$NEW/ferrite-bench" | tee -a "$OUT/raw/load/summary.txt"
      done ;;
    *) echo "unknown part $part" >&2; exit 1 ;;
  esac
done
