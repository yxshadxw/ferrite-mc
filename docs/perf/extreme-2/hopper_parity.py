#!/usr/bin/env python3
"""Replay hopper circuits on two Ferrite builds at world seed zero."""

import argparse
import csv
from pathlib import Path
import sys
import tempfile

ROOT = next(path for path in Path(__file__).resolve().parents if (path / "AGENTS.md").is_file())
sys.path.insert(0, str(ROOT / "tools/mechanics_oracle"))
from arena import Arena
from cases import CASES
from oracle import KINDS, first_difference


CASE_NAMES = {
    "hopper line",
    "hopper line sideways",
    "hopper takes from above",
    "hopper is locked",
    "hopper clock",
    "hopper picks items up",
    "hopper sorter",
    "hopper into a furnace",
    "furnace into a hopper",
    "hopper into a composter",
    "hopper into a brewing stand",
    "item on a hopper line",
}


def record(server, cases, folder):
    place = Arena("ferrite", folder, server, shift=0)
    try:
        return place.run(cases)
    finally:
        place.stop()


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("baseline", type=lambda name: Path(name).resolve())
    cli.add_argument("candidate", type=lambda name: Path(name).resolve())
    cli.add_argument("csv", type=Path)
    args = cli.parse_args()

    cases = [case for case in CASES if case["name"] in CASE_NAMES]
    if len(cases) != len(CASE_NAMES):
        raise RuntimeError("the mechanics oracle test cases changed")
    with tempfile.TemporaryDirectory(prefix="hopper-parity-", dir=args.csv.parent) as temp:
        before = record(args.baseline, cases, Path(temp) / "baseline")
        after = record(args.candidate, cases, Path(temp) / "candidate")

    failures = []
    with args.csv.open("w", newline="") as out:
        writer = csv.writer(out, lineterminator="\n")
        writer.writerow(["case", "ticks", *[f"first_{kind}_difference" for kind in KINDS]])
        for case, expected, actual in zip(cases, before, after, strict=True):
            if len(actual) != len(expected) or len(actual) != case["ticks"] + 1:
                raise RuntimeError(f"incomplete trace for {case['name']}")
            first = [first_difference(expected, actual, kind) for kind in KINDS]
            writer.writerow([case["name"], len(expected), *first])
            if any(tick is not None for tick in first):
                failures.append((case["name"], dict(zip(KINDS, first))))
    if failures:
        raise SystemExit(str(failures))
    print(f"Both builds matched through {sum(map(len, before))} recorded ticks in {len(cases)} cases.")


if __name__ == "__main__":
    main()
