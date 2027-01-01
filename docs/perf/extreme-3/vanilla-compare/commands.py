#!/usr/bin/env python3
"""Seconds of a few commands that touch much at once: commands.py OUT.csv [REPS]"""
import csv
import sys
import time

from lab import Lab
from loads import grid, prepare, scene

NBT = [f'setblock {x} 70 {z} hopper{{Items:[{{Slot:0b,id:"minecraft:stone",count:64}}]}}' for x, z in grid(32, 16)]
PLAIN = [f"setblock {x} 75 {z} minecraft:stone" for x, z in grid(64, 64)]
with open(sys.argv[1], "a", newline="") as stream:
    out = csv.writer(stream, lineterminator="\n")
    out.writerow(["rep", "load", "kind", "metric", "value"])
    for rep in range(1, int(sys.argv[2]) + 1):
        for kind in ("vanilla", "ferrite") if rep % 2 else ("ferrite", "vanilla"):
            with Lab(kind, "/home/user/lab", functions={
                    "scene": list(scene("items")), "nbt": NBT, "plain": PLAIN,
                    "done": ["setblock 0 120 0 minecraft:gold_block"], "undone": ["setblock 0 120 0 minecraft:air"]}) as lab:
                prepare(lab)

                def spend(name, command):
                    """Until the command answers and a block placed after it is there; best of three."""
                    times = []
                    for _ in range(3):
                        lab.run("function lab:undone")
                        time.sleep(0.5)
                        began = time.monotonic()
                        lab.run(command)
                        lab.run("function lab:done")
                        while "passed" not in lab.run("execute if block 0 120 0 gold_block"):
                            time.sleep(0.002)
                        times.append(time.monotonic() - began)
                        lab.run("fill 0 70 0 63 75 63 minecraft:air")
                        time.sleep(0.5)
                    out.writerow([rep, "commands", kind, name, f"{min(times):.4f}"])
                    stream.flush()
                    print(rep, kind, name, round(min(times), 3), flush=True)

                spend("setblock_4096_s", "function lab:plain")
                spend("fill_24576_s", "fill 0 70 0 63 75 63 minecraft:stone")
                spend("setblock_nbt_512_s", "function lab:nbt")
                lab.run("function lab:scene")
                time.sleep(2)
                spend("data_get_4096_entities_s", "execute as @e[tag=load] run data get entity @s Age")
