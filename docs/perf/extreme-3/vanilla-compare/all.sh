#!/bin/sh
# Everything, one server at a time: all.sh OUT_DIR
set -eu
for rep in 1 2 3 4 5; do
  [ -n "${SKIP_FIRST_LOADS:-}" ] && [ "$rep" = 1 ] || python3 loads.py "$1/loads.csv" --reps 1 --first "$rep"
  python3 world.py "$1/world.csv" --reps 1 --first "$rep"
  python3 players.py "$1/players.csv" --reps 1 --first "$rep"
done
