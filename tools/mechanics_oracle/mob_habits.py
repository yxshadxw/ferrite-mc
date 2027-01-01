#!/usr/bin/env python3
"""What mobs do of their own accord, on the official server and on builds of Ferrite.

    python3 tools/mechanics_oracle/mob_habits.py OUT.json --server main=<server> --server new=<server>

Every habit gets a walled pen of its own, many times over. What a mob decides is chance, so the
table compares the mean over the pens, with its standard error, between the servers.
"""
import argparse
import concurrent.futures
import json
import math
import re
import statistics
import tempfile
import time
from pathlib import Path

from arena import fields, value
from servers import ROOT, Server

SIDE, PITCH, FLOOR, INSIDE = 16, 20, 100, 15
ORIGIN = -SIDE // 2 * PITCH
KEEP = "PersistenceRequired:1b"
HAT = 'equipment:{head:{id:"minecraft:iron_helmet",count:1}}'
TOUGH = 'attributes:[{id:"minecraft:max_health",base:1024d}],Health:1024f'
GRASS = "fill ~ ~-1 ~ ~14 ~-1 ~14 grass_block"


def s(kind, x, z, data="", y=0):
    return f"summon {kind} ~{x} ~{y} ~{z} {{{KEEP}{',' + data if data else ''}}}"


def drop(x, z, name, count=1):
    return f'summon item ~{x} ~ ~{z} {{Item:{{id:"{name}",count:{count}}},Motion:[0d,0d,0d]}}'


# habit: (commands in the pen, what is measured)
HABITS = {
    "sheep wander and graze": ([GRASS] + [s("sheep", 3.5 + x * 7, 3.5 + z * 7) for x in range(2) for z in range(2)], ["moved sheep", "dirt"]),
    "husks find a way to a villager": (["fill ~7 ~ ~0 ~7 ~2 ~11 stone", s("villager", 2.5, 2.5, "NoAI:1b," + TOUGH)] + [s("husk", 12.5, 1.5 + z * 2) for z in range(3)], ["hurt villager", "moved husk", "near villager husk"]),
    "zombies burn": ([s("zombie", 3.5 + x * 4, 7.5) for x in range(3)], ["count zombie", "moved zombie"]),
    "cows breed": ([GRASS, s("cow", 4.5, 7.5, "InLove:600"), s("cow", 10.5, 7.5, "InLove:600")], ["count cow", "count experience_orb"]),
    "chickens lay": ([s("chicken", 3.5 + x * 4, 4.5 + z * 5, "EggLayTime:300") for x in range(3) for z in range(2)], ["count egg", "moved chicken"]),
    "villager gathers bread": ([s("villager", 7.5, 7.5)] + [drop(2.5 + x * 5, 2.5 + z * 5, "bread") for x in range(3) for z in range(3)], ["count bread", "moved villager", "carried villager"]),
    "villager takes a job": (["setblock ~7 ~ ~12 composter", s("villager", 7.5, 3.5)], ["farmer", "moved villager"]),
    "allay gathers stone": ([s("allay", 7.5, 7.5, 'equipment:{mainhand:{id:"minecraft:stone",count:1}}', 1)] + [drop(2.5 + x * 10, 2.5 + z * 10, "stone") for x in range(2) for z in range(2)], ["count stone", "moved allay", "carried allay"]),
    "husk picks up a sword": ([s("husk", 3.5, 7.5, "CanPickUpLoot:1b"), drop(10.5, 7.5, "iron_sword"), drop(10.5, 3.5, "iron_chestplate")], ["armed husk", "moved husk"]),
    "golem fights husks": ([s("iron_golem", 3.5, 7.5)] + [s("husk", 12.5, 3.5 + z * 3) for z in range(4)], ["count husk", "hurt iron_golem", "count rotten_flesh"]),
    "skeletons shoot a golem": ([s("iron_golem", 7.5, 7.5, TOUGH + ",NoAI:1b")] + [s("skeleton", 1.5, 2.5 + z * 9, 'equipment:{head:{id:"minecraft:iron_helmet",count:1},mainhand:{id:"minecraft:bow",count:1}}') for z in range(2)], ["hurt iron_golem", "moved skeleton", "count arrow"]),
    "wolf hunts sheep": ([GRASS, s("wolf", 2.5, 7.5)] + [s("sheep", 11.5, 3.5 + z * 4) for z in range(3)], ["count sheep", "moved wolf"]),
    "slime hops": ([s("slime", 7.5, 7.5, "Size:1")], ["moved slime"]),
    "cod swim": (["fill ~ ~ ~ ~14 ~4 ~14 water"] + [s("cod", 3.5 + x * 4, 7.5, "", 2) for x in range(3)], ["moved cod", "count cod"]),
    "rabbits and bats": ([GRASS, s("rabbit", 3.5, 7.5), s("rabbit", 11.5, 7.5), s("bat", 7.5, 7.5, "", 3)], ["moved rabbit", "moved bat"]),
    "pillager chases a villager": ([s("villager", 11.5, 7.5, TOUGH), s("pillager", 2.5, 7.5, 'equipment:{mainhand:{id:"minecraft:crossbow",count:1}}')], ["hurt villager", "moved villager", "moved pillager"]),
}
NAMES = list(HABITS)


def corner(pen):
    return ORIGIN + pen % SIDE * PITCH, FLOOR, ORIGIN + pen // SIDE * PITCH


def pen_of(x, z):
    column, row = int((x - ORIGIN + 1) // PITCH), int((z - ORIGIN + 1) // PITCH)
    return row * SIDE + column if 0 <= column < SIDE and 0 <= row < SIDE else None


def look(server):
    """{pen: [(kind, uuid, place, data)]}"""
    text = server.run("execute as @e[type=!player,tag=!clock] run data get entity @s")
    parts = re.split(r" has the following entity data: (?=\{)", text)
    found, name = {}, parts[0]
    for part in parts[1:]:
        body = value(part, 0)
        data = fields(body)
        place = [float(number.strip(" d")) for number in data["Pos"].strip("[]").split(",")]
        kind = name.strip().lower().replace(" ", "_")
        if "Item" in data and "Age" in data:
            kind = re.search(r'id: "minecraft:(\w+)"', data["Item"])[1]
        pen = pen_of(place[0], place[2])
        if pen is not None:
            found.setdefault(pen, []).append((kind, data["UUID"], place, data))
        name = part[len(body):]
    return found


def measure(kind, program, ticks, every):
    setup = []
    for pen in range(SIDE * SIDE):
        x, y, z = corner(pen)
        setup.append(f"fill {x - 1} {y - 2} {z - 1} {x + INSIDE} {y + 6} {z + INSIDE} barrier hollow")
        setup.append(f"fill {x} {y - 1} {z} {x + 14} {y - 1} {z + 14} stone")
        setup.append(f"fill {x} {y + 6} {z} {x + 14} {y + 6} {z + 14} air")
    fill = []
    for pen in range(SIDE * SIDE):
        x, y, z = corner(pen)
        for command in HABITS[NAMES[(pen + pen // SIDE) % len(NAMES)]][0]:
            fill.append(f"execute positioned {x} {y} {z} run {command}")
    with tempfile.TemporaryDirectory() as folder:
        server = Server(kind, Path(folder) / "server", program, {"setup": setup, "fill": fill})
        try:
            for rule in ("spawn_mobs false", "mob_griefing true", "max_entity_cramming 0"):
                server.run(f"gamerule minecraft:{rule}")
            server.run("time set 6000")
            server.run("tp Watcher 0 130 0")
            before = -1
            while server.watcher.chunks < 480 or server.watcher.chunks != before:
                before = server.watcher.chunks
                time.sleep(1)
            server.freeze()
            server.run("function oracle:setup")
            server.step(3)
            server.run("function oracle:fill")
            server.clock()
            server.step(2)
            seen = look(server)
            first, moved = seen, {}
            near = {}
            for _ in range(0, ticks, every):
                server.step(every)
                now = look(server)
                for pen, entities in now.items():
                    old = {uuid: place for _, uuid, place, _ in seen.get(pen, [])}
                    for name, uuid, place, _ in entities:
                        if uuid in old:
                            total = moved.setdefault(pen, {})
                            total[name] = total.get(name, 0) + math.dist(place, old[uuid])
                    husks = [place for name, _, place, _ in entities if name == "husk"]
                    prey = [place for name, _, place, _ in entities if name == "villager"]
                    if husks and prey:
                        near.setdefault(pen, []).append(min(math.dist(one, prey[0]) for one in husks))
                seen = now
            rows = {}
            for pen in range(SIDE * SIDE):
                habit = NAMES[(pen + pen // SIDE) % len(NAMES)]
                entities, start = seen.get(pen, []), first.get(pen, [])
                for metric in HABITS[habit][1]:
                    what, _, who = metric.partition(" ")
                    if what == "moved":
                        got = moved.get(pen, {}).get(who, 0)
                    elif what == "count":
                        got = sum(name == who for name, *_ in entities)
                    elif what == "hurt":
                        health = lambda group: sum(float(d["Health"].strip(" f")) for name, _, _, d in group if name == who)
                        got = health(start) - health(entities)
                    elif what == "near":
                        got = statistics.mean(near.get(pen, [0]))
                    elif what == "carried":
                        got = sum(int(n) for name, _, _, d in entities if name == who
                                  for n in re.findall(r"count: (\d+)", d.get("Inventory", "")))
                    elif what == "armed":
                        got = sum("iron_sword" in d.get("equipment", "") for name, _, _, d in entities if name == who)
                    elif what == "farmer":
                        got = sum("farmer" in d.get("VillagerData", "") for _, _, _, d in entities)
                    elif what == "dirt":
                        x, y, z = corner(pen)
                        answer = server.run(f"fill {x} {y - 1} {z} {x + 14} {y - 1} {z + 14} stone replace dirt")
                        got = int((re.findall(r"\d+", answer) or [0])[0]) if "Success" in answer else 0
                    rows.setdefault(f"{habit}: {metric}", []).append(got)
            return rows
        finally:
            server.stop()


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("output", type=Path)
    parser.add_argument("--server", action="append", default=[], metavar="NAME=PATH")
    parser.add_argument("--official", default=str(ROOT / "vanilla/26.3/server.jar"))
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--ticks", type=int, default=1200)
    parser.add_argument("--every", type=int, default=40)
    options = parser.parse_args()
    servers = [("official", "official", options.official)] + [
        (name, "ferrite", path) for name, _, path in (one.partition("=") for one in options.server)]
    found = {name: {} for name, _, _ in servers}
    for run in range(options.runs):
        with concurrent.futures.ProcessPoolExecutor(len(servers)) as pool:
            jobs = [(name, pool.submit(measure, kind, path, options.ticks, options.every)) for name, kind, path in servers]
            for name, job in jobs:
                for metric, values in job.result().items():
                    found[name].setdefault(metric, []).extend(values)
        print("run", run + 1, "done", flush=True)
    options.output.write_text(json.dumps(found))

    def mean(values):
        return statistics.mean(values), statistics.stdev(values) / math.sqrt(len(values))

    last = servers[-1][0]
    print(f"{'habit':52}" + "".join(f"{name:>18}" for name, _, _ in servers) + "   z against " + ", ".join(name for name, _, _ in servers[:-1]))
    for metric in found["official"]:
        cells = {name: mean(found[name][metric]) for name, _, _ in servers}
        scores = []
        for name, _, _ in servers[:-1]:
            spread = math.hypot(cells[name][1], cells[last][1])
            scores.append(f"{(cells[last][0] - cells[name][0]) / spread:+.1f}" if spread else
                          ("=" if cells[last][0] == cells[name][0] else "differs"))
        print(f"{metric:52}" + "".join(f"{cells[name][0]:>10.2f} ±{cells[name][1]:<6.2f}" for name, _, _ in servers) + "   " + "  ".join(scores))


if __name__ == "__main__":
    main()
