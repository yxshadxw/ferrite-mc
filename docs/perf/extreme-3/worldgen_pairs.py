#!/usr/bin/env python3
"""Takes turns with several builds of the `worldgen_1t` example (run in the repository root).

usage: worldgen_pairs.py OUT.csv REPS NAME=BINARY [NAME=BINARY ...]

Each run makes two adjoining 16x16 areas with a fresh generator. The printed ratios compare each
build with the first one of the same repetition: median (lowest-highest).
"""

import csv
import os
import re
import statistics
import subprocess
import sys

PLACES = [("overworld", 0, 1), ("overworld", 3000, 1), ("overworld", 700, 1), ("nether", 100, 1),
          ("overworld", 0, 4), ("overworld", -1500, 4)]


def run(binary, dimension, origin, threads):
    env = dict(os.environ, FERRITE_WIDTH="16", FERRITE_ORIGIN=str(origin), FERRITE_DIM=dimension)
    before = os.times()
    out = subprocess.run([binary, "256", "2", str(threads)], env=env, check=True, capture_output=True, text=True)
    after = os.times()
    first, second = map(float, re.findall(r"^([\d.]+) p50", out.stdout, re.M))
    return [first, second, after.children_user + after.children_system - before.children_user - before.children_system]


def main():
    path, reps = sys.argv[1], int(sys.argv[2])
    builds = [arg.split("=") for arg in sys.argv[3:]]
    rows = {}
    with open(path, "w", newline="") as file:
        table = csv.writer(file, lineterminator="\n")
        table.writerow(["build", "dimension", "origin", "threads", "run", "first_cps", "second_cps", "cpu_s", "load1"])
        for rep in range(reps):
            for place in PLACES:
                for name, binary in builds if rep % 2 == 0 else builds[::-1]:
                    load = os.getloadavg()[0]
                    row = run(binary, *place)
                    rows.setdefault((place, name), []).append(row)
                    table.writerow([name, *place, rep, *(f"{v:.2f}" for v in row), load])
                    file.flush()
    for place in PLACES:
        for i, field in enumerate(("first", "second", "cpu")):
            cells = []
            for name, _ in builds:
                values = [row[i] for row in rows[place, name]]
                ratios = [v / b[i] for v, b in zip(values, rows[place, builds[0][0]])]
                cells.append(f"{name} {statistics.median(values):.2f} x{statistics.median(ratios):.3f} "
                             f"({min(ratios):.3f}-{max(ratios):.3f})")
            print(*place, field, " | ".join(cells))


if __name__ == "__main__":
    main()
