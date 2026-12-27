#!/usr/bin/env bash
# Compare in canonical output order even when generation order is reversed.
# Optional arguments prefix the binary, e.g. qemu-x86_64 -cpu Nehalem.
# A compatibility loader can also be included in the prefix.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release -p ferrite-server --example worldgen_hash
binary="${CARGO_TARGET_DIR:-target}/release/examples/worldgen_hash"
for dimension in overworld nether end; do
    for threads in 1 12; do
        for order in forward reverse; do
            echo "$dimension $threads $order"
            "$@" "$binary" "$dimension" 8 "$threads" "$order" |
                diff -u "docs/perf/big-work/$dimension.txt" -
        done
    done
done
