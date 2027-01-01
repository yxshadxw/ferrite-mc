"""What becomes of animals and blocks on a player's ground when many others play far away."""
import re, sys, time
from lab import Lab
kind, count = sys.argv[1], int(sys.argv[2])
with Lab(kind, "/home/user/lab-t", flat=False) as lab:
    lab.join("P0")
    lab.run("gamerule doMobSpawning false"); lab.run("gamerule spawn_mobs false")
    lab.run("tp P0 3000 200 3000")
    spots = [(3000 // 16 * 16 + a * 16 + 8, 3000 // 16 * 16 + b * 16 + 8) for a in range(-6, 7, 2) for b in range(-6, 7, 2)]
    here = lambda: [i for i, (x, z) in enumerate(spots) if "passed" in lab.run(f"execute if loaded {x} 64 {z}")]
    end = time.monotonic() + 60
    while len(here()) < len(spots) and time.monotonic() < end: time.sleep(.3)
    for i, (x, z) in enumerate(spots):
        a = lab.run(f"fill {x-3} 250 {z-3} {x+3} 250 {z+3} stone"), lab.run(f"fill {x-3} 251 {z-3} {x+3} 251 {z+3} oak_fence hollow") , lab.run(f"summon cow {x} 251 {z} {{Tags:[\"c{i}\"],PersistenceRequired:1b}}")
        if i == 0: print(a)
    def cows():
        out = {}
        for i in range(len(spots)):
            m = re.search(r"\[([-\d.]+)d, ([-\d.]+)d, ([-\d.]+)d\]", lab.run(f"data get entity @e[tag=c{i},limit=1] Pos"))
            out[i] = tuple(map(float, m.groups())) if m else None
        return out
    time.sleep(5); first = cows()
    print("start: loaded", len(here()), "cows", sum(v is not None for v in first.values()), flush=True)
    for i in range(1, count):
        lab.join(f"P{i}"); x, z = 3000 + i % 4 * 2000, 3000 + i // 4 * 2000
        lab.run(f"tp P{i} {x} 200 {z}"); time.sleep(6)
    time.sleep(10)
    loaded = here(); one = cows(); time.sleep(20); two = cows()
    gone = [i for i in range(len(spots)) if i not in loaded]
    def tell(name, which):
        moved = sum(one[i] is not None and two[i] is not None and one[i] != two[i] for i in which)
        low = sum(two[i] is not None and two[i][1] < 250 for i in which)
        none = sum(two[i] is None for i in which)
        print(f"{name}: {len(which)} chunks, cow moved in 20 s {moved}, fell {low}, not found {none}", flush=True)
    tell("still in memory", loaded); tell("gone from memory", gone)
    look = gone or loaded
    x, z = spots[look[0]]
    print("read stone there:", lab.run(f"execute if block {x} 250 {z} stone"), "| place:", lab.run(f"setblock {x} 260 {z} gold_block"))
    # Leave and come back.
    lab.run("tp P0 20000 200 20000"); time.sleep(15); lab.run("tp P0 3000 200 3000")
    end = time.monotonic() + 40
    while len(here()) < len(spots) and time.monotonic() < end: time.sleep(.5)
    time.sleep(3); back = cows()
    stone = sum("passed" in lab.run(f"execute if block {x} 250 {z} stone") for x, z in spots)
    print("after leaving and coming back: loaded", len(here()), "stone", stone, "cows", sum(v is not None for v in back.values()), "on their platform", sum(v is not None and v[1] >= 250 for v in back.values()), "of", len(spots))
    print("stop s", round(lab.stop(), 1))
