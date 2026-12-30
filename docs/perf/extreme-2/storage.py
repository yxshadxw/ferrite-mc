#!/usr/bin/env python3
"""Measure pregen RSS, cold start and dirty shutdown with an isolated Linux fixture."""

import argparse
import csv
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import tempfile
import time
from contextlib import contextmanager

ROOT = Path(__file__).resolve().parents[3]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools/mechanics_oracle")]
from external_load import free_port, usage
from join_under_load import read_varint, string, varint
from servers import Rcon


def frame(body):
    return varint(len(body)) + body


def ready(port, process):
    deadline = time.monotonic() + 60
    request = frame(b"\0" + varint(777) + string("localhost") + port.to_bytes(2, "big") + b"\1")
    while time.monotonic() < deadline and process.poll() is None:
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=0.1) as sock:
                sock.sendall(request + frame(b"\0"))
                with sock.makefile("rb") as stream:
                    length = bytearray()
                    while True:
                        byte = stream.read(1)
                        if not byte:
                            raise ConnectionError("status response closed")
                        length += byte
                        if not byte[0] & 128:
                            break
                    body = stream.read(read_varint(length, 0)[0])
                    packet, offset = read_varint(body, 0)
                    if packet != 0:
                        raise RuntimeError(f"unexpected status response {packet}")
                    _, offset = read_varint(body, offset)
                    json.loads(body[offset:])
                    return
        except OSError:
            time.sleep(0.001)
    raise RuntimeError("server did not answer status")


@contextmanager
def server(binary, work, vanilla, config=""):
    port = free_port()
    rcon = free_port()
    (work / "server.properties").write_text("level-seed=0\n")
    (work / "ferrite.toml").write_text(
        f'bind-address="127.0.0.1:{port}"\nonline-mode=false\nview-distance=10\n'
        f'rcon-bind="127.0.0.1:{rcon}"\nrcon-password="local-benchmark"\n{config}'
    )
    shutil.copyfile(ROOT / "eula.txt", work / "eula.txt")
    with (work / "server.log").open("w") as log:
        start = time.monotonic()
        proc = subprocess.Popen(
            [binary, "--headless"], cwd=work, stdin=subprocess.PIPE,
            stdout=log, stderr=subprocess.STDOUT,
            env=dict(os.environ, FERRITE_VANILLA_ROOT=str(vanilla)),
        )
        try:
            ready(port, proc)
            yield proc, (time.monotonic() - start) * 1000, rcon
        except Exception:
            print((work / "server.log").read_text()[-5000:], file=sys.stderr)
            raise
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait()


def stop(proc):
    start = time.monotonic()
    proc.communicate(b"stop\n", timeout=120)
    if proc.returncode != 0:
        raise RuntimeError(f"stop exited with {proc.returncode}")
    return (time.monotonic() - start) * 1000


def pregen(binary, work, vanilla, count, observe):
    with server(binary, work, vanilla) as (proc, _, port):
        before = os.getloadavg()
        start = time.monotonic()
        client = Rcon(port, "local-benchmark")
        with client.socket:
            reply = client.run(f"pregen from 100 100 {count}")
            if f": {count} chunks" not in reply:
                raise RuntimeError(reply)
        deadline = start + 600
        with (work / "server.log").open() as log:
            while True:
                for line in log:
                    if "chunk pregeneration finished" in line:
                        if f"generated={count}" not in line or f"total={count}" not in line:
                            raise RuntimeError(line)
                        break
                else:
                    if proc.poll() is not None or time.monotonic() > deadline:
                        raise RuntimeError("pregen did not finish")
                    time.sleep(0.2)
                    continue
                break
        elapsed = time.monotonic() - start
        time.sleep(observe)
        peak = usage(proc)[1] / 1024
        after = os.getloadavg()
        stop(proc)
    return [elapsed * 1000, peak, *before, *after]


def evict(paths):
    for path in paths:
        with path.open("rb") as stream:
            os.fsync(stream.fileno())
            os.posix_fadvise(stream.fileno(), 0, 0, os.POSIX_FADV_DONTNEED)


def cold_and_stop(binary, work, fixture, vanilla):
    for path in fixture.iterdir():
        if path.name not in ("server.log", "ferrite.toml", "eula.txt", "server.properties"):
            destination = work / path.name
            if path.is_dir():
                shutil.copytree(path, destination)
            else:
                shutil.copy2(path, destination)
    evict([binary, *[path for root in (work, vanilla) for path in root.rglob("*") if path.is_file()]])
    sentinels = [binary, work / "world.fworld", vanilla / "reports/blocks.json"]
    resident = subprocess.check_output(["fincore", "-bno", "RES", *sentinels], text=True)
    resident = sum(map(int, resident.split()))
    if resident:
        raise RuntimeError(f"cold-cache sentinels still have {resident} resident bytes")
    before = os.getloadavg()
    with server(binary, work, vanilla) as (proc, startup_ms, port):
        after_start = os.getloadavg()
        client = Rcon(port, "local-benchmark")
        with client.socket:
            # Add 16×16 new chunks outside the pregen and stop after they are loaded.
            client.run("forceload add 32000 32000 32255 32255")
            deadline = time.monotonic() + 120
            for x in range(32000, 32256, 16):
                for z in range(32000, 32256, 16):
                    while "passed" not in client.run(f"execute if loaded {x} 100 {z}"):
                        if time.monotonic() >= deadline:
                            raise RuntimeError("dirty fixture did not load")
                        time.sleep(0.05)
        before_stop = os.getloadavg()
        stop_ms = stop(proc)
    return [startup_ms, stop_ms, resident, *before, *after_start, *before_stop, *os.getloadavg()]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=lambda s: Path(s).resolve())
    parser.add_argument("baseline", type=lambda s: Path(s).resolve())
    parser.add_argument("--candidate", type=lambda s: Path(s).resolve())
    parser.add_argument("--reps", type=int, default=5)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    variants = [("baseline", args.baseline)]
    if args.candidate:
        variants.append(("candidate", args.candidate))
    def loads(name):
        return [f"load{n}_{name}" for n in (1, 5, 15)]

    with tempfile.TemporaryDirectory(dir=args.output) as scratch:
        scratch = Path(scratch)
        vanilla = scratch / "vanilla"
        shutil.copytree(ROOT / "vanilla/26.3/generated", vanilla)
        fixture = scratch / "fixture"
        fixture.mkdir()
        pregen(args.baseline, fixture, vanilla, 30000, 0)
        with ((args.output / "pregen.csv").open("w", newline="") as pregen_file,
              (args.output / "storage.csv").open("w", newline="") as storage_file):
            pregen_csv = csv.writer(pregen_file)
            storage_csv = csv.writer(storage_file)
            pregen_csv.writerow(["run", "build", "pregen_ms", "peak_mib", *loads("before"), *loads("after")])
            storage_csv.writerow(["run", "build", "status_ms", "stop_ms", "resident_bytes",
                                  *loads("before"), *loads("after_start"), *loads("before_stop"), *loads("after_stop")])
            for rep in range(1, args.reps + 1):
                for name, binary in variants if rep % 2 else variants[::-1]:
                    print(f"storage run {rep} {name}", flush=True)
                    with tempfile.TemporaryDirectory(dir=scratch) as work:
                        storage_csv.writerow([rep, name, *cold_and_stop(binary, Path(work), fixture, vanilla)])
                        storage_file.flush()
                    with tempfile.TemporaryDirectory(dir=scratch) as work:
                        pregen_csv.writerow([rep, name, *pregen(binary, Path(work), vanilla, 10000, 16)])
                        pregen_file.flush()


if __name__ == "__main__":
    main()
