#!/usr/bin/env python3
"""Existing world on a whole server: start, first view, memory in use and stop (Linux).

usage: world_load.py OUT.csv REPS CHUNKS BOTS_BIN NAME=SERVER[@fresh] [NAME=SERVER ...]

The first server makes the world, CHUNKS around the spawn. Each other server opens that world
once, adds a few chunks and closes it, so that it is measured on a blob it wrote itself; with
`@fresh` it is measured on the first server's blob. Servers take turns, in reverse order every
other repetition, once with a warm file cache and once with a cold one. Needs eula.txt in the
repository root. View distance 10, seed 0, this machine only.
"""

import csv
import math
import os
from pathlib import Path
import shutil
import statistics
import struct
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[3]
sys.path[:0] = [str(ROOT / "docs/perf/extreme-2"), str(ROOT / "tools"), str(ROOT / "tools/mechanics_oracle")]
import join_under_load as probe
import storage
from servers import Rcon

VANILLA = ROOT / "vanilla/26.3/generated"
PASSWORD = "local-benchmark"
FIELDS = ["status_ms", "status_rss", "chunk1_ms", "chunk25_ms", "chunk441_ms", "view_rss",
          "play_rss", "peak_mib", "play_cpu_s", "stop_ms", "stop_cpu_s"]


def status(proc, key):
    lines = (Path("/proc") / str(proc.pid) / "status").read_text().splitlines()
    return int(next(line for line in lines if line.startswith(key)).split()[1]) / 1024


def cpu(proc):
    ticks = (Path("/proc") / str(proc.pid) / "stat").read_text().rsplit(")", 1)[1].split()
    return (int(ticks[11]) + int(ticks[12])) / os.sysconf("SC_CLK_TCK")


def copy_world(source, work, cold):
    for path in source.iterdir():
        if path.name.startswith("world"):
            target = work / path.name
            shutil.copytree(path, target) if path.is_dir() else shutil.copy2(path, target)
    files = [path for path in work.rglob("*") if path.is_file()]
    if cold:
        storage.evict(files)
    else:
        for path in files:
            path.read_bytes()


def add_chunks(rcon, at, side=16, z0=None):
    """Generates `side` * `side` chunks that the world does not have, from block (at, z0 or at)."""
    client = Rcon(rcon, PASSWORD)
    with client.socket:
        z0 = at if z0 is None else z0
        size = side * 16 - 1
        client.run(f"forceload add {at} {z0} {at + size} {z0 + size}")
        deadline = time.monotonic() + 120
        for x in range(at, at + size, 16):
            for z in range(z0, z0 + size, 16):
                while "passed" not in client.run(f"execute if loaded {x} 100 {z}"):
                    if time.monotonic() > deadline:
                        raise RuntimeError("new chunks did not load")
                    time.sleep(0.02)


def first_view(port, start):
    probe.PORT, probe.VIEW = port, 10
    client = probe.Client()
    probe.join(client)
    chunks, times = set(), []
    while len(chunks) < 441:
        if time.monotonic() - start > 90:
            raise RuntimeError(f"only {len(chunks)} chunks")
        got = client.frame(0.5)
        if got is None:
            continue
        pid, body = got
        if pid == 46 and body[:8] not in chunks:
            chunks.add(body[:8])
            times.append((time.monotonic() - start) * 1e3)
        elif pid == 11:
            client.send(11, struct.pack(">f", 64.0))
        elif pid == 73:
            teleport, i = probe.read_varint(body, 0)
            client.send(0, probe.varint(teleport) + body[i : i + 24] + bytes(8))
        elif pid == 45:
            client.send(28, body)
    client.sock.close()
    return [times[0], times[24], times[-1]]


def play(proc, port, bots):
    """Median RSS and the CPU time of the last part of 20 bots exploring for 20 seconds."""
    env = {k: v for k, v in os.environ.items() if not k.startswith("BOTS_")}
    env.update(BOTS_ADDR=f"127.0.0.1:{port}", BOTS_VIEW="10", BOTS_WALK_SECS="20", BOTS_SETTLE_SECS="3",
               BOTS_EXPLORE="6", FERRITE_VANILLA_ROOT=str(VANILLA))
    before = cpu(proc)
    run = subprocess.Popen(["nice", "-n", "15", bots, "--cli", "20"], env=env, stdout=subprocess.PIPE,
                           stderr=subprocess.STDOUT, text=True)
    rss = []
    while run.poll() is None:
        rss.append(status(proc, "VmRSS:"))
        time.sleep(0.25)
    out = run.stdout.read()
    if run.returncode or "DONE: bots=20," not in out:
        raise RuntimeError(out[-2000:])
    return statistics.median(rss[len(rss) // 2 :]), cpu(proc) - before


def measure(binary, world, bots, cold):
    with tempfile.TemporaryDirectory(dir=world.parent) as work:
        work = Path(work)
        copy_world(world, work, cold)
        if cold:
            storage.evict([binary])
        with storage.server(binary, work, VANILLA) as (proc, started, rcon):
            at_status = status(proc, "VmRSS:")
            zero = time.monotonic() - started / 1e3
            port = int((work / "ferrite.toml").read_text().split('"')[1].rsplit(":", 1)[1])
            view = first_view(port, zero)
            time.sleep(1)
            at_view = status(proc, "VmRSS:")
            at_play, play_cpu = play(proc, port, bots)
            add_chunks(rcon, 64000)
            peak, before = status(proc, "VmHWM:"), cpu(proc)
            children = os.times()
            stopped = storage.stop(proc)
            after = os.times()
            total = after.children_user + after.children_system - children.children_user - children.children_system
            return [started, at_status, *view, at_view, at_play, peak, play_cpu, stopped, total - before]


def main():
    out, reps, chunks, bots = Path(sys.argv[1]), int(sys.argv[2]), int(sys.argv[3]), Path(sys.argv[4]).resolve()
    servers = []
    for arg in sys.argv[5:]:
        name, _, binary = arg.partition("=")
        binary, _, fresh = binary.partition("@")
        servers.append((name, Path(binary).resolve(), bool(fresh)))
    with tempfile.TemporaryDirectory(dir=os.environ.get("WORK")) as scratch, out.open("w", newline="") as file:
        scratch, table = Path(scratch), csv.writer(file, lineterminator="\n")
        table.writerow(["build", "cache", "run", *FIELDS, "load1"])
        worlds = {}
        for name, binary, fresh in servers:
            worlds[name] = world = scratch / name
            world.mkdir()
            if len(worlds) > 1:
                copy_world(scratch / servers[0][0], world, False)
                if fresh:
                    continue
                with storage.server(binary, world, VANILLA) as (proc, _, rcon):
                    add_chunks(rcon, 48000, 2)
                    storage.stop(proc)
                continue
            with storage.server(binary, world, VANILLA) as (proc, _, rcon):
                client = Rcon(rcon, PASSWORD)
                with client.socket:
                    corner = -math.isqrt(chunks) // 2
                    print(client.run(f"pregen from {corner} {corner} {chunks}"), flush=True)
                while "chunk pregeneration finished" not in (world / "server.log").read_text():
                    if proc.poll() is not None:
                        raise RuntimeError("the server ended")
                    time.sleep(0.5)
                storage.stop(proc)
        rows = {}
        for rep in range(1, reps + 1):
            for name, binary, _ in servers if rep % 2 else servers[::-1]:
                for cache in ("warm", "cold"):
                    load = os.getloadavg()[0]
                    row = measure(binary, worlds[name], bots, cache == "cold")
                    rows.setdefault((cache, name), []).append(row)
                    table.writerow([name, cache, rep, *(f"{value:.2f}" for value in row), load])
                    file.flush()
        for i, field in enumerate(FIELDS):
            for cache in ("warm", "cold"):
                cells = []
                for name, _, _ in servers:
                    values = [row[i] for row in rows[cache, name]]
                    cells.append(f"{name} {statistics.median(values):.1f} ({min(values):.1f}-{max(values):.1f})")
                print(f"{field:12} {cache}", " | ".join(cells))


if __name__ == "__main__":
    main()
