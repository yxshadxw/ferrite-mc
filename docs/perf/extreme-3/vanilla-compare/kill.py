"""Changes in more chunks than the cache held, a save, a forced kill, a restart: is every change there?
Then the memory once nothing uses the land any more."""
import os, signal, sys, time
from lab import Lab
extra = sys.argv[1] if len(sys.argv) > 1 else ""
SQ = 24
def squares():
    for i in range(SQ): yield 256 + i % 8 * 64, 256 + i // 8 * 64
def loaded(lab):
    end = time.monotonic() + 120
    for x, z in squares():
        for cx in range(x, x + 16):
            for cz in range(z, z + 16):
                while "passed" not in lab.run(f"execute if loaded {cx*16} 64 {cz*16}"):
                    assert time.monotonic() < end, "not loaded"; time.sleep(.02)
def force(lab):
    for x, z in squares(): lab.run(f"forceload add {x*16} {z*16} {x*16+255} {z*16+255}")
def fill(lab, y, what):
    bad = 0
    for x, z in squares():
        for k in range(0, 256, 16):
            r = lab.run(f"fill {x*16} {y} {z*16+k} {x*16+255} {y} {z*16+k} {what}")
            bad += "Successfully" not in r
            if bad == 1 and "Successfully" not in r: print("refused:", r)
    return bad
def count(lab, y, what):
    return sum("passed" in lab.run(f"execute if block {cx*16} {y} {cz*16} {what}") for x, z in squares() for cx in range(x, x + 16) for cz in range(z, z + 16))
with Lab("ferrite", "/home/user/lab-t", flat=False, extra=extra) as lab:
    force(lab); loaded(lab)
    print("edits refused", fill(lab, 250, "stone"), "of", SQ * 16, "| before save", count(lab, 250, "stone"), "of", SQ * 256, "rss", round(lab.memory()))
    print(lab.run("save-all")); time.sleep(5)
    fill(lab, 251, "gold_block")          # not saved yet: may be lost, must not harm the rest
    lab.process.send_signal(signal.SIGKILL); lab.process.wait()
print(sorted(p.name for p in lab.folder.iterdir()))
with Lab("ferrite", "/home/user/lab-t", flat=False, keep=True, extra=extra) as lab:
    force(lab); loaded(lab)
    print("after the kill: saved changes", count(lab, 250, "stone"), "of", SQ * 256, "later ones", count(lab, 251, "gold_block"), "rss", round(lab.memory()))
    fill(lab, 252, "glass")
    lab.run("forceload remove all"); time.sleep(75)
    print("nothing in use: rss", round(lab.memory()))
    print("changes made just before the release:", end=" ")
    force(lab); loaded(lab); print(count(lab, 252, "glass"), "of", SQ * 256)
    print("stop s", round(lab.stop(), 1))
