#!/usr/bin/env python3
"""Run the same region fixture on two builds in alternating order."""

import argparse
import csv
from pathlib import Path
import os
import statistics

from region_load import SCENARIOS, run


def summarize(path, stage):
    with path.open(newline="") as source:
        rows = list(csv.DictReader(source))
    # The rolling tick window becomes complete after ten seconds.
    active = [row for row in rows if float(row["seconds"]) >= 10]
    average = [float(row["value"]) for row in active
               if row["metric"] == "region_mspt_10s" and row["name"] == "avg"]
    tail = [float(row["value"]) for row in active
            if row["metric"] == "region_mspt_10s" and row["name"] == "p99"]
    counters = [(float(row["seconds"]), float(row["value"])) for row in active
                if row["metric"] == "stage_self_ms_total" and row["name"] == stage]
    first, last = counters[0], counters[-1]
    return statistics.median(average), max(tail), (last[1] - first[1]) / (last[0] - first[0])


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("baseline", type=lambda path: Path(path).resolve())
    cli.add_argument("candidate", type=lambda path: Path(path).resolve())
    cli.add_argument("output", type=Path)
    cli.add_argument("--scenario", choices=SCENARIOS, required=True)
    cli.add_argument("--stage", required=True)
    cli.add_argument("--pairs", type=int, default=5)
    cli.add_argument("--seconds", type=int, default=30)
    args = cli.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    choices = [("baseline", args.baseline), ("candidate", args.candidate)]
    with (args.output / "summary.csv").open("w", newline="") as stream:
        writer = csv.writer(stream)
        writer.writerow(["round", "variant", "region_average_ms", "region_p99_ms", "scope_ms_per_s",
                         "load1_before", "load5_before", "load15_before",
                         "load1_after", "load5_after", "load15_after"])
        for rep in range(1, args.pairs + 1):
            for side, binary in choices if rep % 2 else choices[::-1]:
                print(f"{args.scenario} {rep} {side}", flush=True)
                path = args.output / f"{side}-{rep}.csv"
                before = os.getloadavg()
                run(binary, args.scenario, args.seconds, path)
                after = os.getloadavg()
                writer.writerow([rep, side, *summarize(path, args.stage), *before, *after])
                stream.flush()


if __name__ == "__main__":
    main()
