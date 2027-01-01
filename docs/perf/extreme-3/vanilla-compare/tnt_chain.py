#!/usr/bin/env python3
"""Whether exploding TNT lights the TNT blocks it reaches: `tnt_chain.py vanilla|ferrite`.

Default game rules and 20 TPS. Five TNT blocks in a row, two blocks apart, on stone.
"""
import sys
import time

from lab import Lab

CASES = {  # name: (player nearby, force loaded, how the first one is lit, x of the row)
    "player, no forceload, redstone": (True, False, "redstone", 2),
    "player, no forceload, summoned TNT": (True, False, "summon", 2),
    "player, over a region-section border": (True, False, "redstone", 124),
    "no player, forceload, redstone": (False, True, "redstone", 2),
}


def case(kind, player, forced, light, x0):
    with Lab(kind, "/home/user/lab-t") as lab:
        xs = [x0 + 2 * i for i in range(5)]
        if player:
            lab.join()
            lab.run(f"tp Watcher {x0 + 4} 90 20")
        if forced:
            lab.run(f"forceload add {x0 - 16} -16 {x0 + 24} 24")
        end = time.monotonic() + 30
        while "passed" not in lab.run(f"execute if loaded {x0} 64 4") and time.monotonic() < end:
            time.sleep(0.1)
        time.sleep(2)
        lab.run(f"fill {x0 - 8} 64 -4 {x0 + 16} 64 12 stone")
        for x in xs:
            lab.run(f"setblock {x} 65 4 tnt")
        placed = sum("passed" in lab.run(f"execute if block {x} 65 4 tnt") for x in xs)
        if light == "redstone":
            lab.run(f"setblock {xs[0]} 65 3 redstone_block")
        else:
            lab.run(f"summon tnt {xs[0]} 66 4 {{fuse:20}}")
        most = 0
        for _ in range(200):
            answer = lab.run("execute if entity @e[type=tnt]")
            most = max(most, int(answer.rsplit(" ", 1)[1]) if "Count" in answer else 0)
            time.sleep(0.05)
        left = ["passed" in lab.run(f"execute if block {x} 65 4 tnt") for x in xs]
        gone = ["passed" in lab.run(f"execute if block {x} 65 4 air") for x in xs]
        rule = lab.run("gamerule minecraft:tnt_explodes")
        drops = lab.run('execute if entity @e[type=item,nbt={Item:{id:"minecraft:tnt"}}]')
        return f"placed {placed}, most lit at once {most}, TNT left {sum(left)}, air {sum(gone)}, TNT items: {drops}; {rule}"


for name, settings in CASES.items():
    print(sys.argv[1], "|", name, "|", case(sys.argv[1], *settings), flush=True)
