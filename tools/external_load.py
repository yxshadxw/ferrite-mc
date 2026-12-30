"""Linux view-10 load probe. Run from the repository root after a release build."""
import argparse
from contextlib import nullcontext
import csv
import os
from pathlib import Path
import shutil
import socket
import statistics
import subprocess
import sys
import tempfile
import time
import urllib.request

import external_redstone_load

ROOT = Path.cwd()
METRICS_WINDOW_SECONDS = 10


def free_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def usage(process):
    proc = Path("/proc") / str(process.pid)
    ticks = (proc / "stat").read_text().split()
    peak = next(line for line in (proc / "status").read_text().splitlines()
                if line.startswith("VmHWM:"))
    return (int(ticks[13]) + int(ticks[14])) / os.sysconf("SC_CLK_TCK"), int(peak.split()[1])


def resident_kib(process):
    status = (Path("/proc") / str(process.pid) / "status").read_text().splitlines()
    return int(next(line for line in status if line.startswith("VmRSS:")).split()[1])


def write_stages(path, first, last):
    """Self time of each tick stage while the bots were active, in ms per wall second."""
    seconds = last[0] - first[0]
    rows = [(key.split('"')[1], (value - first[1].get(key, 0.0)) / seconds)
            for key, value in last[1].items()]
    with path.open("w") as output:
        writer = csv.writer(output)
        writer.writerow(["stage", "self_ms_per_s"])
        writer.writerows((name, round(value, 2)) for name, value in
                         sorted(rows, key=lambda row: -row[1]) if value >= 0.01)


def stop(process):
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=20)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()


def run(folder, n, scenario, seconds, settle, server_bin, bots_bin, extra_config="",
        bots_nice=0, hostile=0, profile=False):
    folder.mkdir(parents=True)
    port, metrics = free_port(), free_port()
    while metrics == port:
        metrics = free_port()
    env = dict(os.environ, FERRITE_VANILLA_ROOT=str(ROOT / "vanilla/26.3/generated"))
    for key in list(env):
        if key.startswith("BOTS_") and key != "BOTS_PACKETS":
            del env[key]
    env.update(BOTS_ADDR=f"127.0.0.1:{port}", BOTS_VIEW="10", BOTS_WALK_SECS=str(seconds), BOTS_SETTLE_SECS=str(settle))
    if scenario == "explore":
        env["BOTS_EXPLORE"] = "6"
    elif scenario == "spread":
        env["BOTS_SPREAD_RADIUS"] = "128"
    elif scenario == "combat":
        env["BOTS_COMBAT"] = "1"
    with tempfile.TemporaryDirectory() as scratch, (folder / "server.log").open("w") as log:
        work = Path(scratch)
        shutil.copyfile(ROOT / "eula.txt", work / "eula.txt")
        (work / "ferrite.toml").write_text(f"""bind-address = "127.0.0.1:{port}"
online-mode = false
enforce-secure-profile = false
view-distance = 10
max-players = {max(n, 2000)}
metrics-bind = "127.0.0.1:{metrics}"
{extra_config}
""")
        redstone = scenario == "redstone"
        combat = scenario == "combat"
        server = subprocess.Popen([server_bin, "--headless"], cwd=work, env=env,
                                  stdin=subprocess.PIPE if redstone or combat else None, text=True,
                                  stdout=log, stderr=subprocess.STDOUT)
        try:
            for _ in range(480):
                if server.poll() is not None:
                    raise RuntimeError("server exited")
                try:
                    socket.create_connection(("127.0.0.1", port), timeout=1).close()
                    break
                except OSError:
                    time.sleep(.5)
            else:
                raise TimeoutError("server startup")
            if redstone:
                external_redstone_load.prepare(server.stdin, folder / "server.log")
            stage_output = (folder / "profile-stages.csv").open("w", newline="") if profile else nullcontext()
            with ((folder / "bots.log").open("w") as client,
                  (folder / "samples.csv").open("w") as output,
                  (folder / "hostile.log").open("w") as attack_log,
                  stage_output as stage_stream):
                writer = csv.writer(output)
                writer.writerow(["s", "server_cpu_s", "server_peak_kib", "bot_cpu_s",
                                 "bot_peak_kib", "avg_10s_ms", "p99_10s_ms", "walking",
                                 "region_avg_10s_ms", "region_p99_10s_ms", "region_tps_5s",
                                 "server_rss_kib"])
                stage_writer = csv.writer(stage_stream) if stage_stream else None
                if stage_writer:
                    stage_writer.writerow(["s", "stage", "self_ms_total"])
                bots = subprocess.Popen(["nice", "-n", str(bots_nice), bots_bin, "--cli", str(n)], env=env, stdout=client,
                                        stderr=subprocess.STDOUT)
                start = time.monotonic()
                powered = False
                attack = None
                perf = None
                combat_started = False
                first_stages = last_stages = None
                try:
                    while bots.poll() is None:
                        elapsed = time.monotonic() - start
                        if elapsed > 320 + seconds:
                            raise TimeoutError("bot run")
                        try:
                            data = (*usage(server), *usage(bots))
                            resident = resident_kib(server)
                        except (OSError, StopIteration):
                            # Bots that are just ending have no memory left to report.
                            if server.poll() is not None:
                                raise
                            bots.wait(timeout=10)
                            break
                        try:
                            with urllib.request.urlopen(f"http://127.0.0.1:{metrics}/metrics", timeout=1) as response:
                                values = dict(line.rsplit(" ", 1) for line in response.read().decode().splitlines()
                                              if line and not line.startswith("#"))
                        except OSError:
                            values = {}
                        walking = "WALKING" in (folder / "bots.log").read_text(errors="replace")
                        if walking and profile and perf is None:
                            with (folder / "perf.log").open("w") as perf_log:
                                perf = subprocess.Popen([
                                    "perf", "record", "-F", "199", "-e", "cycles:u",
                                    "--switch-events", "--call-graph", "dwarf,4096",
                                    "-p", str(server.pid), "-o", folder / "perf.data",
                                    "--", "sleep", str(max(1, seconds - 2)),
                                ], stdout=perf_log, stderr=subprocess.STDOUT)
                        if hostile and walking and attack is None:
                            attack = subprocess.Popen(
                                ["nice", "-n", str(bots_nice), sys.executable,
                                 ROOT / "tools/hostile_load.py", str(port), "--clients",
                                 str(hostile), "--seconds", str(max(1, seconds - 15))],
                                stdout=attack_log, stderr=subprocess.STDOUT)
                        if combat and walking and not combat_started:
                            server.stdin.write("fill -4 249 -4 4 249 4 minecraft:stone\n")
                            server.stdin.write("tp @a 0.5 250 0.5 0 0\n")
                            server.stdin.flush()
                            combat_started = True
                        if redstone and walking:
                            powered = not powered
                            external_redstone_load.set_power(server.stdin, powered)
                        writer.writerow([round(elapsed, 2), *data,
                                         values.get('ferrite_mspt_10s{stat="avg"}'),
                                         values.get('ferrite_mspt_10s{stat="p99"}'),
                                         int(walking),
                                         values.get('ferrite_region_mspt_10s{stat="avg"}'),
                                         values.get('ferrite_region_mspt_10s{stat="p99"}'),
                                         values.get("ferrite_region_tps_5s"), resident])
                        stages = {key: float(value) for key, value in values.items()
                                  if key.startswith("ferrite_stage_self_ms_total")}
                        if walking and stages:
                            first_stages = first_stages or (elapsed, stages)
                            last_stages = (elapsed, stages)
                            if stage_writer:
                                stage_writer.writerows(
                                    (round(elapsed, 2), key.split('"')[1], value)
                                    for key, value in stages.items()
                                )
                        output.flush()
                        time.sleep(1)
                    if bots.returncode or f"DONE: bots={n}," not in (folder / "bots.log").read_text(errors="replace"):
                        raise RuntimeError("incomplete bot run")
                    if first_stages and last_stages[0] > first_stages[0]:
                        write_stages(folder / "stages.csv", first_stages, last_stages)
                    if perf and perf.wait(timeout=10):
                        raise RuntimeError("perf record failed")
                finally:
                    if perf:
                        stop(perf)
                    stop(bots)
                    if attack:
                        stop(attack)
        finally:
            stop(server)
            if server.stdin:
                server.stdin.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--loads", nargs="+", type=int, default=[100, 400, 800, 1200, 2000])
    parser.add_argument("--seconds", type=int, default=30)
    parser.add_argument("--scenario", choices=["group", "spread", "explore", "combat", "redstone"], default="group")
    parser.add_argument("--server", type=Path, default=ROOT / "target/release/ferrite-server")
    parser.add_argument("--bots", type=Path, default=ROOT / "target/release/ferrite-bench")
    parser.add_argument("--baseline-server", type=Path)
    parser.add_argument("--reps", type=int)
    parser.add_argument("--settle", type=int, default=10)
    parser.add_argument("--config", default="", help="extra ferrite.toml text")
    parser.add_argument("--bots-nice", type=int, default=0,
                        help="niceness of the bots, so that on one machine the server gets the "
                             "processor first, as if the players were elsewhere")
    parser.add_argument("--hostile", type=int, default=0,
                        help="that many clients of tools/hostile_load.py beside the bots")
    parser.add_argument("--profile", action="store_true",
                        help="record server cycles and thread switches in a separate diagnostic run")
    args = parser.parse_args()
    reps = args.reps if args.reps is not None else (5 if args.baseline_server else 1)
    if reps < 1 or args.seconds < 1 or args.settle < 0 or any(n < 1 for n in args.loads):
        parser.error("loads, seconds and repetitions must be positive, and settle must be nonnegative")
    if args.scenario == "combat" and min(args.loads) < 2:
        parser.error("combat needs at least two bots")
    if args.baseline_server and (args.seconds <= METRICS_WINDOW_SECONDS + 1):
        parser.error("comparisons need a full tick metrics window after all bots start")
    if args.baseline_server and reps < 5:
        parser.error("comparisons need at least five repetitions per server")
    if args.profile and args.baseline_server:
        parser.error("profiling perturbs timings and is for diagnostic runs only")
    failures = []
    for count in args.loads:
        measurements = {}
        for rep in range(1, reps + 1):
            variants = [("candidate", args.server)]
            if args.baseline_server:
                variants.insert(0, ("baseline", args.baseline_server))
                if rep % 2 == 0:
                    variants.reverse()
            for name, binary in variants:
                directory = args.output / f"{args.scenario}-{count}"
                if args.baseline_server or reps > 1:
                    directory /= f"{name}-{rep}"
                load = os.getloadavg()
                try:
                    run(directory, count, args.scenario, args.seconds, args.settle,
                        binary.resolve(), args.bots.resolve(), args.config, args.bots_nice,
                        args.hostile, args.profile)
                    with (directory / "samples.csv").open() as stream:
                        rows = list(csv.DictReader(stream))
                    walking = [row for row in rows if row["walking"] == "1"]
                    active = []
                    if walking:
                        first_full_window = float(walking[0]["s"]) + METRICS_WINDOW_SECONDS
                        active = [
                            row for row in walking
                            if float(row["s"]) >= first_full_window and row["p99_10s_ms"]
                        ]
                    if args.baseline_server and not active:
                        raise RuntimeError("no full tick metrics window with all bots active")
                    if active:
                        measurements.setdefault(name, []).append((
                            statistics.median(float(row["avg_10s_ms"]) for row in active),
                            max(float(row["p99_10s_ms"]) for row in active),
                            max(int(row["server_peak_kib"]) for row in rows),
                            (float(active[-1]["server_cpu_s"]) - float(active[0]["server_cpu_s"]))
                            / max(1e-9, float(active[-1]["s"]) - float(active[0]["s"])),
                            *((statistics.median(float(row["region_avg_10s_ms"]) for row in active),
                               max(float(row["region_p99_10s_ms"]) for row in active),
                               statistics.median(float(row["region_tps_5s"]) for row in active))
                              if all(row["region_tps_5s"] for row in active) else ()),
                        ))
                except (TimeoutError, RuntimeError, OSError) as error:
                    failures.append((count, name, rep, str(error)))
                finally:
                    if directory.is_dir():
                        with (directory / "load.csv").open("w", newline="") as stream:
                            writer = csv.writer(stream)
                            writer.writerow(["point", "load1", "load5", "load15"])
                            writer.writerow(["before", *load])
                            writer.writerow(["after", *os.getloadavg()])
        for name, trials in measurements.items():
            for metric, values in zip(("global avg_10s_ms", "global max p99_10s_ms", "peak KiB",
                                       "server cpu cores",
                                       "region avg_10s_ms", "region max p99_10s_ms", "region tps_5s"), zip(*trials)):
                print(f"{args.scenario} {count} {name} {metric}: "
                      f"n={len(values)} median={statistics.median(values):.2f} "
                      f"range={min(values):.2f}..{max(values):.2f}", flush=True)
    if failures:
        raise SystemExit(str(failures))
