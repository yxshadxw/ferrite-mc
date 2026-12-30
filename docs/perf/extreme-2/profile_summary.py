#!/usr/bin/env python3
"""Extract cycle samples, off-CPU intervals and nearby region scopes from an external-load trace."""

import argparse
import collections
import csv
from pathlib import Path
import re
import subprocess


def read_rows(path):
    with path.open(newline="") as source:
        return list(csv.DictReader(source))


def cycles(recording, output):
    report = subprocess.check_output(
        ["perf", "report", "-i", recording, "--stdio", "--no-children", "-n", "-g", "none",
         "--sort", "comm,symbol", "--field-separator", "|"], text=True,
    )
    with output.open("w", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(["self_cycles_pct", "estimated_latency_pct", "samples", "thread_name", "symbol"])
        for line in report.splitlines():
            if not line or line.startswith("#"):
                continue
            share, latency, samples, role, symbol = (part.strip() for part in line.split("|", 4))
            writer.writerow([share.removesuffix("%"), latency.removesuffix("%"), samples, role, symbol])


SWITCH = re.compile(r"(\S+)\s+(\d+)\s+([\d.]+): PERF_RECORD_SWITCH (IN|OUT)(.*)")


def offcpu(recording, output):
    pending = {}
    totals = collections.defaultdict(lambda: [0, 0.0, 0.0])
    with subprocess.Popen(["perf", "script", "-i", recording, "--show-switch-events", "-G"],
                          stdout=subprocess.PIPE, text=True) as process:
        for line in process.stdout:
            match = SWITCH.fullmatch(line.strip())
            if not match:
                continue
            role, tid, moment, direction, flags = match.groups()
            moment = float(moment)
            if direction == "OUT":
                pending[tid] = (moment, "preempt" in flags)
                continue
            if tid in pending:
                begin, preempted = pending.pop(tid)
                if begin <= moment:
                    totals[role][0] += 1
                    totals[role][1 if preempted else 2] += moment - begin
        if process.wait() != 0:
            raise RuntimeError("perf script failed")
    with output.open("w", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(["thread_name", "paired_switch_outs", "preempted_offcpu_s", "other_offcpu_s"])
        writer.writerows([role, n, f"{preempted:.3f}", f"{other:.3f}"]
                         for role, (n, preempted, other) in sorted(totals.items()))


def peak_window(folder, output):
    rows = [row for row in read_rows(folder / "samples.csv")
            if row["walking"] == "1" and row["region_p99_10s_ms"]]
    start = float(rows[0]["s"])
    peak = max((row for row in rows if float(row["s"]) >= start + 10),
               key=lambda row: float(row["region_p99_10s_ms"]))
    time = float(peak["s"])
    stages = collections.defaultdict(dict)
    for row in read_rows(folder / "profile-stages.csv"):
        stages[float(row["s"])][row["stage"]] = float(row["self_ms_total"])
    with output.open("w", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(["window_end_s", "rolling_region_p99_ms", "sample_begin_s",
                         "sample_end_s", "stage", "aggregate_self_ms"])
        for before, after in zip(stages, list(stages)[1:]):
            if not time - 10 < after <= time:
                continue
            for stage, counter in stages[after].items():
                if stage.startswith("region-tick"):
                    delta = counter - stages[before].get(stage, 0.0)
                    writer.writerow([time, peak["region_p99_10s_ms"], before, after, stage, round(delta, 3)])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("profile", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    for folder in sorted(args.profile.iterdir()):
        name = folder.name
        recording = folder / "perf.data"
        if not recording.is_file():
            continue
        cycles(recording, args.output / f"{name}-cycles.csv")
        offcpu(recording, args.output / f"{name}-offcpu.csv")
        peak_window(folder, args.output / f"{name}-peak-window.csv")


if __name__ == "__main__":
    main()
