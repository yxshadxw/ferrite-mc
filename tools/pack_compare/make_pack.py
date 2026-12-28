#!/usr/bin/env python3
"""Writes a data pack that adds and changes entries of every kind Ferrite reads from packs.

    python3 tools/pack_compare/make_pack.py <world>/datapacks/compare [--broken]

All content is made up here; none of it comes from the game. `--broken` adds files that cannot be
used, and `second` in place of `compare` as the last folder name writes the pack that `/reload` is
tried with.
"""
import json
import pathlib
import sys


def text(value):
    return {"text": value}


FIRST = {
    "test/enchantment/zeal": {
        "description": text("Zeal"),
        "supported_items": "#minecraft:enchantable/sharp_weapon",
        "weight": 5,
        "max_level": 3,
        "min_cost": {"base": 5, "per_level_above_first": 8},
        "max_cost": {"base": 25, "per_level_above_first": 8},
        "anvil_cost": 2,
        "slots": ["mainhand"],
        "effects": {
            "minecraft:damage": [
                {"effect": {"type": "minecraft:add",
                            "value": {"type": "minecraft:linear", "base": 1.0,
                                      "per_level_above_first": 0.5}}}
            ]
        },
    },
    "test/damage_type/zap": {"message_id": "zap", "scaling": "never", "exhaustion": 0.5},
    "test/painting_variant/big": {
        "asset_id": "test:big", "width": 5, "height": 3,
        "title": text("Big"), "author": ["by ", {"text": "nobody", "color": "red"}],
    },
    "minecraft/painting_variant/alban": {"asset_id": "test:alban", "width": 2, "height": 1},
    "test/wolf_variant/mint": {
        "assets": {"wild": "test:entity/wolf/mint", "tame": "test:entity/wolf/mint_tame",
                   "angry": "test:entity/wolf/mint_angry"},
        "baby_assets": {"wild": "test:entity/wolf/mint_baby",
                        "tame": "test:entity/wolf/mint_tame_baby",
                        "angry": "test:entity/wolf/mint_angry_baby"},
        "spawn_conditions": [
            {"priority": 9, "condition": {"type": "minecraft:biome", "biomes": "test:mint_field"}}],
    },
    "test/cat_variant/mint": {
        "asset_id": "test:entity/cat/mint", "baby_asset_id": "test:entity/cat/mint_baby",
        "spawn_conditions": [{"priority": 0}],
    },
    "test/pig_variant/mint": {
        "asset_id": "test:entity/pig/mint", "baby_asset_id": "test:entity/pig/mint_baby",
        "model": "cold", "spawn_conditions": [],
    },
    "test/jukebox_song/hum": {
        "sound_event": {"sound_id": "test:hum"}, "description": text("Hum"),
        "length_in_seconds": 12.5, "comparator_output": 7,
    },
    "test/instrument/kazoo": {
        "sound_event": "minecraft:block.note_block.bit", "use_duration": 2.5, "range": 32.0,
        "description": text("Kazoo"),
    },
    "test/banner_pattern/dot": {"asset_id": "test:dot", "translation_key": "test.dot"},
    "test/trim_material/mint": {"palette_id": "test:mint", "description": text("Mint")},
    "test/trim_pattern/plain": {"asset_id": "test:plain", "description": text("Plain")},
    "test/chat_type/shout": {
        "chat": {"translation_key": "%s! %s", "parameters": ["sender", "content"],
                 "style": {"bold": True}},
        "narration": {"translation_key": "%s says %s", "parameters": ["sender", "content"]},
    },
    "test/dialog/hello": {
        "type": "minecraft:notice", "title": text("Hello"),
        "body": [{"type": "minecraft:plain_message", "contents": ["a", text("b")], "width": 150}],
    },
    "test/dimension_type/low": {
        "ambient_light": 0.25, "coordinate_scale": 2.0, "has_ceiling": False,
        "has_ender_dragon_fight": False, "has_skylight": True, "height": 128,
        "infiniburn": "#minecraft:infiniburn_overworld", "logical_height": 128, "min_y": 0,
        "monster_spawn_block_light_limit": 0, "monster_spawn_light_level": 7,
        "attributes": {"minecraft:visual/sky_color": "#66ddaa",
                       "minecraft:gameplay/respawn_anchor_works": True},
    },
    "test/worldgen/biome/mint_field": {
        "has_precipitation": True, "temperature": 0.6, "downfall": 0.4,
        "effects": {"water_color": "#33ddaa", "grass_color": "#66ffbb"},
        "attributes": {
            "minecraft:visual/sky_color": "#88eecc",
            "minecraft:gameplay/creature_world_gen_spawn_probability": 0.2,
            "minecraft:gameplay/natural_mob_spawns": {"modifier": "overlay", "argument": {
                "spawn_costs": {}, "spawns_by_category": {
                    "creature": [{"type": "minecraft:rabbit", "count": 2, "weight": 5}]}}},
        },
        "carvers": [], "features": [],
    },
    "minecraft/tags/painting_variant/placeable": {"values": ["test:big"]},
    "minecraft/tags/enchantment/in_enchanting_table": {"values": ["test:zeal"]},
    "minecraft/tags/damage_type/bypasses_armor": {"values": ["test:zap"]},
    "test/tags/item/shiny": {"values": ["#minecraft:swords", "minecraft:gold_ingot"]},
    "test/tags/block/soft": {"values": ["minecraft:dirt", {"id": "test:none", "required": False}]},
    "test/tags/worldgen/biome/minty": {"values": ["test:mint_field", "minecraft:plains"]},
    "test/recipe/stick": {
        "type": "minecraft:crafting_shapeless", "ingredients": ["#test:shiny"],
        "result": {"id": "minecraft:stick", "count": 3},
    },
    "minecraft/loot_table/blocks/dirt": {
        "type": "minecraft:block", "pools": [{"rolls": 1, "entries": [
            {"type": "minecraft:item", "name": "minecraft:diamond"}]}],
    },
    "test/advancement/root": {
        "display": {"icon": {"id": "minecraft:stick"}, "title": text("Start"),
                    "description": text("Begin"), "background": "minecraft:block/dirt"},
        "criteria": {"go": {"trigger": "minecraft:tick"}},
    },
}

# What `/reload` finds: new tags, a new recipe, and a registry entry that must wait for a restart.
SECOND = {
    "test/tags/item/shiny": {"replace": True, "values": ["minecraft:emerald"]},
    "test/tags/enchantment/fine": {"values": ["test:zeal", "minecraft:sharpness"]},
    "test/recipe/bowl": {
        "type": "minecraft:crafting_shapeless", "ingredients": ["minecraft:emerald"],
        "result": {"id": "minecraft:bowl"},
    },
    "test/damage_type/late": {"message_id": "late", "scaling": "never", "exhaustion": 0.0},
}


def main():
    root = pathlib.Path(sys.argv[1])
    files = SECOND if root.name == "second" else FIRST
    root.mkdir(parents=True, exist_ok=True)
    meta = {"pack": {"description": "compare", "min_format": 121, "max_format": 121}}
    (root / "pack.mcmeta").write_text(json.dumps(meta))
    for name, value in files.items():
        path = root / "data" / f"{name}.json"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps(value))
    if "--broken" in sys.argv:
        for name, content in {
            "test/recipe/broken": "{",
            "test/tags/item/broken": '{"values":["test:nothing"]}',
        }.items():
            path = root / "data" / f"{name}.json"
            path.write_text(content)


main()
