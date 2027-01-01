#!/usr/bin/env python3
"""Joins and many players, in normal terrain of seed 0 at view distance 10.

    python3 players.py OUT.csv [--runs group-100 spread-100 ...] [--reps 5]

The bots of `ferrite-bench` are a process of their own with a lower priority. A first wave of 60
bots warms the server up and generates the ground; the second wave is measured.
group: nearly still at the spawn. spread: walking inside a circle of 128 blocks.
"""
import argparse
import csv
import os
import re
import statistics
import subprocess
import time
from pathlib import Path
from urllib.request import urlopen

from lab import ROOT, Lab
from loads import RULES

BOTS = ROOT / "target/release/ferrite-bench"


def wave(lab, count, spread, seconds, settle, out, view=10):
    env = {k: v for k, v in os.environ.items() if not k.startswith("BOTS_")}
    env.update(BOTS_ADDR=f"127.0.0.1:{lab.port}", BOTS_VIEW=str(view), BOTS_WALK_SECS=str(seconds),
               BOTS_SETTLE_SECS=str(settle), BOTS_STAGGER_MS="10")
    if spread:
        env["BOTS_SPREAD_RADIUS"] = "128"
    return subprocess.Popen(["nice", "-n", "15", BOTS, "--cli", str(count)], env=env,
                            stdout=out, stderr=subprocess.STDOUT)


def metric(lab, name):
    with urlopen(f"http://127.0.0.1:{lab.metrics}/metrics", timeout=5) as response:
        for line in response.read().decode().splitlines():
            if line.startswith(name + " "):
                return float(line.rsplit(" ", 1)[1])
    return float("nan")


def gametime(lab):
    return int(re.search(r"\d+", lab.run("time query gametime"))[0])


def run(kind, name, work):
    scenario, count = name.split("-")
    count, spread = int(count), scenario == "spread"
    with Lab(kind, work, flat=False) as lab, open("/home/user/bots.log", "w+") as log:
        for rule in RULES:
            lab.run(rule)
        for seconds in (25, 15):
            if wave(lab, 60, True, seconds, 5, log).wait(timeout=200):
                raise RuntimeError("the first bots failed")
            time.sleep(3)
        log.seek(0)
        log.truncate()
        rss = lab.memory()
        cpu0, began = lab.cpu(), time.monotonic()
        bots = wave(lab, count, spread, 32, 10, log)
        while "WALKING" not in Path(log.name).read_text():
            if bots.poll() is not None or time.monotonic() > began + 200:
                raise RuntimeError("the bots did not all join")
            time.sleep(0.05)
        ready = time.monotonic() - began
        join_cpu = lab.cpu() - cpu0
        time.sleep(6)
        cpu, at, ticks = lab.cpu(), time.monotonic(), gametime(lab)
        mspts, tails = [], []
        for _ in range(4):
            time.sleep(5)
            if kind == "vanilla":
                answer = lab.run("tick query")
                found = re.search(r"per tick: ([\d.]+)", answer)
                mspts.append(float(found[1]))
                tails.append(float(re.search(r"P99: ([\d.]+)", answer)[1]))
            else:
                mspts.append(metric(lab, 'ferrite_region_mspt_10s{stat="avg"}'))
                tails.append(metric(lab, 'ferrite_region_mspt_10s{stat="p99"}'))
        wall = time.monotonic() - at
        values = {"tps": (gametime(lab) - ticks) / wall, "cpu_percent": (lab.cpu() - cpu) / wall * 100,
                  "mspt": statistics.median(mspts), "mspt_p99": max(tails)}
        if kind == "ferrite":
            values["region_tps"] = metric(lab, "ferrite_region_tps_5s")
            values["global_mspt"] = metric(lab, 'ferrite_mspt_10s{stat="avg"}')
        values.update(rss_before_mib=rss, rss_mib=lab.memory(), rss_peak_mib=lab.memory("VmHWM"))
        online = re.search(r"\d+", lab.run("list"))[0]
        if bots.wait(timeout=100):
            raise RuntimeError("the bots failed")
        text = Path(log.name).read_text()
        found = re.search(r"join time: n=\d+, p50=([\d.]+) ms, p90=[\d.]+ ms, p99=([\d.]+) ms", text)
        rate = re.search(r"throughput=([\d.]+)", text)
        values.update(join_p50_ms=float(found[1]), join_p99_ms=float(found[2]), all_ready_s=ready,
                      join_cpu_s=join_cpu, sent_mib_s=float(rate[1]))
        return values, f"{online} online; " + " ".join(re.findall(r"EXPLORE.*", text))[:300]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--runs", nargs="+", default=["group-100", "spread-100"])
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
            for name in args.runs:
                for kind in args.kinds if rep % 2 else args.kinds[::-1]:
                    try:
                        values, proof = run(kind, name, args.work)
                    except Exception as error:  # noqa: BLE001
                        print(rep, name, kind, "FAILED", repr(error), flush=True)
                        out.writerow([rep, name, kind, "failed", repr(error)[:200]])
                        continue
                    for key, value in values.items():
                        out.writerow([rep, name, kind, key, f"{value:.4f}"])
                    out.writerow([rep, name, kind, "evidence", proof])
                    stream.flush()
                    print(rep, name, kind, {k: round(v, 2) for k, v in values.items()}, proof, flush=True)


if __name__ == "__main__":
    main()
