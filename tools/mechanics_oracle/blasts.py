#!/usr/bin/env python3
"""Fireballs of any power and damage to end crystals, on the official server and on Ferrite.

    python3 tools/mechanics_oracle/blasts.py --ferrite <server>

Each row runs several times. `broken` is how many of the dirt blocks below are gone; it is chance, so
its range is shown, and so is that of the fires that burn there. `there` is whether the crystal is still there, `answer` what the command said.
"""
import argparse
import re
import tempfile
import time
from pathlib import Path

from servers import ROOT, Server

CRYSTAL = "@e[type=end_crystal,limit=1]"
FIREBALLS = {"none": "", "0": "ExplosionPower:0b,", "1": "ExplosionPower:1b,", "3": "ExplosionPower:3b,",
             "5": "ExplosionPower:5b,", "int 2": "ExplosionPower:2,", "-1": "ExplosionPower:-1b,"}
HITS = {
    "generic": f"damage {CRYSTAL} 1",
    "no amount": f"damage {CRYSTAL} 0",
    "mob attack by a cow": f"damage {CRYSTAL} 5 minecraft:mob_attack by @e[type=cow,limit=1]",
    "explosion": f"damage {CRYSTAL} 5 minecraft:explosion",
    "by a dragon": f"damage {CRYSTAL} 5 minecraft:mob_attack by @e[type=ender_dragon,limit=1]",
    "from a dragon": f"damage {CRYSTAL} 5 minecraft:mob_attack by @e[type=cow,limit=1] "
                     "from @e[type=ender_dragon,limit=1]",
    "invulnerable": f"damage {CRYSTAL} 5",
    "invulnerable, out of world": f"damage {CRYSTAL} 5 minecraft:out_of_world",
}
Y = 80


def clean(server):
    for command in ("kill @e[type=!player,tag=!clock]", "kill @e[type=!player,tag=!clock]",
                    f"fill 0 {Y - 9} 0 16 {Y - 1} 16 dirt", f"fill 0 {Y} 0 16 {Y + 6} 16 air"):
        server.run(command)
    server.step()
    server.step()


def broken(server):
    """The dirt blocks that are gone and the fires; `fill` counts what it replaces."""
    counts = []
    for floor, put, out in ((Y - 9, "air", "fire"), (Y - 9, "stone", "air")):
        found = re.search(r"(\d+)", server.run(f"fill 0 {floor} 0 16 {Y - 1} 16 {put} replace {out}"))
        counts.append(int(found[1]) if found else 0)
    return counts[1], counts[0]


def fireball(server, nbt):
    clean(server)
    server.run(f"summon fireball 8.5 {Y + 3} 8.5 {{{nbt}Motion:[0d,-1d,0d]}}")
    saved = server.run("data get entity @e[type=fireball,limit=1] ExplosionPower").rpartition(": ")[2]
    server.step(12)
    return *broken(server), saved, ""


def hit(server, name):
    clean(server)
    server.run(f"summon cow 8.5 {Y + 40} 8.5 {{NoAI:1b,NoGravity:1b}}")
    server.run(f"summon ender_dragon 8.5 {Y + 90} 8.5 {{NoAI:1b}}")
    extra = ",Invulnerable:1b" if "invulnerable" in name else ""
    server.run(f"summon end_crystal 8.5 {Y} 8.5 {{ShowBottom:0b{extra}}}")
    server.step()
    answer = server.run(HITS[name])
    server.step(3)
    there = "passed" in server.run("execute if entity @e[type=end_crystal]")
    return *broken(server), there, answer


def no_griefing(server, kind):
    server.run("gamerule mob_griefing false")
    try:
        clean(server)
        server.run(f"summon {kind} 8.5 {Y + 3} 8.5 {{ExplosionPower:3b,Motion:[0d,-1d,0d]}}")
        server.step(12)
        return *broken(server), "", ""
    finally:
        server.run("gamerule mob_griefing true")


def chain(server, distance):
    """TNT beside an end crystal; only the TNT blows up."""
    clean(server)
    server.run(f"summon end_crystal {8.5 + distance} {Y} 8.5 {{ShowBottom:0b}}")
    server.run(f"summon tnt 8.5 {Y} 8.5 {{fuse:1}}")
    server.step(4)
    there = "passed" in server.run("execute if entity @e[type=end_crystal]")
    return *broken(server), there, ""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--official", default=str(ROOT / "vanilla/26.3/server.jar"))
    parser.add_argument("--ferrite", required=True)
    parser.add_argument("--runs", type=int, default=6)
    args = parser.parse_args()
    print("server | what | broken | fires | saved or there | answer")
    for kind, program in (("official", args.official), ("ferrite", args.ferrite)):
        with tempfile.TemporaryDirectory() as folder:
            server = Server(kind, Path(folder) / "server", program, rate=20)
            try:
                server.run("forceload add 0 0 16 16")
                server.run("tp Watcher 8 120 8")
                time.sleep(3)
                server.freeze()
                server.clock()
                rows = [(f"fireball {name}", fireball, nbt) for name, nbt in FIREBALLS.items()]
                rows += [(f"crystal, {name}", hit, name) for name in HITS]
                rows += [(f"{thrown}, no mob_griefing", no_griefing, thrown) for thrown in ("fireball", "wither_skull")]
                rows += [(f"TNT {far} blocks from a crystal", chain, far) for far in (3, 6, 9)]
                for name, blast, what in rows:
                    counts, fires, second, answers = zip(*(blast(server, what) for _ in range(args.runs)))
                    print(f"{kind} | {name} | {min(counts)}-{max(counts)} | {min(fires)}-{max(fires)} | {sorted(set(second))} | "
                          f"{sorted(set(answers))}", flush=True)
            finally:
                server.stop()


if __name__ == "__main__":
    main()
