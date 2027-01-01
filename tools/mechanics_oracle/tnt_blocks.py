#!/usr/bin/env python3
"""What blasts make of the TNT blocks they reach, on the official server and on Ferrite.

    python3 tools/mechanics_oracle/tnt_blocks.py --ferrite <server>

Fuses are chance, so each blast runs several times and the table shows their range. `first tick`
is how much a fuse burned in the tick after the blast.
"""
import argparse
import re
import tempfile
import time
from pathlib import Path

from servers import ROOT, Server

OWNER = "[I;0,0,0,7]"
TNT = f"summon tnt 8.5 {{y}} 8.5 {{{{fuse:2,owner:{OWNER},Tags:[source]}}}}"
CREEPER = "summon creeper 8.5 {y} 8.5 {{ignited:1b,Fuse:2s,NoAI:0b,Tags:[source]}}"
# Ferrite has no `damage` for crystals, and the arrow is for it.
CRYSTAL = ["summon end_crystal 8.5 {y} 8.5 {{ShowBottom:0b,Tags:[source]}}",
           "damage @e[type=end_crystal,limit=1] 5 minecraft:player_attack by @e[tag=owner,limit=1]",
           f"summon arrow 8.5 {{above}} 8.5 {{{{Owner:{OWNER},Motion:[0d,-1d,0d],Tags:[source]}}}}"]
BLASTS = {  # name: (commands, game rules)
    "tnt": ([TNT], {}),
    "creeper": ([CREEPER], {}),
    "end crystal": (CRYSTAL, {}),
    "tnt minecart": (["summon tnt_minecart 8.5 {y} 8.5 {{fuse:2,Tags:[source]}}"], {}),
    "fireball": ([f"summon fireball 8.5 {{above}} 8.5 {{{{Owner:{OWNER},Motion:[0d,-1d,0d],"
                  "Tags:[source]}}"], {}),
    "creeper, tnt_explodes off": ([CREEPER], {"tnt_explodes": "false"}),
    "creeper, mob_griefing off": ([CREEPER], {"mob_griefing": "false"}),
    "tnt, block_drops off": ([TNT], {"block_drops": "false"}),
}
PLACES = [(8 + x, 8 + z) for x, z in ((1, 0), (-1, 0), (0, 1), (0, -1))]


def numbers(text):
    return [int(found) for found in re.findall(r"data: (-?\d+)", text)]


def blast(server, commands, y):
    for command in ("kill @e[type=!player,tag=!clock]", f"fill 0 {y - 1} 0 16 {y - 1} 16 obsidian",
                    f"fill 0 {y} 0 16 {y + 4} 16 air",
                    f"summon cow 8.5 {y + 30} 8.5 {{NoAI:1b,NoGravity:1b,UUID:{OWNER},Tags:[owner]}}"):
        server.run(command)
    server.step()
    server.step()
    for x, z in PLACES:
        server.run(f"setblock {x} {y} {z} tnt")
    for index, command in enumerate(commands):
        if index:
            server.step()
        server.run(command.format(y=y, above=y + 3))
    lit = "@e[type=tnt,tag=!source]"
    for _ in range(25):
        left = sum("passed" in server.run(f"execute if block {x} {y} {z} tnt") for x, z in PLACES)
        if left < len(PLACES):
            break
        server.step()
    fuses = numbers(server.run(f"execute as {lit} run data get entity @s fuse"))
    owners = server.run(f"execute as {lit} on origin run data get entity @s Tags").count("owner")
    items = numbers(server.run('execute as @e[type=item,nbt={Item:{id:"minecraft:tnt"}}] run data get entity @s Item.count'))
    server.step()
    later = numbers(server.run(f"execute as {lit} run data get entity @s fuse"))
    burned = {before - after for before, after in zip(sorted(fuses), sorted(later))}
    return left, len(fuses), owners, sum(items), fuses, burned


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--official", default=str(ROOT / "vanilla/26.3/server.jar"))
    parser.add_argument("--ferrite", required=True)
    parser.add_argument("--runs", type=int, default=12)
    args = parser.parse_args()
    print("server | blast | TNT blocks left | lit | with the owner | TNT items | fuses | first tick")
    for kind, program in (("official", args.official), ("ferrite", args.ferrite)):
        with tempfile.TemporaryDirectory() as folder:
            server = Server(kind, Path(folder) / "server", program, rate=20)
            try:
                server.run("forceload add 0 0 16 16")
                server.run("tp Watcher 8 120 8")
                time.sleep(3)
                server.freeze()
                server.clock()
                for name, (commands, rules) in BLASTS.items():
                    for rule, value in rules.items():
                        server.run(f"gamerule minecraft:{rule} {value}")
                    found = [blast(server, commands, 80) for _ in range(args.runs)]
                    for rule in rules:
                        server.run(f"gamerule minecraft:{rule} true")
                    left, lit, owners, items = (sorted({one[i] for one in found}) for i in range(4))
                    fuses = [fuse for one in found for fuse in one[4]]
                    burned = sorted(set().union(*(one[5] for one in found)))
                    span = f"{min(fuses)}-{max(fuses)}" if fuses else "none"
                    print(f"{kind} | {name} | {left} | {lit} | {owners} | {items} | {span} | {burned}", flush=True)
            finally:
                server.stop()


if __name__ == "__main__":
    main()
