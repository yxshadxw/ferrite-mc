#!/usr/bin/env python3
"""Trace the phases of a localhost 400-bot join burst with a separate bot process."""

import argparse
import csv
import os
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import tempfile
import time

ROOT = next(path for path in Path(__file__).resolve().parents if (path / "AGENTS.md").is_file())
sys.path.insert(0, str(ROOT / "tools"))
from external_load import free_port, usage


BOTS = 400
FIELDS = ["connect_us", "login_success_us", "config_finish_us",
          "config_ack_us", "play_login_us", "position_us", "first_chunk_us"]
PHASES = ["tcp_p99_ms", "login_p99_ms", "configuration_p99_ms", "config_ack_p99_ms",
          "config_ack_to_play_login_p99_ms", "play_login_to_position_p99_ms",
          "position_to_first_chunk_p99_ms"]


def wait_for_port(proc, port):
    deadline = time.monotonic() + 60
    while time.monotonic() < deadline:
        if proc.poll() is not None:
            raise RuntimeError(f"server exited with {proc.returncode}")
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=0.1):
                return
        except OSError:
            time.sleep(0.002)
    raise RuntimeError("play port did not open")


def bot_environment(port):
    env = {key: value for key, value in os.environ.items() if not key.startswith("BOTS_")}
    return dict(env, BOTS_ADDR=f"127.0.0.1:{port}", BOTS_VIEW="2",
                BOTS_STAGGER_MS="1", BOTS_SETTLE_SECS="4", BOTS_WALK_SECS="30")


def summarize(path):
    with path.open(newline="") as source:
        rows = list(csv.DictReader(source))
    if len(rows) != BOTS or len({row["bot"] for row in rows}) != BOTS:
        raise RuntimeError("incomplete bot join trace")
    if any(not row[field] for row in rows for field in FIELDS):
        raise RuntimeError("a bot did not record every join milestone")
    times = [tuple(int(row[field]) for field in FIELDS) for row in rows]
    phases = [tuple(end - start for start, end in zip((0, *row), row)) for row in times]
    rank = (BOTS - 1) * 99 // 100
    return [*[sorted(column)[rank] / 1000 for column in zip(*phases)],
            sorted(row[-2] for row in times)[rank] / 1000,
            sorted(row[-1] for row in times)[rank] / 1000]



def run(server, bots, fixture, output, warm):
    port = free_port()
    before = os.getloadavg()
    with tempfile.TemporaryDirectory(prefix="world-", dir=output) as temporary:
        work = Path(temporary)
        shutil.copytree(fixture, work / "world")
        shutil.copyfile(ROOT / "vanilla/eula.txt", work / "eula.txt")
        (work / "ferrite.toml").write_text(
            f'bind-address="127.0.0.1:{port}"\nonline-mode=false\n'
            f'enforce-secure-profile=false\nworld="world"\nstorage="anvil"\n'
            f'view-distance=2\nmax-players={BOTS}\n'
        )
        env = dict(os.environ, FERRITE_VANILLA_ROOT=str(ROOT / "vanilla/26.3/generated"))
        with (output / "server.log").open("w") as server_log:
            proc = subprocess.Popen([server, "--headless"], cwd=work, env=env,
                                    stdin=subprocess.PIPE, stdout=server_log,
                                    stderr=subprocess.STDOUT)
            try:
                wait_for_port(proc, port)
                client = bot_environment(port)
                if warm:
                    with (output / "warm.log").open("w") as log:
                        subprocess.run([bots, "--cli", "1"], env=dict(client, BOTS_CHUNKS="1"),
                                       stdout=log, stderr=subprocess.STDOUT, timeout=130, check=True)
                    time.sleep(0.25)
                cpu_before, _ = usage(proc)
                path = output / "joins.csv"
                with (output / "bots.log").open("w") as log:
                    subprocess.run([bots, "--cli", str(BOTS)],
                                   env=dict(client, BOTS_JOIN_CSV=str(path)),
                                   stdout=log, stderr=subprocess.STDOUT, timeout=360, check=True)
                cpu_after, peak = usage(proc)
                result = [*summarize(path), cpu_after - cpu_before, peak / 1024, *before, *os.getloadavg()]
            finally:
                if proc.poll() is None:
                    try:
                        proc.communicate(b"stop\n", timeout=90)
                    except subprocess.TimeoutExpired:
                        proc.kill()
                        proc.wait()
    return result


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("output", type=lambda name: Path(name).resolve())
    cli.add_argument("server", type=lambda name: Path(name).resolve())
    cli.add_argument("bots", type=lambda name: Path(name).resolve())
    cli.add_argument("--candidate", type=lambda name: Path(name).resolve())
    cli.add_argument("--pairs", type=int, default=5)
    cli.add_argument("--fixture", type=Path, default=ROOT / "vanilla/26.3/fixture-world/world")
    args = cli.parse_args()

    builds = [("baseline", args.server)]
    if args.candidate:
        builds.append(("candidate", args.candidate))
    args.output.mkdir(parents=True, exist_ok=True)
    with (args.output / "summary.csv").open("w", newline="") as fd:
        csvout = csv.writer(fd, lineterminator="\n")
        csvout.writerow(["variant", "run", "start", *PHASES, "join_p99_ms", "first_chunk_p99_ms",
                         "server_cpu_s", "server_peak_mib", "load1_before", "load5_before",
                         "load15_before", "load1_after", "load5_after", "load15_after"])
        for mode, warm in [("cold", False), ("warm", True)]:
            for rep in range(1, args.pairs + 1):
                for side, executable in builds if rep % 2 else builds[::-1]:
                    output = args.output / f"{mode}-{side}-{rep}"
                    output.mkdir()
                    print(mode, side, rep, flush=True)
                    row = run(executable, args.bots, args.fixture, output, warm)
                    csvout.writerow([side, rep, mode, *row])
                    fd.flush()


if __name__ == "__main__":
    main()
