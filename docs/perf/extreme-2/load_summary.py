#!/usr/bin/env python3
"""Extract one row per run while retaining the original sample windows."""

import argparse
import csv
from pathlib import Path
import re
import statistics


def read(path):
    with path.open(newline="") as stream:
        return list(csv.DictReader(stream))


def external(directory):
    for samples in sorted(directory.glob("*/**/samples.csv")):
        folder = samples.parent
        load_path = folder / "load.csv"
        if not load_path.is_file():
            continue
        load = read(load_path)
        if len(load) != 2:
            continue
        rows = read(samples)
        text = (folder / "bots.log").read_text()
        done = re.search(r"^DONE: bots=(\d+),.*\(([\d.]+) KiB/s per bot\)", text, re.M)
        walking = [row for row in rows if row["walking"] == "1"]
        active = []
        if walking:
            begin = float(walking[0]["s"]) + 10
            active = [row for row in walking if float(row["s"]) >= begin and row["region_tps_5s"]]
        scenario = samples.relative_to(directory).parts[0]
        cpu = average = p99 = tps = ""
        if len(active) >= 2:
            average = statistics.median(float(row["region_avg_10s_ms"]) for row in active)
            p99 = max(float(row["region_p99_10s_ms"]) for row in active)
            tps = statistics.median(float(row["region_tps_5s"]) for row in active)
            cpu = (float(active[-1]["server_cpu_s"]) - float(active[0]["server_cpu_s"])) / (
                float(active[-1]["s"]) - float(active[0]["s"])
            )
        yield [scenario, folder.name, done[1] if done else "", average, p99, tps, cpu,
               max((int(row["server_peak_kib"]) for row in rows), default=0) / 1024,
               done[2] if done else "", *(row[key] for row in load for key in ("load1", "load5", "load15"))]


def matrix(directory):
    for path in sorted(directory.glob("**/*.log")):
        text = path.read_text()
        stats = re.search(r"^fixture: bots=(\d+), avg_mspt=([\d.]+),.*?p99_mspt=([\d.]+),", text, re.M)
        join = re.search(r"^fixture bot join time: .*?p99=([\d.]+) ms", text, re.M)
        complete = re.search(r"walked_to_deadline=(\d+)/\d+", text)
        start = re.search(r"^=== .* start (\S+) load=([\d. ]+) ===$", text, re.M)
        end = re.search(r"^# load after: ([\d. ]+)$", text, re.M)
        yield [str(path.relative_to(directory)), start[1] if start else "", complete[1] if complete else "",
               *(stats.groups() if stats else ("", "", "")), join[1] if join else "",
               *(start[2].split() if start else ("", "", "")), *(end[1].split() if end else ("", "", ""))]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("raw", type=Path, help="directory with external/ and matrix/ results")
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    loads = [f"load{n}_{label}" for label in ("before", "after") for n in (1, 5, 15)]
    with (args.output / "external.csv").open("w", newline="") as stream:
        writer = csv.writer(stream)
        writer.writerow(["scenario", "run", "completed_bots", "region_average_ms", "region_p99_ms",
                         "region_tps", "server_cores", "server_peak_mib", "received_kib_s_per_bot", *loads])
        writer.writerows(external(args.raw / "external"))
    with (args.output / "matrix.csv").open("w", newline="") as stream:
        writer = csv.writer(stream)
        writer.writerow(["run", "started_at", "completed_bots", "bots", "average_ms", "p99_ms", "join_p99_ms", *loads])
        writer.writerows(matrix(args.raw / "matrix"))


if __name__ == "__main__":
    main()
