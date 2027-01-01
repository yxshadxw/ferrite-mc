#!/usr/bin/env python3
"""World generation, saving, stopping, starting and memory, with normal terrain of seed 0.

    python3 world.py OUT.csv [--reps 5] [--parts world start]

World: squares of 16x16 chunks far from each other are force loaded until every chunk is there.
The first squares only warm the official server up. Saving is `save-all flush` after that, and
again after 64 commands changed a block in each of 1,024 chunks.
"""
import argparse
import csv
import shutil
import statistics
import time
from pathlib import Path

from lab import Lab
from loads import RULES

SIDE = 16
SQUARES = {"vanilla": 8, "ferrite": 8}  # Ferrite 4af1bc6e never finishes a tenth.
MEASURED = 5


def generate(lab, index):
    """Seconds (wall, CPU) until a new square of 256 chunks is loaded."""
    x0, z0 = 4096 + index * 1024, 4096
    cpu, began = lab.cpu(), time.monotonic()
    lab.run(f"forceload add {x0} {z0} {x0 + SIDE * 16 - 1} {z0 + SIDE * 16 - 1}")
    waiting = [(x0 + x * 16, z0 + z * 16) for x in range(SIDE) for z in range(SIDE)]
    while waiting:
        x, z = waiting[-1]
        if "passed" in lab.run(f"execute if loaded {x} 64 {z}"):
            waiting.pop()
        elif time.monotonic() > began + 180:
            raise RuntimeError(f"{len(waiting)} chunks are missing")
        else:
            time.sleep(0.005)
    return time.monotonic() - began, lab.cpu() - cpu


def size(folder):
    return sum(path.stat().st_size for path in Path(folder).rglob("*")
               if path.is_file() and not path.is_symlink()
               and not {"datapacks", "libraries", "versions", "logs"} & set(path.parts)) / 1048576


def world(kind, work):
    values = {}
    with Lab(kind, work, flat=False) as lab:
        for rule in RULES:
            lab.run(rule)
        time.sleep(5)
        values["rss_empty_mib"] = lab.memory()
        runs = [generate(lab, index) for index in range(SQUARES[kind])]
        values["first_square_s"] = runs[0][0]
        values["square_s"] = statistics.median(wall for wall, _ in runs[-MEASURED:])
        values["square_cpu_s"] = statistics.median(cpu for _, cpu in runs[-MEASURED:])
        values["rss_2048_chunks_mib"] = lab.memory()
        values["rss_peak_mib"] = lab.memory("VmHWM")
        cpu, began = lab.cpu(), time.monotonic()
        answer = lab.run("save-all flush")
        values["save_new_s"] = time.monotonic() - began
        values["save_new_cpu_s"] = lab.cpu() - cpu
        again = []
        for index in range(5):
            for square in range(4):
                for z in range(0, 256, 16):
                    lab.run(f"fill {4096 + square * 1024} {200 + index} {4096 + z} "
                            f"{4096 + square * 1024 + 255} {200 + index} {4096 + z} minecraft:stone")
            began = time.monotonic()
            lab.run("save-all flush")
            again.append(time.monotonic() - began)
        values["save_changed_s"] = statistics.median(again)
        values["world_mib"] = size(work)
        for square in range(4):
            lab.run(f"fill {4096 + square * 1024} 210 4096 {4096 + square * 1024 + 255} 210 4224 minecraft:stone")
        values["stop_s"] = lab.stop()
    return values, answer


def start(kind, work):
    """Starts with a new world, then again with the world it left."""
    values = {}
    with Lab(kind, work, flat=False) as lab:
        values["start_new_s"] = lab.start_s
        time.sleep(3)
        lab.stop()
    with Lab(kind, work, flat=False, keep=True) as lab:
        values["start_again_s"] = lab.start_s
        values["start_cpu_s"] = lab.cpu()
        time.sleep(30)
        cpu, began = lab.cpu(), time.monotonic()
        time.sleep(10)
        values["idle_cpu_percent"] = (lab.cpu() - cpu) / (time.monotonic() - began) * 100
        values["idle_rss_mib"] = lab.memory()
        lab.stop()
    return values, ""


PARTS = {"world": world, "start": start}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--parts", nargs="+", default=list(PARTS), choices=list(PARTS))
    parser.add_argument("--reps", type=int, default=5)
    parser.add_argument("--first", type=int, default=1)
    parser.add_argument("--kinds", nargs="+", default=["vanilla", "ferrite"])
    parser.add_argument("--work", type=Path, default=Path("/home/user/lab"))
    args = parser.parse_args()
    args.output.parent.mkdir(parents=True, exist_ok=True)
    new = not args.output.exists()
    with args.output.open("a", newline="") as stream:
        out = csv.writer(stream, lineterminator="\n")
        if new:
            out.writerow(["rep", "load", "kind", "metric", "value"])
        for rep in range(args.first, args.first + args.reps):
            for part in args.parts:
                for kind in args.kinds if rep % 2 else args.kinds[::-1]:
                    try:
                        values, proof = PARTS[part](kind, args.work)
                    except Exception as error:  # noqa: BLE001
                        print(rep, part, kind, "FAILED", repr(error), flush=True)
                        out.writerow([rep, part, kind, "failed", repr(error)[:200]])
                        continue
                    for name, value in values.items():
                        out.writerow([rep, part, kind, name, f"{value:.4f}"])
                    stream.flush()
                    print(rep, part, kind, {k: round(v, 3) for k, v in values.items()}, proof, flush=True)
    shutil.rmtree(args.work, ignore_errors=True)


if __name__ == "__main__":
    main()
