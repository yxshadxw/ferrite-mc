#!/usr/bin/env python3
"""Alternates two builds of the `worldgen_1t` example and writes every run as CSV.

usage: compare.py BEFORE AFTER OUT.csv [RUNS]

Each run generates two adjoining 16x16 areas with a fresh generator: the first one also pays for
the chunks around it, the second one is what an exploring player costs.
"""
import csv
import os
import re
import statistics
import sys

PLACES = [("overworld", origin, threads) for origin in (0, 3000, -1500, 700) for threads in (1, 4, 12)]
PLACES += [(dimension, 100, threads) for dimension in ("nether", "end") for threads in (1, 12)]


def run(binary, dimension, origin, threads):
    env = dict(os.environ, FERRITE_WIDTH="16", FERRITE_ORIGIN=str(origin), FERRITE_DIM=dimension)
    read, write = os.pipe()
    pid = os.fork()
    if pid == 0:
        os.dup2(write, 1)
        os.execve(binary, [binary, "256", "2", str(threads)], env)
    os.close(write)
    with os.fdopen(read) as out:
        text = out.read()
    _, status, usage = os.wait4(pid, 0)
    assert status == 0, text
    areas = re.findall(r"^([\d.]+) p50=[\d.]+ p99=([\d.]+)", text, re.M)
    (first, first_p99), (second, second_p99) = [tuple(map(float, area)) for area in areas]
    both = 2 / (1 / first + 1 / second)
    return [first, first_p99, second, second_p99, both, usage.ru_maxrss / 1024]


def main():
    before, after, path = sys.argv[1:4]
    runs = int(sys.argv[4]) if len(sys.argv) > 4 else 5
    names = ["first_cps", "first_p99_ms", "second_cps", "second_p99_ms", "both_cps", "peak_mb"]
    rows = {}
    with open(path, "w", newline="") as file:
        table = csv.writer(file, lineterminator="\n")
        table.writerow(["build", "dimension", "origin", "threads", "run", *names,
                        "load1_before", "load5_before", "load15_before",
                        "load1_after", "load5_after", "load15_after"])
        for index in range(runs):
            for place in PLACES:
                variants = (("before", before), ("after", after))
                for build, binary in variants if index % 2 == 0 else variants[::-1]:
                    load = os.getloadavg()
                    row = run(binary, *place)
                    rows.setdefault(place, {}).setdefault(build, []).append(row)
                    table.writerow([build, *place, index, *(f"{value:.2f}" for value in row),
                                    *load, *os.getloadavg()])
            file.flush()
    for place, builds in rows.items():
        print(*place)
        for i, name in enumerate(names):
            cells = []
            for build in ("before", "after"):
                values = [row[i] for row in builds[build]]
                cells.append(f"{statistics.median(values):.0f} ({min(values):.0f}-{max(values):.0f})")
            print(f"  {name:14} {cells[0]:>20} {cells[1]:>20}")


if __name__ == "__main__":
    main()
