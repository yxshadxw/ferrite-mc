"""Prepare a bounded redstone circuit in the external load probe's scratch world."""
import time


def set_power(console, enabled):
    block = "redstone_block" if enabled else "air"
    console.write(f"fill 0 249 1 0 249 13 minecraft:{block}\n")
    console.flush()


def prepare(console, log_path):
    console.write("forceload add 0 0\n")
    console.write("fill 0 248 0 15 248 15 minecraft:stone\n")
    for z in range(1, 14, 2):
        console.write(f"fill 1 249 {z} 14 249 {z} minecraft:redstone_wire\n")
        console.write(f"setblock 15 249 {z} minecraft:redstone_lamp\n")
    set_power(console, True)
    command = (
        "execute if block 15 249 1 minecraft:redstone_lamp[lit=true] "
        "run say Ferrite redstone benchmark ready\n"
    )
    with log_path.open() as log:
        for _ in range(30):
            console.write(command)
            console.flush()
            time.sleep(.5)
            if "Ferrite redstone benchmark ready" in log.read():
                set_power(console, False)
                return
    raise RuntimeError("benchmark redstone circuit did not power its verification lamp")
