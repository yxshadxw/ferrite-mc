"""Runs many small structures at once, each in a closed box of its own, and records every tick.

A case is a dict: `name`, `place` (commands relative to the box), `acts` (tick -> commands) and
`ticks`. All cases of a batch are placed in the same places on every server, so that the only
things that differ are the servers. Boxes lie across chunk borders on purpose.
"""
import json
import re
import time
from pathlib import Path

from servers import ROOT, Server

SIDE = 20
CELLS = SIDE * SIDE
PITCH, FLOOR, SETTLE = 16, 100, 40
ORIGIN = -SIDE // 2 * PITCH + 8
PROBED = re.compile(
    r"setblock (~\S*) (~\S*) (~\S*) (?:minecraft:)?(\w*(?:hopper|chest|barrel|dropper|dispenser|furnace|smoker|"
    r"comparator|crafter|shulker_box|brewing_stand|jukebox|lectern|campfire|decorated_pot|shelf|sculk_\w+))\b")
KEYS = ("Pos", "Motion", "OnGround", "fuse", "Time", "Item", "BlockState", "Rotation", "Health", "Age",
        "Fire", "Fuel", "PushX", "PushZ", "Enabled", "TNTFuse", "Items")
# What only says how a server keeps its books: hoppers count their cooldown in different places,
# and Ferrite works a comparator's output out anew instead of writing it down.
BOOKS = ("x", "y", "z", "id", "components", "keepPacked", "TransferCooldown", "OutputSignal")
EMPTY = (None, "[]", "{}", "0", "0s", "0b", "[I;]", "1.0f", "200")

# Kinds of entity whose rotation is chance, see `entity_cases.py`.
TURNING = ()

RESTING = ("-0.04d", "-0.08d", "-0.12d", "-0.16d")


def corner(cell):
    return ORIGIN + cell % SIDE * PITCH, FLOOR, ORIGIN + cell // SIDE * PITCH


def cell_of(x, y, z):
    column, row = int((x - ORIGIN) // PITCH), int((z - ORIGIN) // PITCH)
    if 0 <= column < SIDE and 0 <= row < SIDE and FLOOR <= y <= FLOOR + PITCH:
        return row * SIDE + column
    return None


def value(text, at):
    """The SNBT value that starts at `at`."""
    depth, end, quote = 0, at, None
    while end < len(text):
        char = text[end]
        if quote:
            if char == "\\":
                end += 1
            elif char == quote:
                quote = None
        elif char in "\"'":
            quote = char
        elif char in "{[":
            depth += 1
        elif char in "}]":
            if depth == 0:
                break
            depth -= 1
            if depth == 0:
                return text[at:end + 1]
        elif char == "," and depth == 0:
            break
        end += 1
    return text[at:end]


def plain(text):
    return text.replace("minecraft:", "")


def fields(text):
    """The top fields of a printed compound."""
    found, at = {}, 1
    while at < len(text) and text[at] != "}":
        end = text.index(":", at)
        name = text[at:end].strip(' ,"')
        part = value(text, end + 1)
        found[name] = part.strip()
        at = end + 1 + len(part)
        if text[at:at + 1] == ",":
            at += 1
    return found


class Arena:
    def __init__(self, kind, folder, program, shift=0):
        self.functions = Path(folder) / "world/datapacks/oracle/data/oracle/function"
        self.reloads = 0
        self.shift = shift
        boxes = []
        for cell in range(CELLS):
            x, y, z = corner(cell)
            boxes.append(f"fill {x} {y} {z} {x + PITCH} {y + PITCH} {z + PITCH} barrier hollow")
        clear = []
        for cell in range(CELLS):
            x, y, z = corner(cell)
            clear.append(f"fill {x + 1} {y + 1} {z + 1} {x + 15} {y + 15} {z + 15} air strict")
        clear += ["kill @e[type=!player]"] * 2
        self.server = Server(kind, folder, program, {"boxes": boxes, "clear": clear})
        try:
            self.prepare()
        except BaseException:
            self.stop()
            raise

    def prepare(self):
        server = self.server
        for _ in range(200):
            if "Teleported" in server.run("tp Watcher 0 130 0"):
                break
            time.sleep(0.1)
        else:
            raise RuntimeError("the watcher cannot be moved")
        before = -1
        while server.watcher.chunks < 480 or server.watcher.chunks != before:
            before = server.watcher.chunks
            time.sleep(1)
        server.run("function oracle:boxes")
        server.freeze()
        server.mark()

    def stop(self):
        self.server.stop()

    def run(self, cases):
        """The trace of each case: a list of (blocks, entities, block entities) per tick."""
        server = self.server
        assert len(cases) <= CELLS
        for old in self.functions.glob("t*.mcfunction"):
            old.unlink()
        last = max(case["ticks"] for case in cases)
        # Each takes an entity id; `clear` cannot be used for it, as it ends before the settling.
        lines = {0: ["summon marker 0 130 0"] * self.shift + ["kill @e[type=marker]"]}
        for cell, case in enumerate(cases):
            x, y, z = corner(cell)
            at = f"execute positioned {x + 1} {y + 1} {z + 1} run "
            for command in case["place"]:
                lines[0].append(at + command)
                probe = PROBED.search(command)
                if probe:
                    lines[0].append(at + f"summon marker {probe[1]} {probe[2]} {probe[3]}")
            for tick, commands in case.get("acts", {}).items():
                lines.setdefault(int(tick) + 1, []).extend(at + command for command in commands)
        for tick, commands in lines.items():
            (self.functions / f"t{tick}.mcfunction").write_text("\n".join(commands) + "\n")
        self.reloads += 1
        for old in self.functions.glob("ready*.mcfunction"):
            old.unlink()
        (self.functions / f"ready{self.reloads}.mcfunction").write_text("time query gametime\n")
        server.run("reload")
        end = time.time() + 30
        while "Unknown" in (answer := server.run(f"function oracle:ready{self.reloads}")):
            if time.time() > end:
                raise RuntimeError(f"the functions were not loaded: {answer}")
            time.sleep(0.05)
        server.ticker = False
        server.run("function oracle:clear")
        server.step(70)
        server.step(40 - server.now % 40)
        server.mark()
        # Everything settles before the first change, and the first tick of a trace is what the
        # server made of the bare blocks.
        server.run("function oracle:t0")
        server.clock()
        settled = server.step(SETTLE)
        world = [{} for _ in cases]
        traces = [[] for _ in cases]
        started = time.time()
        for tick in range(last + 1):
            if tick % 20 == 0:
                (self.functions.parents[5] / "progress").write_text(f"{tick} of {last}, {time.time() - started:.1f} s\n")
            changes = server.step() if tick else settled
            if tick + 1 in lines:
                pending = f"function oracle:t{tick + 1}"
            else:
                pending = None
            for (x, y, z), number in changes.items():
                cell = cell_of(x, y, z)
                # The official server does not tell of a block on the way: the client works that
                # out. Ferrite does.
                if cell is not None and state(number).startswith("moving_piston"):
                    continue
                if cell is not None and cell < len(cases):
                    base = corner(cell)
                    at = (x - base[0] - 1, y - base[1] - 1, z - base[2] - 1)
                    if number:
                        world[cell][at] = number
                    else:
                        world[cell].pop(at, None)
            entities, holders = self.entities(len(cases)), self.holders(len(cases))
            for cell, case in enumerate(cases):
                if tick <= case["ticks"]:
                    traces[cell].append((dict(world[cell]), entities.get(cell, []), holders.get(cell, {})))
            if pending:
                server.run(pending)
        return traces

    def entities(self, count):
        text = self.server.run("execute as @e[type=!player,type=!marker,tag=!clock] run data get entity @s")
        parts = re.split(r" has the following entity data: (?=\{)", text)
        found, name = {}, parts[0]
        for part in parts[1:]:
            body = value(part, 0)
            data = fields(body)
            x, y, z = (float(number.strip(" d")) for number in data["Pos"].strip("[]").split(","))
            cell = cell_of(x, y, z)
            if cell is not None and cell < count:
                base = corner(cell)
                data["Pos"] = [x - base[0] - 1, y - base[1] - 1, z - base[2] - 1]
                kept = {key: data[key] if key == "Pos" else plain(data[key]) for key in KEYS
                        if key in data and data[key] not in EMPTY}
                if "Age" in kept and "Motion" in kept:
                    # An item that lies still only moves every fourth tick, by its entity id.
                    x, y, z = kept["Motion"].split(",")
                    if kept.get("OnGround") == "1b" or y.strip() in RESTING:
                        kept["Motion"] = f"{x}, 0.0d,{z}"
                if "BlockState" in kept:
                    # The properties of a state come in no order.
                    kept["BlockState"] = ", ".join(sorted(re.findall(r'(\w+: "[^"]*")', kept["BlockState"])))
                if name.startswith(TURNING):
                    kept.pop("Rotation", None)
                if "Rotation" in kept:
                    kept["Rotation"] = [float(part.strip(" f")) for part in kept["Rotation"].strip("[]").split(",")]
                found.setdefault(cell, []).append((name, kept))
            name = part[len(body):]
        for entities in found.values():
            entities.sort(key=lambda entity: (entity[0], json.dumps(entity[1])))
        return found

    def holders(self, count):
        text = self.server.run("execute as @e[type=marker] at @s run data get block ~ ~ ~")
        found = {}
        for match in re.finditer(r"(-?\d+), (-?\d+), (-?\d+) has the following block data: (?=\{)", text):
            x, y, z = map(int, match.groups())
            cell = cell_of(x, y, z)
            if cell is None or cell >= count:
                continue
            data = fields(value(text, match.end()))
            base = corner(cell)
            data = {key: plain(part) for key, part in data.items()
                    if key not in BOOKS and part not in EMPTY}
            found.setdefault(cell, {})[(x - base[0] - 1, y - base[1] - 1, z - base[2] - 1)] = data
        return found


STATES = None


def state(number):
    """The name of a block state id."""
    global STATES
    if STATES is None:
        STATES = {}
        for block, data in json.loads((ROOT / "vanilla/26.3/generated/reports/blocks.json").read_text()).items():
            for one in data["states"]:
                properties = ",".join(f"{key}={value}" for key, value in one.get("properties", {}).items())
                STATES[one["id"]] = block.removeprefix("minecraft:") + (f"[{properties}]" if properties else "")
    return STATES[number]
