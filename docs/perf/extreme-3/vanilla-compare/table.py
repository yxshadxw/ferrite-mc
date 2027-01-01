#!/usr/bin/env python3
"""The medians and ranges of both servers as a Markdown table: table.py RAW_DIR"""
import csv
import statistics
import sys
from collections import defaultdict
from pathlib import Path

values = defaultdict(list)
for path in sorted(Path(sys.argv[1]).glob("*.csv")):
    for row in csv.DictReader(path.open()):
        if row["metric"] not in ("evidence", "failed"):
            values[row["load"], row["metric"], row["kind"]].append(float(row["value"]))
        elif row["metric"] == "failed":
            print("FAILED", row, file=sys.stderr)


def cell(numbers):
    return f"{statistics.median(numbers):.3g} ({min(numbers):.3g}–{max(numbers):.3g}), n={len(numbers)}"


print("| load | metric | official | Ferrite | official / Ferrite | ranges |\n|---|---|---|---|---|---|")
for load, metric in dict.fromkeys(key[:2] for key in values):
    a, b = values.get((load, metric, "vanilla")), values.get((load, metric, "ferrite"))
    if a and b:
        ratio = statistics.median(a) / max(statistics.median(b), 1e-9)
        apart = max(b) < min(a) or max(a) < min(b)
        print(f"| {load} | {metric} | {cell(a)} | {cell(b)} | {ratio:.2f} | {'apart' if apart else 'overlap'} |")
    else:
        print(f"| {load} | {metric} | {cell(a) if a else ''} | {cell(b) if b else ''} | | |")
