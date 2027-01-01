#!/usr/bin/env python3
"""Memory of a server that stopped making chunks (Linux).

usage: idle_rss.py OUT.csv REPS NAME=SERVER NAME=SERVER

Both servers make 2500 chunks in a new world, one after the other, and then wait through the same
idle time, autosaves included. Then each makes 256 chunks right next to the old ones and 256 more
next to those, again one server at a time and in turns.
"""

import csv
import os
from pathlib import Path
import statistics
import sys
import tempfile
import time

from world_load import PASSWORD, VANILLA, add_chunks, cpu, status
import storage
from servers import Rcon

CHUNKS, IDLE = 2500, 130
FIELDS = ["busy_rss", "idle_rss", "next_ms", "next_cpu_s", "then_ms", "then_cpu_s"]


def main():
    out, reps = Path(sys.argv[1]), int(sys.argv[2])
    servers = [(name, Path(path).resolve()) for name, path in (arg.split("=") for arg in sys.argv[3:])]
    rows = {name: [] for name, _ in servers}
    with out.open("w", newline="") as file:
        table = csv.writer(file, lineterminator="\n")
        table.writerow(["build", "run", *FIELDS])
        for rep in range(1, reps + 1):
            turn = servers if rep % 2 else servers[::-1]
            with tempfile.TemporaryDirectory(dir=os.environ.get("WORK")) as first, \
                    tempfile.TemporaryDirectory(dir=os.environ.get("WORK")) as second:
                works = [Path(first), Path(second)]
                with storage.server(turn[0][1], works[0], VANILLA) as a, \
                        storage.server(turn[1][1], works[1], VANILLA) as b:
                    results = []
                    for (proc, _, rcon), work in zip((a, b), works):
                        client = Rcon(rcon, PASSWORD)
                        with client.socket:
                            client.run(f"pregen from 0 0 {CHUNKS}")
                        while "chunk pregeneration finished" not in (work / "server.log").read_text():
                            time.sleep(0.2)
                        time.sleep(1)
                        results.append([status(proc, "VmRSS:")])
                    time.sleep(IDLE)
                    for (proc, _, rcon), row in zip((a, b), results):
                        row.append(status(proc, "VmRSS:"))
                    for (proc, _, rcon), row in zip((a, b), results):
                        for at in (800, 1056):
                            start, before = time.monotonic(), cpu(proc)
                            add_chunks(rcon, at, z0=256)
                            row += [(time.monotonic() - start) * 1e3, cpu(proc) - before]
                    for proc, _, _ in (a, b):
                        storage.stop(proc)
            for (name, _), row in zip(turn, results):
                rows[name].append(row)
                table.writerow([name, rep, *(f"{value:.2f}" for value in row)])
            file.flush()
    for i, field in enumerate(FIELDS):
        cells = []
        for name, _ in servers:
            values = [row[i] for row in rows[name]]
            cells.append(f"{name} {statistics.median(values):.1f} ({min(values):.1f}-{max(values):.1f})")
        print(f"{field:12}", " | ".join(cells))


if __name__ == "__main__":
    main()
