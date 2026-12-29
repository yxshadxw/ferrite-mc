"""Random structures: made from a seed, and made smaller while they still differ.

A structure grows by one block per tick, each beside one that stands already, so that everything
around it answers before the next one comes. After that single blocks are switched. The steps of a
structure are lines like in `cases.py`; the same seed always gives the same structure.
"""
import collections
import random
import re

from cases import FLOOR, command

SIZE = (6, 4, 6)
ITEMS = ("redstone", "stick", "cobblestone", "diamond", "sand", "wooden_sword", "ender_pearl")


def held(rng, most, slots):
    chosen = rng.sample(range(slots), rng.randint(0, min(most, slots)))
    items = ",".join(f'{{Slot:{slot}b,id:"{rng.choice(ITEMS)}",count:1}}' for slot in sorted(chosen))
    return f"{{Items:[{items}]}}" if items else ""


def way(rng, ways="nsewud"):
    return rng.choice(ways)


FACING = {"n": "north", "s": "south", "e": "east", "w": "west", "u": "up", "d": "down"}
# How often each comes, and what it is.
KINDS = {
    "redstone": [
        (14, lambda r: "w"),
        (6, lambda r: "R"),
        (4, lambda r: "t"),
        (4, lambda r: "t" + way(r, "nsew")),
        (8, lambda r: f"r{r.randint(1, 4)}{way(r, 'nsew')}"),
        (6, lambda r: r.choice("ck") + way(r, "nsew")),
        (8, lambda r: "o" + way(r)),
        (6, lambda r: "L"),
        (3, lambda r: "B"),
        (2, lambda r: "A"),
        (2, lambda r: "N"),
        (10, lambda r: "s"),
        (3, lambda r: "G"),
        (2, lambda r: "!oak_trapdoor[facing=" + FACING[way(r, "nsew")] + "]"),
        (2, lambda r: "!oak_fence_gate"),
        (2, lambda r: "!stone_slab[type=" + r.choice(("top", "bottom")) + "]"),
        (1, lambda r: "!powered_rail"),
        (1, lambda r: "!rail"),
    ],
    "pistons": [
        (9, lambda r: "p" + way(r)),
        (9, lambda r: "P" + way(r)),
        (5, lambda r: "S"),
        (3, lambda r: "H"),
        (1, lambda r: "O"),
        (1, lambda r: "gt"),
    ],
    "items": [
        (6, lambda r: "h" + way(r, "nsewd") + held(r, 3, 5)),
        (4, lambda r: "D" + way(r) + held(r, 1, 9)),
        (3, lambda r: "b" + held(r, 4, 27)),
        (1, lambda r: "!composter[level=" + str(r.randint(0, 8)) + "]"),
    ],
    "falling": [
        (5, lambda r: "a"),
        (3, lambda r: "g"),
        (2, lambda r: "C"),
        (1, lambda r: "!anvil"),
        (1, lambda r: "!scaffolding"),
    ],
    "water": [
        (5, lambda r: "W"),
        (1, lambda r: "V"),
        (1, lambda r: "!oak_stairs[waterlogged=true]"),
        (1, lambda r: "!soul_sand"),
        (1, lambda r: "!magma_block"),
        (1, lambda r: "I"),
        (1, lambda r: "!sponge"),
    ],
    "growth": [
        (1, lambda r: "!dirt"),
        (2, lambda r: "!sugar_cane"),
        (1, lambda r: "!torch"),
        (1, lambda r: "!ladder[facing=" + FACING[way(r, "nsew")] + "]"),
        (1, lambda r: "!white_carpet"),
        (1, lambda r: "!oak_leaves"),
        (1, lambda r: "!oak_log"),
        (1, lambda r: "!cactus"),
        (1, lambda r: "f"),
        (1, lambda r: "!oak_pressure_plate"),
        (1, lambda r: "!oak_door"),
    ],
    "tnt": [(1, lambda r: "T")],
}
OFTEN = {"redstone": 1.0, "pistons": 0.6, "items": 0.4, "falling": 0.3, "water": 0.25, "growth": 0.3, "tnt": 0.06}


def steps(seed):
    """The structure of a seed as (tick, line)."""
    rng = random.Random(f"ferrite {seed}")
    palette = []
    for kind, blocks in KINDS.items():
        if rng.random() < OFTEN[kind]:
            palette += [(weight * rng.uniform(0.2, 1), make) for weight, make in blocks]
    weights = [weight for weight, _ in palette]

    def pick():
        return rng.choices(palette, weights)[0][1](rng)

    def beside():
        while True:
            at = list(rng.choice(cells))
            axis = rng.randrange(3)
            at[axis] += rng.choice((-1, 1))
            if 0 <= at[axis] < SIZE[axis]:
                return tuple(at)

    cells, found, tick = [(2, 0, 2)], [], 0
    for _ in range(rng.randint(5, 22)):
        at = beside() if found else cells[0]
        if at not in cells or not found:
            found.append((tick, "{} {} {} ".format(*at) + pick()))
            cells.append(at)
            tick += 1
    tick += rng.choice((0, 4, 12))
    for _ in range(rng.randint(2, 7)):
        at = rng.choice(cells) if rng.random() < 0.6 else beside()
        found.append((tick, "{} {} {} ".format(*at) + rng.choice(("R", "R", ".", ".", "t", pick()))))
        cells.append(at)
        tick += rng.choice((1, 1, 2, 3, 4, 7, 12))
    return found


def case(name, lines):
    """The case of such steps."""
    place, acts, probes = [FLOOR], {}, []
    for tick, line in lines:
        acts.setdefault(tick, []).append(command(line))
        x, y, z, word = line.split(" ", 3)
        if re.match(r"[hDX][nsewud]|b|!barrel", word):
            probe = f"summon marker ~{int(x) + 2} ~{int(y) + 1} ~{int(z) + 2}"
            if probe not in probes:
                probes.append(probe)
    last = max((tick for tick, _ in lines), default=0)
    return {"name": name, "ticks": last + 40, "place": place + probes, "acts": acts, "steps": lines}


def parse(line):
    """The case that `oracle.py random` printed as `line`."""
    name, _, steps = line.partition(": ")
    lines = [step.partition(": ") for step in steps.split(" / ")]
    return case(name, [(int(tick), what) for tick, _, what in lines])


def cases(seed, count):
    return [case(f"seed {number}", steps(number)) for number in range(seed, seed + count)]


def smaller(lines):
    """The same steps with parts of them left out, the largest parts first."""
    size, found = len(lines) // 2, []
    while size:
        found += [lines[:at] + lines[at + size:] for at in range(0, len(lines), size)]
        size //= 2
    return [part for part in found if part]


def shrink(run, differing, room, rounds=12):
    """Leaves out steps of each of the `differing` cases as long as they still differ. `run` gives
    the differences of up to `room` cases, None where there is none."""
    left = {index: case for index, case in enumerate(differing)}
    done = {index: case for index, case in enumerate(differing)}
    for _ in range(rounds):
        tries = []
        for index, one in left.items():
            tries += [(index, part) for part in smaller(one["steps"])]
        if not tries:
            break
        better = {}
        for at in range(0, len(tries), room):
            part = tries[at:at + room]
            answers = run([case(done[index]["name"], lines) for index, lines in part])
            for (index, lines), answer in zip(part, answers):
                if answer and (index not in better or len(lines) < len(better[index]["steps"])):
                    better[index] = case(done[index]["name"], lines)
        done.update(better)
        left = better
    return [done[index] for index in range(len(differing))]


def sort(steps):
    """What a structure is made of, to put those of one kind together."""
    names = collections.Counter(re.split(r"[\[{]", line.split(" ", 3)[3])[0] for _, line in steps)
    return " ".join(sorted(re.sub(r"^(r)\d|(?<=^[a-zA-Z])[nsewud]$", r"\1", name) for name in names))
