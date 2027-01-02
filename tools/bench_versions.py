#!/usr/bin/env python3
"""Several builds of Ferrite in turns on one machine (Linux): one CSV row per run.

    python3 tools/bench_versions.py run OUT --reps 5 --parts matrix compare load \\
        --build 1.2.23=<folder> --build 1.3.1=<folder> --build new=<folder> [--only PATTERN]
    python3 tools/bench_versions.py table OUT

A folder holds `ferrite-server` and `ferrite-bench` of one version. Run it from the repository root,
with nothing else on the machine. OUT/runs.csv can be added to by later calls.

matrix   the 13 scenarios of the release reports; server and bots are one process (`ferrite-bench`)
compare  a server process with a new world, view 8, seed 0, and bots from the last build's
         `ferrite-bench`, as in tools/bench_compare_v1_3_0.sh
load     tools/external_load.py at view 10, the same bots at nice 15

`cpu_s` in `compare` and `load` is the processor time of the server alone over the same span of the
run, so it also holds what a version does outside of its measured tick.
"""
import argparse
import csv
import os
import re
import resource
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "docs/perf/extreme-2")]
import bench_metrics_v1_2_20 as reports  # noqa: E402
import external_load  # noqa: E402

VANILLA = ROOT / "vanilla/26.3/generated"
TICK = os.sysconf("SC_CLK_TCK")
FIELDS = ["time", "part", "scenario", "rep", "build", "metric", "value"]


def matrix(build, scenario, folder, bots):
    suffix, world, count, server_view, view, still, stagger, force, _ = scenario
    env = {key: value for key, value in os.environ.items() if not key.startswith("BOTS_")}
    env |= {"BOTS_WALK_SECS": "30", "BOTS_SEND_QUEUE_BYTES": "16777216", "BOTS_SERVER_VIEW": str(server_view),
            "BOTS_VIEW": str(view), "BOTS_STAGGER_MS": str(stagger), "FERRITE_VANILLA_ROOT": str(VANILLA),
            "BOTS_ONLY_FIXTURE" if world == "fixture" else "BOTS_ONLY_SUPERFLAT": "1"}
    if still:
        env["BOTS_STILL"] = "1"
    if force:
        env["BOTS_FORCELOAD"] = str(force)
    log = folder / "bench.log"
    with log.open("w") as out:
        out.write(f"=== {suffix} start now load={os.getloadavg()[0]:.2f} ===\n")
        out.flush()
        # The bots can end in a panic after the results are printed; the parser tells if any is missing.
        subprocess.run([build / "ferrite-bench", "--cli", str(count)], cwd=ROOT, env=env, stdout=out,
                       stderr=subprocess.STDOUT, timeout=600)
    reports.OUT = folder
    row = reports.parse_scenario(suffix, scenario[1:], log)
    if row["joined"] != count:
        raise RuntimeError(f"{row['joined']} of {count} joined")
    keep = {"avg_ms": "avgMspt", "p50_ms": "p50Mspt", "p99_ms": "p99Mspt", "join_p50_ms": "joinP50",
            "join_p99_ms": "joinP99", "peak_mib": "rssPeakMb", "cpu_percent": "cpuPct", "cpu_s": "cpuSeconds"}
    return {name: row[key] for name, key in keep.items()}


def spent(pid):
    part = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    return (int(part[11]) + int(part[12])) / TICK


def compare(build, scenario, folder, bots):
    count = scenario[1]
    port, metrics = external_load.free_port(), external_load.free_port()
    (folder / "ferrite.toml").write_text(
        f'bind-address = "127.0.0.1:{port}"\nonline-mode = false\nenforce-secure-profile = false\n'
        f'view-distance = 8\nmax-players = 500\nmetrics-bind = "127.0.0.1:{metrics}"\n')
    (folder / "server.properties").write_text("level-seed=0\n")
    shutil.copyfile(ROOT / "eula.txt", folder / "eula.txt")
    env = {key: value for key, value in os.environ.items() if not key.startswith("BOTS_")}
    env["FERRITE_VANILLA_ROOT"] = str(VANILLA)
    with (folder / "server.log").open("w") as log:
        began = time.monotonic()
        server = subprocess.Popen([build / "ferrite-server", "--headless"], cwd=folder, env=env, stdout=log,
                                  stderr=subprocess.STDOUT, stdin=subprocess.PIPE)
        try:
            while True:
                try:
                    external_load.socket.create_connection(("127.0.0.1", port), timeout=1).close()
                    break
                except OSError:
                    if server.poll() is not None or time.monotonic() - began > 120:
                        raise RuntimeError("the server did not start") from None
                    time.sleep(0.01)
            boot = time.monotonic() - began
            time.sleep(2)
            env |= {"BOTS_ADDR": f"127.0.0.1:{port}", "BOTS_VIEW": "8", "BOTS_STAGGER_MS": "5",
                    "BOTS_WALK_SECS": "30", "BOTS_SETTLE_SECS": "10"}
            before, start = spent(server.pid), time.monotonic()
            with (folder / "bots.log").open("w") as out:
                client = subprocess.Popen([bots, "--cli", str(count)], env=env, stdout=out, stderr=subprocess.STDOUT)
                seen = []
                while client.poll() is None:
                    try:
                        with urllib.request.urlopen(f"http://127.0.0.1:{metrics}/metrics", timeout=1) as answer:
                            values = dict(line.rsplit(" ", 1) for line in answer.read().decode().splitlines()
                                          if line and not line.startswith("#"))
                        seen.append([float(values.get(f'ferrite_{kind}{{stat="{stat}"}}', "nan"))
                                     for kind in ("mspt_10s", "region_mspt_10s") for stat in ("avg", "p99")])
                    except OSError:
                        pass
                    time.sleep(1)
            wall, cpu = time.monotonic() - start, spent(server.pid) - before
            peak = external_load.usage(server)[1] / 1024
            text = (folder / "bots.log").read_text(errors="replace")
            join = re.search(r"external bot join time: n=(\d+), p50=([\d.]+) ms, p90=[\d.]+ ms, p99=([\d.]+) ms", text)
            if "DONE:" not in text or int(join[1]) != count:
                raise RuntimeError("incomplete bot run: " + text[-300:])
            row = {"boot_s": boot, "join_p50_ms": float(join[2]), "join_p99_ms": float(join[3]), "peak_mib": peak,
                   "cpu_cores": cpu / wall, "cpu_s": cpu, "global_p99_worst_ms": max(one[1] for one in seen)}
            regions = [one for one in seen if one[2] == one[2]]
            if regions:  # 1.2.23 does not report them.
                row |= {"region_avg_worst_ms": max(one[2] for one in regions),
                        "region_p99_worst_ms": max(one[3] for one in regions)}
            return row
        finally:
            external_load.stop(server)
            server.stdin.close()


def load(build, scenario, folder, bots):
    name, kind, count = scenario
    external_load.ROOT = ROOT
    external_load.run(folder / "run", count, kind, 22, 4, build / "ferrite-server", bots, bots_nice=15)
    rows = list(csv.DictReader((folder / "run/samples.csv").open()))
    walking = [row for row in rows if row["walking"] == "1"]
    active = [row for row in walking if float(row["s"]) >= float(walking[0]["s"]) + 10 and row["p99_10s_ms"]]
    span = float(active[-1]["s"]) - float(active[0]["s"])
    column = lambda key: [float(row[key]) for row in active]
    found = {"global_avg_ms": statistics.median(column("avg_10s_ms")), "global_p99_ms": max(column("p99_10s_ms")),
             "peak_mib": max(int(row["server_peak_kib"]) for row in rows) / 1024,
             "cpu_cores": (float(active[-1]["server_cpu_s"]) - float(active[0]["server_cpu_s"])) / span,
             # Joining and the first seconds too.
             "cpu_s": float(rows[-1]["server_cpu_s"])}
    if all(row["region_tps_5s"] for row in active):
        found |= {"region_avg_ms": statistics.median(column("region_avg_10s_ms")),
                  "region_p99_ms": max(column("region_p99_10s_ms")), "region_tps": statistics.median(column("region_tps_5s"))}
    return found


PARTS = {
    "matrix": (matrix, [tuple(row) for row in reports.SCENARIOS]),
    "compare": (compare, [("view 8, 100 bots", 100), ("view 8, 400 bots", 400)]),
    "load": (load, [(f"{kind} {count}", kind, count) for kind, count in
                    (("group", 400), ("group", 800), ("group", 2000), ("spread", 800), ("spread", 2000),
                     ("combat", 800), ("combat", 2000))]),
}


def measure(options):
    hard = resource.getrlimit(resource.RLIMIT_NOFILE)[1]
    resource.setrlimit(resource.RLIMIT_NOFILE, (hard, hard))
    builds = [(name, Path(path).resolve()) for name, _, path in (one.partition("=") for one in options.build)]
    bots = builds[-1][1] / "ferrite-bench"
    options.output.mkdir(parents=True, exist_ok=True)
    path = options.output / "runs.csv"
    new = not path.exists()
    with path.open("a", newline="") as stream:
        out = csv.writer(stream, lineterminator="\n")
        if new:
            out.writerow(FIELDS)
        for rep in range(options.first, options.first + options.reps):
            # Each build comes first, in the middle and last equally often.
            turn = builds[rep % len(builds):] + builds[:rep % len(builds)]
            if rep // len(builds) % 2:
                turn.reverse()
            for part in options.parts:
                run, scenarios = PARTS[part]
                for scenario in scenarios:
                    if not re.search(options.only, scenario[0]):
                        continue
                    for name, folder in turn:
                        began = time.time()
                        for attempt in (1, 2):
                            with tempfile.TemporaryDirectory(dir=options.work) as scratch:
                                try:
                                    found = run(folder, scenario, Path(scratch), bots)
                                    break
                                except (Exception, SystemExit) as error:  # noqa: BLE001
                                    print("FAILED", part, scenario[0], rep, name, repr(error)[:400], flush=True)
                                    found = {"failed": attempt}
                                    out.writerow([int(began), part, scenario[0], rep, name, "failed", repr(error)[:200]])
                        if "failed" not in found:
                            for metric, value in found.items():
                                out.writerow([int(began), part, scenario[0], rep, name, metric, f"{value:.4f}"])
                        stream.flush()
                        print(part, scenario[0], rep, name, {k: round(v, 2) for k, v in found.items()},
                              f"{time.time() - began:.0f}s", flush=True)
                        time.sleep(1)


def table(options):
    found, builds = {}, []
    for row in csv.DictReader((options.output / "runs.csv").open()):
        if row["metric"] == "failed":
            continue
        if row["build"] not in builds:
            builds.append(row["build"])
        found.setdefault((row["part"], row["scenario"], row["metric"]), {}).setdefault(row["build"], []).append(float(row["value"]))
    builds.sort()
    for (part, scenario, metric), values in found.items():
        cells = [f"{name} {statistics.median(got):.2f} ({min(got):.2f}-{max(got):.2f}) n{len(got)}"
                 if (got := values.get(name)) else f"{name} -" for name in builds]
        first, last = values.get(builds[0]), values.get(builds[-1])
        verdict = ""
        if first and last and statistics.median(first):
            change = statistics.median(last) / statistics.median(first) - 1
            apart = min(last) > max(first) or max(last) < min(first)
            verdict = f"{change:+.0%}{'' if apart else ' (overlap)'}"
        print(f"{part:8}{scenario:18}{metric:20}" + " | ".join(cells) + "  " + verdict)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("what", choices=["run", "table"])
    parser.add_argument("output", type=Path)
    parser.add_argument("--build", action="append", default=[], metavar="NAME=FOLDER")
    parser.add_argument("--parts", nargs="+", choices=list(PARTS), default=list(PARTS))
    parser.add_argument("--only", default="", help="a pattern for the scenarios")
    parser.add_argument("--reps", type=int, default=3)
    parser.add_argument("--first", type=int, default=1, help="number of the first repetition")
    parser.add_argument("--work", default=None, help="folder for the worlds")
    options = parser.parse_args()
    measure(options) if options.what == "run" else table(options)


if __name__ == "__main__":
    main()
