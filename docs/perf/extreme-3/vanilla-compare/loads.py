#!/usr/bin/env python3
"""Steady and one-off loads: how long one tick takes flat out, and the processor time at 20 TPS.

    python3 loads.py OUT.csv [--loads ...] [--reps 5] [--kinds vanilla ferrite]

The same commands build the same scene on flat ground with one player standing above it. An item
in the scene counts its ticks, so both servers are timed by the same clock.
"""
import argparse
import csv
import re
import statistics
import time
from pathlib import Path

from lab import Lab

# Ticks that warm up and ticks of each of the five measured stretches: the same for both servers,
# so that the animals have wandered equally far.
TICKS = {"idle": (30000, 6000), "items": (1500, 300), "mobs": (2000, 300), "night_paths": (5000, 800),
         "hoppers": (8000, 1500), "redstone": (3000, 500)}


def grid(width, depth):
    return ((x, z) for x in range(width) for z in range(depth))


def scene(load):
    yield "fill -24 64 -24 87 64 87 minecraft:stone"
    yield "fill 30 71 30 34 71 34 minecraft:glass"
    for wall in ("-24 65 -24 87 67 -24", "-24 65 87 87 67 87", "-24 65 -24 -24 67 87", "87 65 -24 87 67 87"):
        yield f"fill {wall} minecraft:barrier"
    match load:
        case "items":
            for x, z in grid(64, 64):
                yield (f'summon item {x + 0.5} 65 {z + 0.5} {{Item:{{id:"minecraft:stone",count:1}},'
                       f'Age:-30000s,PickupDelay:30000s,Tags:[load]}}')
        case "mobs":
            for x, z in grid(32, 32):
                yield f"summon sheep {9.5 + x * 1.4:.2f} 65 {9.5 + z * 1.4:.2f} {{Tags:[load],PersistenceRequired:1b}}"
        case "night_paths":
            yield "time set midnight"
            for x in range(4, 64, 8):
                yield f"fill {x} 65 8 {x} 67 48 minecraft:stone"
                yield f"summon villager {x + 3} 65 28 {{Tags:[prey],PersistenceRequired:1b}}"
            yield "effect give @e[tag=prey] minecraft:resistance infinite 255"
            for x, z in grid(16, 16):
                yield f"summon zombie {x * 4 + 1.5} 65 {z * 4 + 1.5} {{Tags:[load],PersistenceRequired:1b}}"
        case "hoppers":
            for x in range(0, 64, 2):
                yield f"fill {x} 65 0 {x} 65 63 minecraft:hopper[facing=east]"
                yield f"fill {x + 1} 65 0 {x + 1} 65 63 minecraft:hopper[facing=west]"
            for x, z in grid(64, 64):
                item = "dirt" if x % 2 else "cobblestone"
                yield f"item replace block {x} 65 {z} container.0 with minecraft:{item} 64"
        case "redstone":
            for x in range(0, 64, 2):
                for z in (0, 24):
                    yield f"fill {x} 65 {z + 2} {x} 65 {z + 16} minecraft:redstone_wire"
                    yield f"setblock {x} 65 {z + 17} minecraft:redstone_lamp"
                    # Two observers that watch each other never stop.
                    yield f"setblock {x} 65 {z + 1} minecraft:observer[facing=north]"
                    yield f"setblock {x} 65 {z} minecraft:observer[facing=south]"


RULES = ["gamerule minecraft:spawn_mobs false", "gamerule minecraft:advance_time false",
         "gamerule minecraft:advance_weather false", "gamerule minecraft:max_block_modifications 10000000",
         "gamerule minecraft:max_command_sequence_length 10000000", "gamerule minecraft:log_admin_commands false",
         "gamerule minecraft:spawn_wandering_traders false", "gamerule minecraft:spawn_phantoms false", "gamerule minecraft:max_entity_cramming 0"]

# One lit TNT each, because TNT blocks do not set each other off on Ferrite 4af1bc6e.
TNT = ["kill @e[type=item,tag=!clock]", *(f"fill 0 {y} 0 63 {y} 63 minecraft:stone" for y in range(60, 65)),
       *(f"summon tnt {x + 16.5} 65 {z + 16.5} {{fuse:{80 + (x * 37 + z * 91) % 60}s}}" for x, z in grid(32, 32))]
LAYERS = [f"fill 0 {y} 0 63 {y + 7} 63 minecraft:" for y in (65, 73)]  # Ferrite fills 32,768 at most.
FLUIDS = [*(layer + "air" for layer in LAYERS), *(
    command for x, z in grid(16, 16) for command in
    (f"setblock {x * 4} 75 {z * 4} minecraft:water", f"setblock {x * 4 + 2} 74 {z * 4 + 2} minecraft:lava"))]
FUNCTIONS = {"tnt": TNT, "fluids": FLUIDS, "count": ["say counted"]}


def number(text):
    found = re.findall(r"\d+", text)
    return int(found[-1]) if found else 0


def evidence(lab, load):
    """Something that shows that the load is really running."""
    if load == "items":
        return lab.run("execute if entity @e[tag=load]")
    if load in ("mobs", "night_paths"):
        ask = "execute as @e[tag=load] run data get entity @s Pos"
        before = re.findall(r"\[(-?[\d.]+)d, (-?[\d.]+)d, (-?[\d.]+)d\]", lab.run(ask))
        time.sleep(3)
        after = re.findall(r"\[(-?[\d.]+)d, (-?[\d.]+)d, (-?[\d.]+)d\]", lab.run(ask))
        return f"{len(after)} alive, {len(set(after) - set(before))} moved in 3 s"
    if load == "hoppers":
        ask = "data get block 20 65 20 Items"
        seen = set()
        for _ in range(40):
            seen.add(lab.run(ask))
            time.sleep(0.05)
        return f"{len(seen)} different contents: {sorted(seen)[0][-120:]}"
    if load == "redstone":
        lit = []
        for _ in range(40):
            lit.append(["passed" in lab.run(f"execute if block 20 65 {at}") for at in
                        ("17 redstone_lamp[lit=true]", "41 redstone_lamp[lit=true]", "2 redstone_wire[power=15]")])
            time.sleep(0.037)
        return "on in 40 looks: lamp {}, lamp {}, dust {}".format(*map(sum, zip(*lit)))
    return ""


def prepare(lab):
    for rule in RULES:
        lab.run(rule)
    lab.join()
    lab.run("tp Watcher 32 72 32")
    lab.run("forceload add -32 -32 95 95")
    end = time.monotonic() + 60
    for x, z in grid(8, 8):
        while "passed" not in lab.run(f"execute if loaded {x * 16 - 32} 65 {z * 16 - 32}"):
            if time.monotonic() > end:
                raise RuntimeError("the ground did not load")
            time.sleep(0.05)
    time.sleep(2)


def steady(kind, load, work):
    with Lab(kind, work, functions={"scene": list(scene(load))}) as lab:
        prepare(lab)
        lab.run("function lab:scene")
        lab.clock()
        time.sleep(3)
        proof = evidence(lab, load)
        lab.run("tick rate 10000")
        warm, stretch = TICKS[load]
        lab.stretch(warm)
        flat = [lab.stretch(stretch) for _ in range(5)]
        lab.run("tick rate 20")
        # The official server first makes up for ticks it thinks it owes.
        for _ in range(60):
            ticks, wall, _ = lab.window(2)
            if 19.3 < ticks / wall < 20.7:
                break
        ticks, wall, cpu = lab.window(12)
        proof += " | " + evidence(lab, load)
        return {"ms_per_tick": statistics.median(w * 1000 / t for t, w, _ in flat),
                "flat_cpu_ms_per_tick": statistics.median(c * 1000 / t for t, _, c in flat),
                "tps": ticks / wall, "cpu_percent_20tps": cpu / wall * 100,
                "rss_mib": lab.memory()}, proof


def once(kind, load, work):
    """TNT or fluids, again and again in one process; the first rounds only warm it up."""
    with Lab(kind, work, functions={"scene": list(scene(load)), **FUNCTIONS}) as lab:
        prepare(lab)
        lab.run("function lab:scene")
        lab.clock()
        walls, cpus, lasted, proof = [], [], [], ""
        rounds = {"vanilla": 14, "ferrite": 8}[kind]
        for _ in range(rounds):
            lab.run("tick rate 20")
            lab.run("tick freeze")
            lab.run(f"function lab:{load}")
            time.sleep(1)
            lab.rewind()
            lab.run("tick rate 10000")
            cpu, age, began = lab.cpu(), lab.age(), time.monotonic()
            lab.run("tick unfreeze")
            goal, pause = age + (200 if load == "tnt" else 300), 0.1
            while (now := lab.age()) < goal:
                if time.monotonic() > began + 240:
                    raise RuntimeError("too slow")
                time.sleep(pause)
                pause = 0.01
            walls.append((time.monotonic() - began) * 1000)
            cpus.append((lab.cpu() - cpu) * 1000)
            lasted.append(now - age)
            lab.run("tick rate 20")
            lab.run("tick freeze")
            time.sleep(0.3)
            if load == "tnt":
                left = lab.run("execute if entity @e[type=tnt]")
                hole = number(lab.run("fill 0 60 0 63 64 63 minecraft:glass replace minecraft:air"))
                drops = number(lab.run("execute if entity @e[type=item,tag=!clock]"))
                proof = f"tnt left: {left}; hole {hole}; drops {drops}"
            else:
                water = sum(number(lab.run(layer + "glass replace minecraft:water")) for layer in LAYERS)
                lava = sum(number(lab.run(layer + "glass replace minecraft:lava")) for layer in LAYERS)
                proof = f"water {water}, lava {lava}"
        return {"round_ms": statistics.median(walls[-6:]), "round_cpu_ms": statistics.median(cpus[-6:]),
                "first_round_ms": walls[0], "round_ticks": statistics.median(lasted[-6:])}, proof


LOADS = ["idle", "items", "mobs", "night_paths", "hoppers", "redstone", "tnt", "fluids"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--loads", nargs="+", default=LOADS, choices=LOADS)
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
            for load in args.loads:
                for kind in args.kinds if rep % 2 else args.kinds[::-1]:
                    began = time.monotonic()
                    try:
                        values, proof = (once if load in FUNCTIONS else steady)(kind, load, args.work)
                    except Exception as error:  # noqa: BLE001
                        print(rep, load, kind, "FAILED", repr(error), flush=True)
                        out.writerow([rep, load, kind, "failed", repr(error)[:200]])
                        continue
                    for name, value in values.items():
                        out.writerow([rep, load, kind, name, f"{value:.4f}"])
                    out.writerow([rep, load, kind, "evidence", proof])
                    stream.flush()
                    print(rep, load, kind, {k: round(v, 3) for k, v in values.items()}, proof,
                          f"{time.monotonic() - began:.0f}s", flush=True)


if __name__ == "__main__":
    main()
