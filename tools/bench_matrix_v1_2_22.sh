#!/usr/bin/env bash
# The 13-scenario bot matrix for v1.2.22, alternating with a v1.2.21 ferrite-bench so that
# both see the same host conditions.
#
# Usage: BASE_BIN=/path/to/1.2.21/ferrite-bench tools/bench_matrix_v1_2_22.sh
# Run it from the repository root on a quiet host, after:
#   cargo build --release -p ferrite-bench --bin ferrite-bench
set -u
BASE_BIN="${BASE_BIN:?path to the v1.2.21 ferrite-bench}"
NEW_BIN="${BENCH_BIN:-target/release/ferrite-bench}"
RAW=docs/perf/v1.2.22/raw/full
REPS="${REPS:-2}"
for rep in $(seq 1 "$REPS"); do
  for side in base new; do
    if [ "$side" = base ]; then bin="$BASE_BIN" out="$RAW/reps-1221"; else bin="$NEW_BIN" out="$RAW/reps"; fi
    tmp="$(mktemp -d)"
    # The shared matrix script numbers repeats from 1, so give it one repeat and rename.
    BENCH_BIN="$bin" REPS=1 tools/bench_matrix_v1_2_20.sh "$tmp"
    mkdir -p "$out"
    for log in "$tmp"/*.log; do
      name="$(basename "$log")"
      name="${name%-r*}"
      cp "$log" "$out/$name-r$rep-$(ls "$out" | grep -c "^$name-r").log"
    done
  done
done
