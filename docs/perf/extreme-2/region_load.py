#!/usr/bin/env python3
"""Independent region loads built with in-game commands in a new local world."""

import argparse
import csv
from pathlib import Path
import re
import tempfile
import time
from urllib.request import urlopen

from storage import ROOT, Rcon, free_port, server, stop


def grid(width, depth, separation=1):
    for x in range(width):
        for z in range(depth):
            yield x * separation, z * separation


def setup(scenario):
    match scenario:
        case "mobs":
            for x, z in grid(46, 46, 2):
                yield f"summon minecraft:sheep {x + 0.5} 65 {z + 0.5}"
        case "items":
            for index, (x, z) in enumerate(grid(64, 64)):
                yield (
                    f'summon minecraft:item {x + 0.5} 66 {z + 0.5} '
                    f'{{Item:{{id:"minecraft:stone",count:1}},Age:0,PickupDelay:32767,'
                    f'Tags:["load-{index}"]}}'
                )
        case "hopper":
            yield "fill 0 65 0 63 65 63 minecraft:hopper[facing=down]"
            yield "fill 0 66 0 63 66 63 minecraft:barrel"
            for x, z in grid(64, 64):
                yield f"item replace block {x} 66 {z} container.0 with minecraft:cobblestone 64"
        case "redstone":
            for x in range(64):
                yield f"fill {x} 65 1 {x} 65 14 minecraft:redstone_wire"
                yield f"setblock {x} 65 15 minecraft:redstone_lamp"
        case "tnt":
            yield "fill 0 65 0 31 65 15 minecraft:tnt"
            yield "summon minecraft:tnt 15 65 7 {fuse:20}"
        case "fluids":
            for x, z in grid(16, 16, 4):
                yield f"setblock {x} 75 {z} minecraft:water"
                yield f"setblock {x + 2} 74 {z + 2} minecraft:lava"
        case "night_paths":
            yield "gamerule minecraft:advance_time false"
            yield "time set midnight"
            for x in range(4, 64, 8):
                yield f"fill {x} 65 0 {x} 67 40 minecraft:stone"
                yield f"summon minecraft:villager {x + 3} 65 20"
            for x, z in grid(32, 32, 2):
                yield f"summon minecraft:zombie {x + 0.5} 65 {z + 0.5}"


SCENARIOS = ["mobs", "items", "hopper", "redstone", "tnt", "fluids", "night_paths"]
STAGE = re.compile(r'ferrite_stage_self_ms_total\{stage="([^"]+)"\}')
REGION = re.compile(r'ferrite_region_mspt_10s\{stat="([^"]+)"\}')


def run(binary, scenario, duration, output):
    port = free_port()
    vanilla = ROOT / "vanilla/26.3/generated"
    with tempfile.TemporaryDirectory(dir=output.parent) as directory:
        directory = Path(directory)
        pack = directory / "world-data/datapacks/load"
        functions = pack / "data/benchmark/function"
        functions.mkdir(parents=True)
        (pack / "pack.mcmeta").write_text(
            '{"pack":{"description":"","min_format":[121,0],"max_format":[121,0]}}'
        )
        commands = list(setup(scenario))
        (functions / "setup.mcfunction").write_text("\n".join(commands) + "\n")
        config = f'metrics-bind="127.0.0.1:{port}"\ngenerator="superflat"\n'
        with server(binary, directory, vanilla, config) as (process, _, rcon):
            client = Rcon(rcon, "local-benchmark")
            with client.socket, output.open("w", newline="") as stream:
                writer = csv.writer(stream)
                writer.writerow(["seconds", "metric", "name", "value"])
                client.run("gamerule minecraft:spawn_mobs false")
                client.run("forceload add -16 -16 79 79")
                deadline = time.monotonic() + 60
                for x, z in grid(6, 6, 16):
                    while "passed" not in client.run(f"execute if loaded {x - 16} 65 {z - 16}"):
                        if time.monotonic() > deadline:
                            raise RuntimeError("forceload did not populate fixture")
                        time.sleep(0.05)
                client.run("tick freeze")
                client.run("fill 0 64 0 95 64 95 minecraft:stone")
                reply = client.run("function benchmark:setup")
                if "Running function benchmark:setup" not in reply:
                    raise RuntimeError(reply)
                client.run("tick unfreeze")
                start = time.monotonic()
                powered = False
                while (elapsed := time.monotonic() - start) < duration:
                    if scenario == "redstone":
                        powered = not powered
                        block = "redstone_block" if powered else "air"
                        client.run(f"fill 0 65 0 63 65 0 minecraft:{block}")
                    with urlopen(f"http://127.0.0.1:{port}/metrics", timeout=5) as response:
                        for line in response.read().decode().splitlines():
                            if line.startswith("#"):
                                continue
                            metric, value = line.rsplit(" ", 1)
                            if stage := STAGE.fullmatch(metric):
                                writer.writerow([elapsed, "stage_self_ms_total", stage[1], value])
                            elif region := REGION.fullmatch(metric):
                                writer.writerow([elapsed, "region_mspt_10s", region[1], value])
                    stream.flush()
                    time.sleep(1)
            stop(process)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=lambda s: Path(s).resolve())
    parser.add_argument("output", type=Path)
    parser.add_argument("--scenario", choices=SCENARIOS, nargs="+", default=SCENARIOS)
    parser.add_argument("--seconds", type=int, default=30)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    for scenario in args.scenario:
        print(scenario, flush=True)
        run(args.binary, scenario, args.seconds, args.output / f"{scenario}.csv")


if __name__ == "__main__":
    main()
