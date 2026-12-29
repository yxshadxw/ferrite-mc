"""Extra 1.17.1 integration fixture for check_world_upgrade.py (--rich-117).

The player is a synthetic local test identity. nbtlib is needed only for this
fixture. The server harness supplies previously accepted EULA files.
"""
import hashlib
import re
import struct
import uuid


COMMANDS = """
setworldspawn 0 72 0
forceload add 0 0
setblock 1 70 1 minecraft:chest{Items:[{Slot:0b,id:"minecraft:apple",Count:3b},{Slot:1b,id:"minecraft:diamond_sword",Count:1b,tag:{Enchantments:[{id:"minecraft:sharpness",lvl:3s}],display:{Name:'{"text":"Forge"}'}}},{Slot:2b,id:"minecraft:written_book",Count:1b,tag:{author:"Demo",title:"Test",pages:['{"text":"First"}','{"text":"Second"}']}},{Slot:3b,id:"minecraft:bundle",Count:1b,tag:{Items:[{id:"minecraft:arrow",Count:12b}]}},{Slot:4b,id:"minecraft:blue_shulker_box",Count:1b,tag:{BlockEntityTag:{id:"minecraft:shulker_box",Items:[{id:"minecraft:gold_ingot",Slot:0b,Count:7b}]}}}]}
summon minecraft:armor_stand 2 71 2 {NoGravity:1b,Tags:["test"]}
summon minecraft:pig 5 71 5 {NoGravity:1b,NoAI:1b,PersistenceRequired:1b,Passengers:[{id:"minecraft:chicken",NoAI:1b,PersistenceRequired:1b}]}
summon minecraft:villager 3 71 3 {NoGravity:1b,NoAI:1b,PersistenceRequired:1b,VillagerData:{type:"minecraft:plains",profession:"minecraft:farmer",level:2},Offers:{Recipes:[{buy:{id:"minecraft:wheat",Count:5b},sell:{id:"minecraft:emerald",Count:1b},maxUses:8}]}}
scoreboard objectives add upgrade dummy
scoreboard players set Test upgrade 5
execute in minecraft:the_nether run forceload add 0 0
execute in minecraft:the_end run forceload add 0 0
locate village
""".strip()


def populate(run, source):
    import nbtlib

    log = run(COMMANDS)
    village = re.search(r"nearest village is at \[(-?\d+), ~, (-?\d+)\]", log)
    if not village:
        raise RuntimeError("village not located")
    run(f"forceload add {village[1]} {village[2]}\n"
        "execute in minecraft:the_nether run setblock 1 71 1 minecraft:diamond_block\n"
        "execute in minecraft:the_end run setblock 1 71 1 minecraft:gold_block")
    uid = uuid.UUID(bytes=hashlib.md5(b"OfflinePlayer:TrialMiner").digest(), version=3)
    player = nbtlib.parse_nbt(
        '{DataVersion:2730,Pos:[2.5d,71.0d,1.5d],Rotation:[0.0f,0.0f],'
        'Dimension:"minecraft:overworld",playerGameType:1,Health:20.0f,'
        'Inventory:[{id:"minecraft:apple",Count:7b,Slot:0b}],SelectedItemSlot:0,'
        'ActiveEffects:[{Id:1b,Duration:12000,Amplifier:2b,ShowParticles:1b,Ambient:0b}]}')
    player["UUID"] = nbtlib.IntArray(struct.unpack(">4i", uid.bytes))
    folder = source / "playerdata"
    folder.mkdir(exist_ok=True)
    nbtlib.File(player).save(folder / f"{uid}.dat", gzipped=True)
