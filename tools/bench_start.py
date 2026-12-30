#!/usr/bin/env python3
"""Time from starting the server process on a new world to the first player's chunks.

usage: bench_start.py OUT.csv RUNS NAME=SERVER_BIN [NAME=SERVER_BIN ...]
Run from the repository root. The servers take turns; the order is reversed every other run. One
warm-up start of each server, which is not recorded, fills the file cache. View distance 6
(169 chunks), seed 0, offline mode, this machine only.
"""

import csv
import os
import shutil
import socket
import statistics
import struct
import subprocess
import sys
import tempfile
import time

import join_under_load as probe

FIELDS = ["port_ms", "chunk1_ms", "chunk25_ms", "chunk169_ms", "peak_mib"]


def run(server):
    with tempfile.TemporaryDirectory() as world:
        with open(f"{world}/ferrite.toml", "w") as f:
            f.write(f'bind-address = "127.0.0.1:{probe.PORT}"\nonline-mode = false\n'
                    f"enforce-secure-profile = false\nview-distance = {probe.VIEW}\n")
        with open(f"{world}/server.properties", "w") as f:
            f.write("level-seed=0\n")
        shutil.copyfile("eula.txt", f"{world}/eula.txt")
        with open(f"{world}/server.log", "w") as log:
            start = time.monotonic()
            proc = subprocess.Popen([os.path.abspath(server), "--headless"], cwd=world, stdout=log, stderr=log)
            try:
                while True:
                    try:
                        socket.create_connection(("127.0.0.1", probe.PORT), timeout=1).close()
                        break
                    except OSError:
                        if proc.poll() is not None or time.monotonic() - start > 60:
                            raise SystemExit(open(f"{world}/server.log").read()[-2000:])
                        time.sleep(0.001)
                port = time.monotonic() - start
                client = probe.Client()
                probe.join(client)
                chunks, times = set(), []
                while len(chunks) < probe.WANT:
                    if time.monotonic() - start > 90:
                        raise SystemExit(f"only {len(chunks)} chunks")
                    got = client.frame(0.5)
                    if got is None:
                        continue
                    pid, body = got
                    if pid == 46 and body[:8] not in chunks:
                        chunks.add(body[:8])
                        times.append(time.monotonic() - start)
                    elif pid == 11:
                        client.send(11, struct.pack(">f", 64.0))
                    elif pid == 73:
                        teleport, i = probe.read_varint(body, 0)
                        client.send(0, probe.varint(teleport) + body[i : i + 24] + bytes(8))
                    elif pid == 45:
                        client.send(28, body)
                peak = next(int(line.split()[1]) for line in open(f"/proc/{proc.pid}/status")
                            if line.startswith("VmHWM:")) / 1024
                client.sock.close()
                return [round(x * 1e3, 1) for x in (port, times[0], times[24], times[-1])] + [round(peak, 1)]
            finally:
                proc.kill()
                proc.wait()


def main():
    out, runs = sys.argv[1], int(sys.argv[2])
    servers = [arg.split("=", 1) for arg in sys.argv[3:]]
    probe.VIEW = int(os.environ.get("BENCH_START_VIEW", probe.VIEW))
    probe.WANT = (2 * probe.VIEW + 1) ** 2
    fields = [*FIELDS[:3], f"chunk{probe.WANT}_ms", FIELDS[-1]]
    os.environ["FERRITE_VANILLA_ROOT"] = os.path.abspath("vanilla/26.3/generated")
    for _, server in servers:
        run(server)
    rows = []
    for rep in range(1, runs + 1):
        for name, server in servers if rep % 2 else servers[::-1]:
            before = os.getloadavg()
            rows.append([name, rep, *run(server), *before, *os.getloadavg()])
    with open(out, "w", newline="") as f:
        writer = csv.writer(f, lineterminator="\n")
        writer.writerow(["version", "run", *fields, "load1_before", "load5_before",
                         "load15_before", "load1_after", "load5_after", "load15_after"])
        writer.writerows(rows)
    for name, _ in servers:
        mine = [row[2:] for row in rows if row[0] == name]
        print(name, " ".join(f"{field}={statistics.median(col):.1f} ({min(col)}..{max(col)})"
                             for field, col in zip(fields, zip(*mine))))


if __name__ == "__main__":
    main()
