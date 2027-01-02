"""Items, mobs and other entities in small surroundings, for `oracle.py entities`.

The hand-made cases give each thing one job. The random ones throw items, orbs, carts, boats and mobs
that cannot walk (`movement_speed` 0) into a few random blocks. Where a mob looks is chance, so the
rotation of living things is left out; what it does of its own accord is for `mob_habits.py`.
"""
import random

import arena
from cases import CASES, case, command, item, FLOOR

LIVING = ("armor_stand", "sheep", "cow", "pig", "chicken", "zombie", "skeleton", "villager", "allay", "slime", "creeper",
          "iron_golem", "cat", "horse", "spider", "blaze", "drowned", "cod", "bee", "strider", "snow_golem", "enderman", "goat")
arena.TURNING = tuple(name.replace('_', ' ').title() for name in LIVING)
arena.KEYS += ("Tags", "CustomName", "HurtTime", "Air", "TicksFrozen", "fall_distance", "active_effects", "InLove", "equipment",
               "Inventory", "VillagerData", "Xp", "FoodLevel", "Color", "Sheared", "Size", "Saddle", "IsBaby", "PickupDelay", "Value",
               "Count", "Tame", "CanPickUpLoot", "PersistenceRequired", "Glowing", "NoGravity", "Silent", "Invulnerable", "DisplayState",
               "DisplayOffset", "CustomDisplayTile", "Command", "TransferCooldown", "DuplicationCooldown", "drop_chances", "LeftHanded")
arena.EMPTY += ("0.0f", "300s", "-1s", "0.0d")

STILL = 'attributes:[{id:"minecraft:movement_speed",base:0d},{id:"minecraft:follow_range",base:0d}]'


def mob(kind, at, data="", motion="0d,0d,0d"):
    return f"summon {kind} <{at}> {{{STILL},Motion:[{motion}],PersistenceRequired:1b{',' + data if data else ''}}}"


def _hand():
    first = len(CASES)
    # Items.
    case("item rolls to a stop", ".", {0: [item(f"2.5 0 {z}.5", motion=f"{m}d,0d,0.03d") for z, m in ((1, .1), (4, .3), (7, .6))]}, 90)
    case("item thrown at a wall", ". . . . s\n. . . . s\n\n. . . . s\n. . . . s", {0: [item("0.5 1 0.5", motion="0.9d,0.2d,0.05d"), item("0.5 0.3 1.5", "feather", motion="2.5d,0d,0d")]}, 60)
    case("fast items fall", ".", {0: [item("5.5 11 5.5", motion="0.2d,-3.5d,0.1d"), item("3.1 11 3.1", motion="0d,-9d,0d")]}, 60)
    case("item on an edge", "s", {0: [item("1.1 1 0.5", motion="0.02d,0d,0d"), item("0.5 1 1.12"), item("1.13 2 0.5")]}, 80)
    case("items rest in still water", "W W W\nW W W\nW W W", {20: [item("1.5 3 1.5"), item("0.5 1 0.5", "feather"), item("2.5 0.2 2.5", count=5)]}, 130)
    case("item when water leaves", "s s s\ns W s\ns s s\n\n. . .\n. W .", {20: item("1.5 1.5 1.5"), 70: "1 1 1 .", 90: "1 0 1 ."}, 130)
    case("item when water comes", ". .", {0: item("3.5 0 3.5"), 60: "2 0 3 W", 110: "2 0 3 ."}, 160)
    case("item when its floor goes", "s\n\ns", {0: item("0.5 2 0.5"), 50: "0 1 0 .", 90: "0 0 0 ."}, 130)
    case("item when a block is put on it", ".", {0: [item("2.5 0 2.5"), item("5.9 0 5.5")], 50: ["2 0 2 s", "5 0 5 s"]}, 100)
    case("item boxed in", "s s s\ns . s\ns s s", {0: item("1.5 0 1.5"), 40: "1 0 1 s"}, 90)
    case("item rides a piston", "pe . . .\n. . . .", {0: [item("1.4 0 0.5"), item("1.5 1.5 0.5")], 40: "0 0 1 R", 60: "0 0 1 ."}, 100)
    case("item on a slime piston", "pu\n\nS", {0: item("0.5 2 0.5"), 50: "1 0 0 R", 70: "1 0 0 ."}, 130)
    case("item in lava", "s s s\ns V s\ns s s", {20: [item("1.5 2 1.5"), item("1.3 2.6 1.5", "netherite_sword"), item("1.6 3 1.4", "obsidian")]}, 110)
    case("item in fire and on magma", "!campfire !magma_block !cactus", {0: [item(f"{x}.5 2 0.5", count=2) for x in range(3)]}, 80)
    case("item gets old", ".", {0: ['summon item <2.5 0 2.5> {Item:{id:"stone",count:1},Motion:[0d,0d,0d],Age:5960s}', 'summon item <7.5 0 2.5> {Item:{id:"stone",count:1},Motion:[0d,0d,0d],Age:-32768s}']}, 80)
    case("item without gravity", ".", {0: 'summon item <2.5 4 2.5> {Item:{id:"stone",count:1},Motion:[0.1d,0.05d,0d],Age:0s,NoGravity:1b}'}, 80)
    case("items with tags join or not", ".", {0: ['summon item <2.5 0 2.5> {Item:{id:"stone",count:3},Motion:[0d,0d,0d],Age:0s,Tags:[a,b]}', 'summon item <2.7 0 2.5> {Item:{id:"stone",count:4},Motion:[0d,0d,0d],Age:9s,Tags:[c]}', 'summon item <6.5 0 2.5> {Item:{id:"stone",count:60},Motion:[0d,0d,0d],Age:0s}', 'summon item <6.7 0 2.5> {Item:{id:"stone",count:30},Motion:[0d,0d,0d],Age:0s}']}, 80)
    case("items that differ do not join", ".", {0: ['summon item <2.5 0 2.5> {Item:{id:"stone",count:1,components:{"minecraft:custom_name":"x"}},Motion:[0d,0d,0d],Age:0s}', item("2.6 0 2.5"), item("2.6 0 2.7", "iron_sword"), item("2.4 0 2.7", "iron_sword")]}, 80)
    case("item pulled by a hopper", "hd\n\n.", {0: [item("0.5 1.2 0.5", count=7), item("0.9 2 0.9", "dirt", 3)]}, 120)
    case("items on many floors", "!soul_sand !honey_block S I !blue_ice !dirt_path !farmland !oak_slab !white_carpet !daylight_detector", {0: [item(f"{x}.5 3 0.5", motion="0d,0d,0.06d") for x in range(10)]}, 100)
    case("item down a stair of water", "s s s s W\n\ns s s W\n\ns s W\n\ns W\n\nW", {30: item("0.5 5 0.5")}, 160)
    for at in range(4):
        case(f"item at a corner {at}", "s . s\n. . .\ns . s", {0: item(f"{1 + (.126 if at & 1 else .874)} 1.5 {1 + (.126 if at & 2 else .874)}", motion="0.04d,0d,-0.04d")}, 60)
    # Tags, names and what an entity carries, while it changes.
    case("tags come and go", ".", {0: [item("2.5 0 2.5"), mob("sheep", "6.5 0 6.5", "Tags:[one,two]")], 5: "tag @e[type=item,dx=13,dy=14,dz=13] add x", 8: "tag @e[type=sheep,dx=13,dy=14,dz=13] remove one", 9: "tag @e[dx=13,dy=14,dz=13,tag=two] add three", 12: "tag @e[type=item,dx=13,dy=14,dz=13] remove x", 15: "data merge entity @e[type=sheep,dx=13,dy=14,dz=13,limit=1] {Tags:[new]}", 18: "kill @e[tag=three,dx=13,dy=14,dz=13]", 20: "kill @e[tag=new,dx=13,dy=14,dz=13]"}, 50)
    case("equipment comes and goes", ".", {0: [mob("zombie", "3.5 0 3.5", "Silent:1b,IsBaby:0b"), mob("armor_stand", "7.5 0 3.5")], 5: ["item replace entity @e[type=zombie,dx=13,dy=14,dz=13] armor.head with iron_helmet", "item replace entity @e[type=armor_stand,dx=13,dy=14,dz=13] weapon.offhand with shield"], 10: "item replace entity @e[type=zombie,dx=13,dy=14,dz=13] weapon.mainhand with diamond_sword[damage=5]", 15: "item replace entity @e[type=zombie,dx=13,dy=14,dz=13] armor.head with air", 20: "data merge entity @e[type=zombie,dx=13,dy=14,dz=13,limit=1] {equipment:{feet:{id:leather_boots,count:1}}}", 25: "damage @e[type=zombie,dx=13,dy=14,dz=13,limit=1] 6 minecraft:generic"}, 60)
    case("villager data", ".", {0: mob("villager", "3.5 0 3.5", 'VillagerData:{profession:"minecraft:farmer",level:3,type:"minecraft:desert"},Xp:80,FoodLevel:5b,Inventory:[{id:"minecraft:bread",count:3}]'), 10: "data merge entity @e[type=villager,dx=13,dy=14,dz=13,limit=1] {VillagerData:{profession:\"minecraft:mason\",level:2,type:\"minecraft:snow\"}}", 20: "damage @e[type=villager,dx=13,dy=14,dz=13,limit=1] 4 minecraft:generic", 30: "data merge entity @e[type=villager,dx=13,dy=14,dz=13,limit=1] {Inventory:[{id:\"minecraft:wheat\",count:9}],Xp:3}"}, 60)
    case("allay data", ".", {0: mob("allay", "3.5 2 3.5", 'Inventory:[{id:"minecraft:stone",count:4}],DuplicationCooldown:500L,equipment:{mainhand:{id:"minecraft:stone",count:1}}'), 10: "damage @e[type=allay,dx=13,dy=14,dz=13,limit=1] 3 minecraft:generic", 20: "data merge entity @e[type=allay,dx=13,dy=14,dz=13,limit=1] {Inventory:[]}"}, 40)
    case("carts of all sorts", "= . = . = . = . =", {0: ['summon chest_minecart <0.5 0.1 0.5> {Items:[{Slot:4b,id:"stone",count:9}]}', 'summon hopper_minecart <2.5 0.1 0.5> {Enabled:0b,Items:[{Slot:1b,id:"dirt",count:2}]}', "summon furnace_minecart <4.5 0.1 0.5> {Fuel:200s,PushX:0d,PushZ:0d}", "summon tnt_minecart <6.5 0.1 0.5>", 'summon command_block_minecart <8.5 0.1 0.5> {Command:"say hi",TrackOutput:0b}'], 10: 'data merge entity @e[type=hopper_minecart,dx=13,dy=14,dz=13,limit=1] {Enabled:1b}', 20: 'data merge entity @e[type=chest_minecart,dx=13,dy=14,dz=13,limit=1] {Items:[{Slot:0b,id:"sand",count:1}]}', 30: 'data merge entity @e[type=furnace_minecart,dx=13,dy=14,dz=13,limit=1] {PushX:1d}'}, 60)
    case("cart with a block in it", "= = =", {0: 'summon minecart <0.5 0.1 0.5> {DisplayState:{Name:"minecraft:stone"},DisplayOffset:3,Motion:[0.2d,0d,0d]}', 15: "data merge entity @e[type=minecart,dx=13,dy=14,dz=13,limit=1] {DisplayOffset:9}"}, 40)
    case("cart breaks", "= = =", {0: ['summon chest_minecart <1.5 0.1 0.5> {Items:[{Slot:0b,id:"stone",count:9}]}'], 10: "kill @e[type=chest_minecart,dx=13,dy=14,dz=13]"}, 15)
    case("hopper cart sucks up items", "=", {0: ["summon hopper_minecart <0.5 0.1 0.5>"], 10: [item("0.5 1 0.5", count=5), item("0.6 1.5 0.5", "dirt")]}, 60)
    case("effects run out", ".", {0: [mob("cow", "3.5 0 3.5"), mob("zombie", "7.5 0 3.5")], 5: ["effect give @e[type=cow,dx=13,dy=14,dz=13] poison 5", "effect give @e[type=zombie,dx=13,dy=14,dz=13] regeneration 2 3", "effect give @e[type=cow,dx=13,dy=14,dz=13] levitation 1 4"], 40: "effect clear @e[type=zombie,dx=13,dy=14,dz=13]"}, 130)
    case("riders", ".", {0: [f'summon pig <3.5 3 3.5> {{{STILL},Motion:[0.1d,0d,0d],Passengers:[{{id:"minecraft:chicken",{STILL},Passengers:[{{id:"minecraft:item",Item:{{id:"stone",count:1}}}}]}}]}}'], 40: "kill @e[type=pig,dx=13,dy=14,dz=13]"}, 80)
    # Mobs that cannot walk, in many surroundings.
    kinds = ("sheep", "zombie", "chicken", "villager", "slime", "iron_golem", "allay", "cat")
    for kind in kinds:
        size = "Size:1" if kind == "slime" else ""
        case(f"{kind} falls", ".", {0: mob(kind, "5.5 9 5.5", size, "0.15d,0.1d,0.05d")}, 60)
        case(f"{kind} is pushed by water", ". . . . .", {0: ["1 0 5 W", mob(kind, "3.5 0 5.5", size)]}, 60)
        case(f"{kind} in still water", ".", {20: mob(kind, "5.5 3 5.5", size)}, 60, ["fill <3 0 3> <8 2 8> water"])
        case(f"{kind} on odd floors", ".", {0: [mob(kind, f"{x}.5 2.5 3.5", size, "0.1d,0d,0.1d") for x in (1, 5, 9)]}, 60, ["fill <0 0 1> <3 0 9> slime_block", "fill <4 0 1> <7 0 9> blue_ice", "fill <8 0 1> <11 0 9> honey_block"])
        case(f"{kind} in lava", ".", {20: mob(kind, "5.5 2 5.5", size)}, 50, ["fill <3 0 3> <8 1 8> lava"])
        case(f"{kind} is hit", ".", {0: mob(kind, "5.5 0 5.5", size), 20: [f"damage @e[type={kind},dx=13,dy=14,dz=13,limit=1] 2 minecraft:mob_attack at <2 0 2>"], 30: [f"damage @e[type={kind},dx=13,dy=14,dz=13,limit=1] 100 minecraft:generic"]}, 60)
    case("mobs push each other", ".", {0: [mob("sheep", "5.5 0 5.5"), mob("sheep", "5.8 0 5.6"), mob("cow", "5.3 0 5.9"), mob("zombie", "5.9 0 5.2")]}, 60)
    case("many push each other", ".", {0: [mob("pig", f"{5 + x * .3:.1f} 0 {5 + z * .3:.1f}") for x in range(4) for z in range(4)]}, 60)
    case("things stop arrows", ".", {0: [mob("cow", "6.5 0 5.5"), "summon armor_stand <6.5 0 9.5>"], 20: ["summon arrow <2.5 1 5.5> {Motion:[1.5d,0.1d,0d]}", "summon snowball <2.5 1 9.5> {Motion:[1.2d,0.1d,0d]}", "summon arrow <2.5 1 1.5> {Motion:[0.7d,0.3d,0.1d]}"]}, 70)
    case("mob suffocates", ".", {0: mob("cow", "5.5 0 5.5"), 20: ["5 1 5 s", "5 0 5 s"]}, 70)
    case("mob freezes", ".", {0: mob("cow", "5.5 3 5.5")}, 190, ["fill <4 0 4> <7 2 7> powder_snow"])
    case("mob under a cobweb", "!cobweb !cobweb\n!cobweb !cobweb\n\n!cobweb !cobweb\n!cobweb !cobweb", {0: mob("sheep", "1 3 1")}, 70)
    case("mob on a bubble column", ".", {30: mob("zombie", "4.5 1 4.5", "Silent:1b")}, 60, ["fill <3 0 3> <6 5 6> glass hollow", "fill <4 0 4> <5 0 5> soul_sand", "fill <4 1 4> <5 5 5> water"])
    case("mob on a plate", "!oak_pressure_plate w w w L", {0: mob("chicken", "0.5 1 0.5"), 40: "kill @e[type=chicken,dx=13,dy=14,dz=13]"}, 80)
    case("mob on a piston", "pu", {0: mob("cow", "0.5 1 0.5"), 30: "1 0 0 R", 45: "1 0 0 ."}, 80)
    case("baby grows", ".", {0: [mob("sheep", "3.5 0 3.5", "Age:-20,Color:3b"), mob("cow", "7.5 0 3.5", "Age:30")]}, 60)
    case("cow in love", ".", {0: mob("cow", "3.5 0 3.5", "InLove:40")}, 60)
    case("blast among mobs", ".", {0: [mob("cow", "4.5 0 5.5"), mob("zombie", "7.5 0 5.5"), mob("sheep", "5.5 0 9.5"), item("5.5 0 3.5")], 20: "summon tnt <5.5 0 5.5> {fuse:5}"}, 70)
    found = CASES[first:]
    del CASES[first:]
    return found


HAND = _hand()

BLOCKS = ("stone", "stone", "oak_slab", "oak_slab[type=top]", "oak_stairs", "oak_stairs[facing=east,half=top]", "slime_block", "honey_block", "blue_ice", "ice",
          "soul_sand", "cobweb", "white_carpet", "oak_fence", "cobblestone_wall", "iron_bars", "oak_trapdoor", "oak_trapdoor[open=true]", "hopper", "chest",
          "cactus", "magma_block", "campfire", "farmland", "dirt_path", "snow[layers=5]", "lantern", "end_rod", "white_bed", "scaffolding", "sweet_berry_bush",
          "ladder", "powder_snow", "stone_pressure_plate", "daylight_detector", "water", "water", "water", "lava", "oak_slab[waterlogged=true]", "anvil", "composter")


def scene(seed):
    rng = random.Random(f"entities {seed}")

    def spot(low=1, high=11, up=8):
        return f"{rng.uniform(low, high):.3f} {rng.uniform(0, up):.3f} {rng.uniform(low, high):.3f}"

    def motion(most):
        return ",".join(f"{rng.uniform(-most, most):.3f}d" for _ in range(3))

    place = [FLOOR]
    for _ in range(rng.randint(0, 30)):
        x, z = rng.randint(1, 10), rng.randint(1, 10)
        place.append(f"setblock ~{x + 2} ~{rng.choice((1, 1, 1, 2, 2, 3))} ~{z + 2} {rng.choice(BLOCKS)}")
    acts, sort = {}, rng.choice(("items", "items", "things", "mobs"))
    for _ in range(rng.randint(1, 5)):
        tick = rng.choice((0, 0, 0, 5, 30))
        kind = "items" if rng.random() < .3 else sort
        if kind == "items":
            what = item(spot(), rng.choice(("stone", "stone", "dirt", "feather", "netherite_ingot", "iron_sword")), 1, motion(rng.choice((.05, .3, 1.5))))
        elif kind == "things":
            what = rng.choice((f"summon experience_orb <{spot()}> {{Value:3s,Motion:[{motion(.3)}]}}",
                               f"summon arrow <{spot()}> {{Motion:[{motion(1)}]}}",
                               f"summon snowball <{spot()}> {{Motion:[{motion(.6)}]}}",
                               f"summon minecart <{spot()}> {{Motion:[{motion(.4)}]}}",
                               f"summon oak_boat <{spot()}> {{Motion:[{motion(.4)}]}}",
                               f"summon armor_stand <{spot()}> {{Motion:[{motion(.4)}]}}",
                               f"summon tnt <{spot()}> {{fuse:60,Motion:[{motion(.4)}]}}",
                               f'summon falling_block <{spot()}> {{BlockState:"minecraft:sand",Time:1,Motion:[{motion(.3)}]}}'))
        else:
            what = mob(rng.choice(("sheep", "cow", "zombie", "chicken", "villager", "iron_golem", "cat", "horse", "spider", "skeleton")), spot(), "", motion(.5))
        acts.setdefault(tick, []).append(command(what))
    for _ in range(rng.randint(0, 2)):
        acts.setdefault(rng.choice((20, 45, 60)), []).append(
            f"setblock ~{rng.randint(3, 12)} ~{rng.choice((0, 1, 1))} ~{rng.randint(3, 12)} {rng.choice(('air', 'water', 'stone'))}")
    return {"name": f"scene {seed} {sort}", "ticks": 90, "place": place, "acts": acts}


def scenes(seed, count):
    return [scene(number) for number in range(seed, seed + count)]
