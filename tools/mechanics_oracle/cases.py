"""Hand-picked contraptions.

A layout is text: layers from the bottom up, split by empty lines; a line is a row to the south, its
words are blocks to the east. Words are short names (see `block`) or `!any_block[state=x]`. The
layout stands on a stone floor with its first block at 2 1 2 of the box. Changes in time are lines
like `0 1 2 R` in the coordinates of the layout, or whole commands.
"""
import re

WAYS = {"n": "north", "s": "south", "e": "east", "w": "west", "u": "up", "d": "down"}
BACK = {"n": "south", "s": "north", "e": "west", "w": "east", "u": "down", "d": "up"}
PLAIN = {
    ".": "air", "s": "stone", "w": "redstone_wire", "R": "redstone_block", "t": "redstone_torch",
    "L": "redstone_lamp", "S": "slime_block", "H": "honey_block", "G": "glass", "b": "barrel",
    "g": "gravel", "a": "sand", "T": "tnt", "N": "note_block", "A": "target", "W": "water", "V": "lava",
    "O": "obsidian", "I": "ice", "B": "copper_bulb", "=": "rail[shape=east_west]", "C": "white_concrete_powder",
    "gt": "white_glazed_terracotta", "f": "oak_fence",
}


def block(word):
    """The block a word stands for."""
    if word[0] == "!":
        return word[1:]
    if word[-1] == "}":
        word, _, data = word.partition("{")
        return block(word) + "{" + data
    if word in PLAIN:
        return PLAIN[word]
    kind, way = word[:-1], word[-1]
    if way in WAYS:
        if kind == "t":
            return f"redstone_wall_torch[facing={WAYS[way]}]"
        if kind[0] == "r" and kind[1:].isdigit():
            return f"repeater[facing={BACK[way]},delay={kind[1:]}]"
        named = {
            "c": f"comparator[facing={BACK[way]}]",
            "k": f"comparator[facing={BACK[way]},mode=subtract]",
            "o": f"observer[facing={BACK[way]}]",
            "p": f"piston[facing={WAYS[way]}]",
            "P": f"sticky_piston[facing={WAYS[way]}]",
            "h": f"hopper[facing={WAYS[way]}]",
            "D": f"dropper[facing={WAYS[way]}]",
            "X": f"dispenser[facing={WAYS[way]}]",
        }
        if kind in named:
            return named[kind]
    raise ValueError(word)


def command(line):
    """`0 1 2 R` as a command; anything else is one already, with its places in `<x y z>`."""
    found = re.fullmatch(r"(-?\d+) (-?\d+) (-?\d+) (\S+)( destroy)?", line)
    if found:
        x, y, z = (int(found[i]) for i in (1, 2, 3))
        return f"setblock ~{x + 2} ~{y + 1} ~{z + 2} {block(found[4])}{found[5] or ''}"

    def place(match):
        x, y, z = map(float, match[1].split())
        return " ".join(f"~{number:g}" for number in (x + 2, y + 1, z + 2))
    return re.sub(r"<([^>]*)>", place, line)


CASES = []
FLOOR = "fill ~ ~ ~ ~14 ~ ~14 stone"


def case(name, layout, acts=None, ticks=60, extra=()):
    place = [FLOOR]
    for y, layer in enumerate(re.split(r"\n\s*\n", layout.strip("\n"))):
        for z, row in enumerate(layer.strip("\n").splitlines()):
            for x, word in enumerate(row.split()):
                if word != ".":
                    place.append(command(f"{x} {y} {z} {word}"))
    place += [command(line) for line in extra]
    CASES.append({"name": name, "ticks": ticks, "place": place, "acts": {
        tick: [command(line) for line in ([lines] if isinstance(lines, str) else lines)]
        for tick, lines in (acts or {}).items()}})


def pulse(place, length, start=0):
    return {start: f"{place} R", start + length: f"{place} ."}


def items(count, item="stone", slot=0):
    return "{" + f'Items:[{{Slot:{slot}b,id:"{item}",count:{count}}}]' + "}"


def item(at, name="stone", count=1, motion="0d,0d,0d"):
    return f'summon item <{at}> {{Item:{{id:"{name}",count:{count}}},Motion:[{motion}],Age:0s}}'


# Wires, torches and diodes.
case("wire on and off", ". w w w w w w w w L", pulse("0 0 0", 10), 25)
case("wire cross", ". . L . .\n. . w . .\n. w w w L\n. . w . .\n. . L . .", pulse("0 0 2", 5), 20)
case("wire climbs", ". w s .\n\n. . w s\n\n. . . w", pulse("0 0 0", 6), 20)
case("wire cut by a block", ". w s s\n\n. . w L", {**pulse("0 0 0", 20), 5: "1 1 0 s", 10: "1 1 0 ."}, 30)
case("wire dot powers nothing beside", ". w . \nL . L", pulse("0 0 0", 6), 15)
for delay in (1, 2, 3, 4):
    for length in (1, 2, 5):
        case(f"repeater {delay} pulse {length}", f". r{delay}e w L", pulse("0 0 0", length), 24)
case("repeater row", ". r1e r2e r3e r4e L", pulse("0 0 0", 3), 40)
case("repeater lock", ". r2e w L\n. r1n . .\n. . . .", {0: "1 0 2 R", 5: "0 0 0 R", 15: "1 0 2 .", 25: "0 0 0 ."}, 40)
case("repeater locked while it waits", ". r4e L\n. r1n .", {0: "0 0 0 R", 3: "1 0 2 R", 20: "1 0 2 .", 30: "0 0 0 ."}, 50)
case("repeater through a block", ". r1e s r1e L", pulse("0 0 0", 4), 20)
for count in (1, 2, 3, 4):
    case(f"torch chain {count}", ". w " + "s te w " * count + "L", pulse("0 0 0", 7), 30)
case("torch tower", "w s .\n\n. t .\n\n. s .\n\n. t .\n\n. s L\n\n. t .", pulse("0 0 1", 8), 30)
case("torch burns out", ". w w\n. s w\n. te w", {0: "0 0 0 R", 2: "0 0 0 ."}, 200)
case("torch clock burns out", "s te w\nw . w\nw w w", {0: "3 0 0 L", 1: "3 0 0 ."}, 200)
for delay in (1, 2, 3, 4):
    case(f"repeater clock {delay}", f"w r{delay}e w\nw . w\nw r{delay}w w", {0: "0 0 0 R", 2 * delay: "0 0 0 w"}, 60)
case("comparator compares", ". w w w w w ce L\n. . . . . . w .\n. . . . . . w .\n. . . . . . . .",
     {0: "0 0 0 R", 10: "6 0 3 R", 20: "0 0 0 .", 30: "0 0 0 R", 35: "6 0 3 ."}, 50)
case("comparator subtracts", ". w w w ke w w w w w w w w\n. . . . w . . . . . . .\n. . . . w", {0: "0 0 0 R", 10: "4 0 3 R", 20: "4 0 3 ."}, 40)
case("comparator clock", ". ke w w\n. w . w\n. w w w", {0: "0 0 0 R", 40: "0 0 0 ."}, 70)
case("comparator fades", ". w ce w w\n. . w . w\n. . w w w", pulse("0 0 0", 2), 60)
for level in (1, 64, 200, 1000, 1728):
    stacks = ",".join(f'{{Slot:{i}b,id:"stone",count:{min(64, level - i * 64)}}}' for i in range((level + 63) // 64))
    case(f"comparator reads a barrel of {level}", "!barrel{Items:[" + stacks.replace(" ", "") + "]} ce" + " w" * 11, {5: "0 0 0 b"}, 15)
case("comparator reads through a block", '!barrel{Items:[{Slot:0b,id:"stone",count:64}]} s ce w L', {5: "0 0 0 s"}, 15)
case("comparator reads a cauldron", "!water_cauldron[level=3] ce w w w L", {4: "0 0 0 !water_cauldron[level=1]", 9: "0 0 0 !cauldron"}, 20)
case("comparator reads a cake", "!cake ce w w w", {4: "0 0 0 !cake[bites=4]"}, 12)
case("comparator reads a composter", "!composter[level=3] ce w w w", {4: "0 0 0 !composter[level=8]"}, 12)
case("lamp stays lit", ". L", {0: "0 0 0 R", 1: "0 0 0 .", 3: "0 0 0 R", 4: "0 0 0 ."}, 15)
case("copper bulb", ". B ce w w", {0: "0 0 0 R", 3: "0 0 0 .", 6: "0 0 0 R", 9: "0 0 0 ."}, 15)
case("note blocks", ". w N\n. N .", pulse("0 0 0", 4), 10)
case("doors", ". w !iron_door[half=lower]\n. w !iron_trapdoor\n. w !oak_fence_gate\n\n. . !iron_door[half=upper]", pulse("0 0 0", 5), 12)
case("target and daylight", ". A L\n. w .", pulse("0 0 1", 4), 12)
case("rails switch", ". . !rail\n. !rail !rail !rail\n. w !rail\n. w .", pulse("0 0 3", 6), 14)
case("powered rails", ". " + "!powered_rail[shape=east_west] " * 11, pulse("0 0 0", 6), 14)

# Observers.
case("observer sees a change", "s oe w L", {0: "0 0 0 G", 10: "0 0 0 s"}, 20)
for count in (2, 3, 5, 8):
    case(f"observer chain {count}", "s " + "oe " * count + "L", {0: "0 0 0 G", 1: "0 0 0 s"}, 10 + 4 * count)
case("observer clock", ". .\noe L", {0: "0 0 1 oe", 1: ["0 0 1 !observer[facing=east]", "1 0 1 !observer[facing=west]"], 41: "0 0 1 ."}, 60)
case("observer watches wire", ". w w\n. . on\n. . L", {**pulse("0 0 0", 3), 12: "0 0 0 R", 13: "0 0 0 ."}, 25)
case("observer watches a repeater", ". r2e w\n. os .\n. L .", pulse("0 0 0", 4), 25)
case("observer up and down", "s . s\n\nou . !observer[facing=up]\n\nL . s", {0: "0 0 0 G", 4: "2 2 0 G"}, 16)

# Pistons.
for name in "pP":
    case(f"piston {name}", f". {name}e s . .", pulse("0 0 0", 10), 25)
    for length in (1, 2, 3, 4):
        case(f"piston {name} pulse {length}", f". {name}e s . .", pulse("0 0 0", length), 14)
    for count in (5, 11, 12):
        case(f"piston {name} pushes {count}", f"{name}u .\n\n" + "\n\n".join(["s"] * count), pulse("1 0 0", 10), 24)
    case(f"piston {name} in one tick", f". {name}e s . .", {0: ["0 0 0 R", "0 0 0 ."], 6: ["0 0 0 R", "0 0 0 .", "0 0 0 R"], 12: "0 0 0 ."}, 24)
    case(f"piston {name} against obsidian", f". {name}e s O", pulse("0 0 0", 6), 16)
    case(f"piston {name} up from above", f"{name}e s .\n\n. . .\n\n. . .", {0: "0 2 0 R", 6: "1 0 1 s", 12: "0 2 0 .", 18: "1 0 1 ."}, 30)
    case(f"piston {name} breaks plants", f". {name}e !dandelion . .\n. {name}e t . .\n. {name}e !pumpkin . .", {**pulse("0 0 0", 6), 1: "0 0 1 R", 2: "0 0 2 R"}, 20)
    case(f"piston {name} moves slime", f". {name}e S s .\n. . s . .", pulse("0 0 0", 8), 24)
    case(f"piston {name} moves honey", f". {name}e H S .\n. . s s .", pulse("0 0 0", 8), 24)
    case(f"piston {name} moves glazed terracotta", f". {name}e S !white_glazed_terracotta .", pulse("0 0 0", 8), 24)
    case(f"piston {name} lifts an item", f"{name}u .", {**pulse("1 0 0", 10), }, 30, [item("0.5 1 0.5")])
    case(f"piston {name} throws from slime", f"{name}u .\n\nS .", pulse("1 0 0", 10), 40, [item("0.5 2 0.5")])
    case(f"piston {name} pushes sideways", f". {name}e . . .", pulse("0 0 0", 10), 30, [item("2.3 0 0.5"), item("2.9 0 0.5")])
case("piston clock", ". . . .\nw Pe s R\nw w w w\n. . . .", {0: "0 0 0 R", 3: "0 0 0 ."}, 60)
case("piston moves its power", "Pe R . .\n. . w L", {0: "0 1 0 R", 3: "0 1 0 ."}, 20)
case("two pistons one block", ". Pe s Pw .", {0: "0 0 0 R", 4: "4 0 0 R", 8: "0 0 0 .", 12: "4 0 0 ."}, 30)
case("piston takes the arm", ". Pe .\n. pe s\n", {0: "0 0 0 R", 2: "2 0 0 O", 6: "1 0 0 ."}, 16)
case("piston moves an observer", ". Pe oe . L", pulse("0 0 0", 6), 24)
case("flying machine", ". . . . . . . .\n\n. . . . . . . .\n\nS S oe Pw . . . .\n. . . . . . . .", {0: "3 2 1 s"}, 40)
case("slime flyer", ". . . . . . . . .\n\n!observer[facing=west] Pe S S . . . . .\n. S S !sticky_piston[facing=west] !observer[facing=east]", {0: "0 1 1 s", 1: "0 1 1 ."}, 60)
case("zero tick chain", ". w r1e Pe s . .\n. w w w . . .", {**pulse("0 0 0", 1), 10: "0 0 0 R", 20: "0 0 0 ."}, 34)
case("double extender", ". r1e w . . .\n. Pe Pe s . .\n. r1e w . . .", {0: ["0 0 0 R", "0 0 2 R"], 10: ["0 0 0 .", "0 0 2 ."]}, 34)
case("piston over a chest", ". pe !chest .\n. pe b .\n. pe !furnace .\n. pe !oak_sign .", {0: ["0 0 0 R", "0 0 1 R", "0 0 2 R", "0 0 3 R"]}, 12)
case("piston pushes a door", ". pe !iron_door[half=lower] .\n\n. . !iron_door[half=upper] .", pulse("0 0 0", 5), 14)
case("piston carries wire", ". pe s . .\n\n. . w . .", pulse("0 0 0", 5), 14)

# Containers.
case("hopper line", "b hw hw hw", {}, 80, ["3 1 0 !barrel" + items(5)])
case("hopper line sideways", "!hopper[facing=east]" + items(7) + " he he b", {0: "0 1 0 s"}, 90)
case("hopper takes from above", "he b\n\n!barrel" + items(9), {0: "2 0 0 s"}, 90)
case("hopper is locked", "!hopper[facing=east]" + items(9) + " b\n.", {0: "0 0 1 R", 25: "0 0 1 .", 50: "0 0 1 R"}, 70)
case("hopper clock", "!hopper[facing=east]" + items(5) + " hw\ncs cs\nw w", {0: "0 1 0 s"}, 120)
case("hopper picks items up", "hd", {0: item("0.5 1.5 0.5", count=5), 12: item("0.5 1.2 0.5", "dirt", 3)}, 50)
case("hopper sorter", 'he . .\n. ce w\n\n!hopper[facing=south]{Items:[{Slot:0b,id:"stone",count:41},{Slot:1b,id:"stick",count:1}]} . .', {0: item("0.5 2.2 0.5", count=8), 5: item("0.5 2.2 0.5", "dirt", 4)}, 90)
case("hopper into a furnace", '!furnace\n\n!hopper[facing=down]{Items:[{Slot:0b,id:"raw_iron",count:3}]}', {0: "1 1 0 s", 5: '0 0 1 !hopper[facing=north]{Items:[{Slot:0b,id:"coal",count:2}]}'}, 460)
case("furnace into a hopper", 'hd\n\n!furnace{Items:[{Slot:2b,id:"iron_ingot",count:4}]}', {0: "1 1 0 s"}, 50)
case("hopper into a composter", '!composter\n\n!hopper[facing=down]{Items:[{Slot:0b,id:"cake",count:12}]}', {0: "1 1 0 s"}, 120)
case("hopper into a brewing stand", '!brewing_stand\n\n!hopper[facing=down]{Items:[{Slot:0b,id:"nether_wart",count:2}]}', {0: "1 1 0 s"}, 40)
case("double chest feeds", "!chest[type=left,facing=south]" + items(3, slot=20) + " !chest[type=right,facing=south]" + items(3, "dirt") + "\n\n. .", {}, 90, ["0 -1 0 hs", "0 -1 1 b"])
case("dropper line", ". !dropper[facing=east]" + items(4) + " De b", {0: "0 0 0 R", 6: "0 0 0 .", 12: ["0 0 0 R", "2 1 0 R"], 18: "0 0 0 .", 24: "0 0 0 R"}, 40)
case("dropper throws", ". !dropper[facing=east]" + items(4), pulse("0 0 0", 4), 40)
case("dropper elevator", "\n\n".join(["!dropper[facing=up]" + items(3)] + ["Du"] * 4 + ["b"]), {0: "1 0 0 R", 5: ["1 0 0 .", "1 1 0 R"], 10: ["1 1 0 .", "1 2 0 R"], 15: "1 3 0 R"}, 40)
for name, count in (("water_bucket", 1), ("lava_bucket", 1), ("bone_meal", 2), ("flint_and_steel", 1), ("tnt", 1), ("oak_boat", 1), ("minecart", 1), ("shears", 1), ("shulker_box", 1), ("armor_stand", 1), ("snowball", 2), ("arrow", 2), ("fire_charge", 1), ("wind_charge", 1), ("carved_pumpkin", 1), ("glowstone", 1), ("bucket", 1), ("honeycomb", 1)):
    case(f"dispenser with {name}", ". !dispenser[facing=east]" + items(count, name) + " .", {0: "0 0 0 R", 8: "0 0 0 .", 14: "0 0 0 R"}, 50)
case("dispenser fills a bucket", ". !dispenser[facing=east]" + items(2, "bucket") + " W s\n. . s .", pulse("0 0 0", 4), 20)
case("crafter crafts", '. !crafter[orientation=east_up]{Items:[{Slot:0b,id:"oak_log",count:3}]} . .', {0: "0 0 0 R", 8: "0 0 0 .", 14: "0 0 0 R"}, 40)
case("crafter into a chest", '. !crafter[orientation=east_up]{Items:[{Slot:0b,id:"oak_log",count:3}]} b\n. cs .\n. w .', {0: "0 0 0 R", 8: "0 0 0 .", 14: "0 0 0 R"}, 40)

# Fluids.
case("water on a floor", ". . . .", {0: "5 0 5 W", 60: "5 0 5 ."}, 130)
case("water finds a hole", ". . . .", {0: ["5 0 5 W", "8 -1 5 ."]}, 60)
case("water falls", ". . . .", {0: "5 6 5 W", 50: "5 6 5 ."}, 110)
case("water makes a source", "s s s s s\ns . . . s\ns s s s s", {0: ["1 0 1 W", "3 0 1 W"], 20: "1 0 1 G", 25: "1 0 1 .", }, 60)
case("water steps down", "s s s s\ns s s s\n\ns s\ns s", {0: "0 2 0 W"}, 70)
case("water in a stair", ". !oak_stairs[waterlogged=true] .\n. !oak_slab[waterlogged=true] .", {0: "0 0 2 s", 30: "1 0 0 !oak_stairs"}, 70)
case("water breaks things", "t w !rail !dandelion !torch !redstone_wire r1e", {0: "0 0 1 W"}, 60)
case("lava on a floor", ". . . .", {0: "5 0 5 V", 150: "5 0 5 ."}, 330)
case("lava falls", ". . . .", {0: "5 4 5 V"}, 200)
case("lava meets water", ". . . .", {0: "3 0 5 W", 30: "8 0 5 V"}, 160)
case("water meets lava", ". . . .", {0: "3 0 5 V", 100: "8 0 5 W"}, 180)
case("water on lava", "s s s\ns V s\ns s s", {0: "1 2 1 W"}, 40)
case("lava on water", "s s s\ns W s\ns s s", {0: "1 2 1 V"}, 100)
case("basalt", "s . !blue_ice\n. . .", {0: "0 -1 0 !soul_soil", 1: ["0 0 0 .", "1 -1 0 !soul_soil"], 2: "0 0 0 V"}, 60)
case("sponge", "W W W\nW . W\nW W W", {20: "1 0 1 !sponge"}, 50)
case("bubble column lifts", "!soul_sand s\n\nW s\n\nW s\n\nW s\n\nW s", {}, 60, ["fill <-1 1 -1> <1 4 1> glass keep", item("0.5 1.2 0.5")])
case("bubble column sinks", "!magma_block s\n\nW s\n\nW s\n\nW s\n\nW s", {}, 60, ["fill <-1 1 -1> <1 4 1> glass keep", item("0.5 4.2 0.5")])
case("kelp above water", "W\n\nW\n\nW", {10: "0 0 0 !kelp_plant", 20: "0 0 0 s"}, 50, ["fill <-1 0 -1> <1 2 1> glass keep"])
case("water moves items", ". . . .", {0: ["2 0 2 W", item("3.5 0.5 2.5"), item("4.2 0.5 3.1", "oak_log")]}, 80)
case("lava burns items", "V", {0: [item("0.5 2 0.5"), item("0.5 3 0.5", "netherite_ingot")]}, 60)

# Falling blocks.
for name in ("sand", "gravel", "anvil", "dragon_egg", "white_concrete_powder", "suspicious_sand"):
    case(f"{name} falls", f"s\n\ns\n\ns\n\n!{name}", {0: "0 2 0 .", 4: "0 1 0 ."}, 40)
case("sand column", "t\n\na\n\na\n\na\n\ns", {}, 30, ["0 0 0 s", "1 0 0 t"], )
case("sand column drops", "s\n\na\n\na\n\na\n\na", {0: "0 0 0 ."}, 40)
case("sand on a torch", "t . \n\n. .\n\n. .", {0: "0 3 0 a"}, 30)
case("sand on a slab", "!oak_slab\n\n.", {0: "0 4 0 a"}, 30)
case("sand on soul sand", "!soul_sand\n\n.", {0: "0 4 0 a"}, 30)
case("sand in water", "W W\n\n.", {20: "0 6 0 a", 30: "1 6 0 C"}, 70)
case("sand on wire", "w w w", {0: "1 4 0 a"}, 30)
case("scaffolding falls", "\n\n".join(["!scaffolding[distance=0]"] * 4), {0: "0 0 0 ."}, 40)
case("stalactite falls", "s", {0: "0 5 0 ."}, 40, ["setblock <0 5 0> stone", "setblock <0 4 0> pointed_dripstone[vertical_direction=down,thickness=tip]", "setblock <0 3 0> pointed_dripstone[vertical_direction=down,thickness=tip]"])
case("falling block entity", ". .", {0: ['summon falling_block <2.5 5 2.5> {BlockState:"minecraft:stone",Time:1}', 'summon falling_block <4.5 5 2.5> {BlockState:"minecraft:sand",Time:1,Motion:[0.2d,0.4d,0.1d]}']}, 50)

# Explosions.
case("tnt on stone", ". . .", {0: "summon tnt <5.5 2 5.5> {fuse:20}"}, 40)
case("tnt lit by redstone", ". T .", {0: "0 0 0 R"}, 100)
case("tnt under water", "W W W\nW W W\nW W W", {20: "summon tnt <1.5 0 1.5> {fuse:15}"}, 50)
case("tnt moves tnt", ". .", {0: ["summon tnt <5.5 0 5.5> {fuse:20}", "summon tnt <6.3 0 5.7> {fuse:50}", "summon tnt <5.5 0 3.9> {fuse:50}"]}, 70)
case("tnt chain", "T T T . . T", {0: "summon tnt <-0.5 0 0.5> {fuse:5}"}, 100)
case("tnt cannon", "O O O O O\nO W . . !oak_slab\nO O O O O", {20: ["summon tnt <2.5 0 1.5> {fuse:20}", "summon tnt <4.5 0.5 1.5> {fuse:40}"]}, 70)
case("tnt moves items", ". .", {0: ["summon tnt <5.5 0 5.5> {fuse:20}", "summon armor_stand <7.5 0 5.5>", "summon minecart <5.5 0 8.5>", "summon oak_boat <3.5 0 3.5>"]}, 60)
case("tnt moves sand", ". .", {0: ["summon tnt <5.5 1 5.5> {fuse:10}", "5 5 5 a", "6 5 5 a"]}, 40)

# Things that move.
case("items fall and slide", "!blue_ice I !packed_ice S H !soul_sand", {0: [item(f"{x}.5 {2 + x} 0.5", motion="0.1d,0d,0.02d") for x in range(6)]}, 80)
case("item bounces on slime", "S", {0: item("0.5 5 0.5")}, 80)
case("item slides on honey", "H\n\nH\n\nH\n\nH", {0: item("1.15 4 0.5", motion="-0.05d,0d,0d")}, 60)
case("items join", ". .", {0: [item("2.5 0 2.5"), item("2.9 0 2.5"), item("3.2 0 2.7", count=40), item("2.7 0 2.2", "dirt")]}, 60)
case("item on a hopper line", "he he b", {0: item("0.5 4 0.5", count=3)}, 60)
case("item in cobweb and powder snow", "!cobweb !powder_snow !sweet_berry_bush", {0: [item(f"{x}.5 3 0.5") for x in range(3)]}, 60)
RAIL = "= = = = = = = = = ="
case("cart rolls", RAIL, {0: "summon minecart <0.5 0.1 0.5> {Motion:[0.4d,0d,0d]}"}, 80)
case("cart down a slope", "s . . . . . . . . .\n\n!rail[shape=ascending_west]", {}, 1, )
CASES.pop()
case("cart down a hill", "s s s !rail[shape=ascending_west] = = = = =\n\ns s !rail[shape=ascending_west] . .\n\ns !rail[shape=ascending_west]\n\n=", {0: "summon minecart <0.5 3.1 0.5> {Motion:[0.1d,0d,0d]}"}, 100)
case("cart on powered rails", "= !powered_rail[shape=east_west] !powered_rail[shape=east_west] = = = = = s\nR R R", {0: "summon minecart <0.5 0.1 0.5> {Motion:[0.05d,0d,0d]}"}, 100)
case("cart brakes", "= = = !powered_rail[shape=east_west] !powered_rail[shape=east_west] = =", {0: "summon minecart <0.5 0.1 0.5> {Motion:[0.4d,0d,0d]}", 40: "3 0 1 R"}, 90)
case("cart around a corner", "= = = !rail[shape=south_west]\n. . . !rail[shape=north_south]\n. . . !rail[shape=north_south]\n. . . !rail[shape=north_south]", {0: "summon minecart <0.5 0.1 0.5> {Motion:[0.4d,0d,0d]}"}, 80)
case("cart presses a detector", "= = = !detector_rail[shape=east_west] = = =\n. . . w L", {0: "summon minecart <0.5 0.1 0.5> {Motion:[0.3d,0d,0d]}"}, 80)
case("cart lit by an activator", "= = !activator_rail[shape=east_west] = =\n. . R", {0: "summon tnt_minecart <0.5 0.1 0.5> {Motion:[0.3d,0d,0d]}"}, 120)
case("carts collide", RAIL, {0: ["summon minecart <0.5 0.1 0.5> {Motion:[0.4d,0d,0d]}", "summon minecart <6.5 0.1 0.5>"]}, 80)
case("cart off the rails", "= = =", {0: "summon minecart <0.5 0.1 0.5> {Motion:[0.4d,0d,0d]}"}, 60)
case("cart falls", ".", {0: "summon minecart <3.5 5 3.5> {Motion:[0.1d,0d,0d]}"}, 50)
case("hopper cart takes from a chest", "=\n\n!barrel" + items(5), {0: "summon hopper_minecart <0.5 0.1 0.5>"}, 50)
case("hopper cart fills a hopper", "=", {0: 'summon hopper_minecart <0.5 0.1 0.5> {Items:[{Slot:0b,id:"stone",count:6}]}'}, 60, ["0 -1 0 he"])
case("chest cart on a detector", "!detector_rail[shape=east_west] ce w w w w w", {0: 'summon chest_minecart <0.5 0.1 0.5> {Items:[{Slot:0b,id:"stone",count:64},{Slot:1b,id:"stone",count:64}]}'}, 30)
case("furnace cart", RAIL, {0: "summon furnace_minecart <0.5 0.1 0.5> {Fuel:100s,PushX:1d,PushZ:0d}"}, 80)
case("boat on water", "W W W W W W\nW W W W W W\nW W W W W W\nW W W W W W", {20: "summon oak_boat <2 1.5 2> {Motion:[0.2d,0d,0.05d],Rotation:[30f,0f]}"}, 90)
case("boat on ice", "I I I I I I I I I I", {0: "summon oak_boat <1 1 0.5> {Motion:[0.3d,0d,0d]}"}, 60)
case("boat falls", ".", {0: "summon oak_boat <5.5 6 5.5> {Motion:[0.1d,0d,0d]}"}, 60)
case("boat sinks up", "s", {30: "summon oak_boat <5.5 0.5 5.5>"}, 90, ["fill <2 0 2> <8 4 8> water"])
case("boats collide", ".", {0: ["summon oak_boat <3.5 0 3.5>", "summon oak_boat <4.3 0 3.8>"]}, 60)
case("orb and arrow", ".", {0: ["summon experience_orb <3.5 4 3.5> {Value:5s}", "summon arrow <3.5 6 6.5> {Motion:[0.3d,0.2d,0d]}"]}, 60)
case("thrown things", ".", {0: ["summon snowball <3.5 6 3.5> {Motion:[0.3d,0.2d,0d]}", "summon egg <3.5 6 5.5> {Motion:[0.3d,0.3d,0.1d]}", "summon ender_pearl <3.5 6 7.5> {Motion:[0.2d,0.5d,0d]}"]}, 60)

# Things that things press.
for name in ("stone_pressure_plate", "oak_pressure_plate", "light_weighted_pressure_plate", "heavy_weighted_pressure_plate"):
    case(f"{name} under items", f"!{name} w w w L", {0: item("0.5 1.5 0.5", count=20), 25: "kill @e[type=item,distance=..14]"}, 60)
    case(f"{name} under a stand", f"!{name} w w w L", {0: "summon armor_stand <0.5 1.5 0.5>"}, 30)
case("tripwire", "!tripwire_hook[facing=east] !tripwire !tripwire !tripwire_hook[facing=west]\nw . . L", {0: item("1.5 1.5 0.5"), 30: "kill @e[type=item,distance=..14]"}, 60)
case("arrow in a target", "A w w w w w w w\n", {0: "summon arrow <0.5 4 0.5> {Motion:[0d,-0.5d,0d]}"}, 60)
case("sculk sensor hears", "!sculk_sensor w w w w w w w\n. . . . . .", {5: "4 0 3 s", 60: "4 0 3 . destroy"}, 110)
case("sculk sensors call", "!sculk_sensor . . !sculk_sensor ce w w w", {5: "0 0 3 s"}, 60)
case("bell and lectern", ". !bell ce\n. !lectern ce w", pulse("0 0 0", 3), 12)

# Blocks that lean on others.
case("cane falls", "!sugar_cane W\n\n!sugar_cane\n\n!sugar_cane", {0: "0 0 0 ."}, 20, ["0 -1 0 a", "0 0 0 !sugar_cane", "0 1 0 !sugar_cane", "0 2 0 !sugar_cane"])
case("bamboo falls", "!bamboo\n\n!bamboo\n\n!bamboo", {0: "0 0 0 ."}, 20, ["0 -1 0 !dirt", "0 0 0 !bamboo", "0 1 0 !bamboo", "0 2 0 !bamboo"])
case("cactus breaks", "!cactus .\n\n!cactus .", {0: "1 1 0 s"}, 20, ["0 -1 0 a", "0 0 0 !cactus", "0 1 0 !cactus"])
case("leaves lose a log", "!oak_log !oak_leaves[distance=1] !oak_leaves[distance=2] !oak_leaves[distance=3] !oak_leaves[distance=4]", {0: "0 0 0 ."}, 30)
case("things fall off a wall", "s te !lever[face=wall,facing=east] .\n!ladder[facing=south] !vine[north=true] . .", {0: "0 0 0 . destroy"}, 20)
case("snow and carpet", "s s s\n\n!snow[layers=3] !white_carpet !stone_button[face=floor]", {0: ["0 0 0 .", "1 0 0 .", "2 0 0 ."]}, 20)
case("fences join", "f . f\n. . .\n!cobblestone_wall . !glass_pane", {0: "1 0 0 f", 3: "1 0 2 s", 6: "0 1 2 s", 9: "1 0 0 ."}, 15)
case("coral dries", "!tube_coral_block !brain_coral_fan", {}, 110)
case("grass under a block", "s", {0: "3 -1 3 !farmland", 2: "3 0 3 s", 4: "4 -1 3 !dirt_path", 6: "4 0 3 s"}, 20)
case("fire spreads not", "!netherrack\n\n!fire", {0: "0 0 0 ."}, 10)
case("chorus breaks", "!end_stone\n\n!chorus_plant[down=true,up=true]\n\n!chorus_plant[down=true,up=true]\n\n!chorus_flower", {0: "0 0 0 ."}, 20)
case("shulker box breaks", "!shulker_box" + items(3), {0: "0 0 0 . destroy"}, 20)
