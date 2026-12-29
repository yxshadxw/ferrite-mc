//! Ids and layouts in statistics, advancements, scoreboards and other saved data.
use super::{block_id, item_id, message, value::*};
use ferrite_nbt::{Compound, List, Tag};

fn entity_id(id: &str, v: i32) -> String {
    match path(id) {
        "zombie_pigman" if v < 2566 => "minecraft:zombified_piglin".into(),
        _ => id.into(),
    }
}
/// The new key of one statistic, such as `minecraft:used` / `minecraft:scute`.
pub fn stat(kind: &str, id: &str, v: i32) -> String {
    match path(kind) {
        "custom" if v < 2724 && path(id) == "play_one_minute" => "minecraft:play_time".into(),
        "mined" => block_id(id, v).map_or_else(|| id.into(), minecraft),
        "used" | "crafted" | "broken" | "picked_up" | "dropped" => {
            item_id(id, v).unwrap_or_else(|| id.into())
        }
        "killed" | "killed_by" => entity_id(id, v),
        _ => id.into(),
    }
}
/// Scoreboard criteria write both ids with a dot: `minecraft.used:minecraft.scute`.
fn criterion(name: &str, v: i32) -> Option<String> {
    let (kind, id) = name.split_once(':')?;
    let new = stat(&kind.replacen('.', ":", 1), &id.replacen('.', ":", 1), v);
    Some(format!("{kind}:{}", new.replacen(':', ".", 1)))
}
pub fn recipe(id: &str, v: i32) -> Option<&'static str> {
    Some(match path(id) {
        "sugar" if v < 2200 => "sugar_from_sugar_cane",
        "chiseled_stone_bricks_stone_from_stonecutting" => {
            "chiseled_stone_bricks_from_stone_stonecutting"
        }
        "end_stone_brick_slab_from_end_stone_brick_stonecutting" => {
            "end_stone_brick_slab_from_end_stone_bricks_stonecutting"
        }
        "end_stone_brick_stairs_from_end_stone_brick_stonecutting" => {
            "end_stone_brick_stairs_from_end_stone_bricks_stonecutting"
        }
        "end_stone_brick_wall_from_end_stone_brick_stonecutting" => {
            "end_stone_brick_wall_from_end_stone_bricks_stonecutting"
        }
        "mossy_stone_brick_slab_from_mossy_stone_brick_stonecutting" => {
            "mossy_stone_brick_slab_from_mossy_stone_bricks_stonecutting"
        }
        "mossy_stone_brick_stairs_from_mossy_stone_brick_stonecutting" => {
            "mossy_stone_brick_stairs_from_mossy_stone_bricks_stonecutting"
        }
        "mossy_stone_brick_wall_from_mossy_stone_brick_stonecutting" => {
            "mossy_stone_brick_wall_from_mossy_stone_bricks_stonecutting"
        }
        "prismarine_brick_slab_from_prismarine_stonecutting" => {
            "prismarine_brick_slab_from_prismarine_bricks_stonecutting"
        }
        "prismarine_brick_stairs_from_prismarine_stonecutting" => {
            "prismarine_brick_stairs_from_prismarine_bricks_stonecutting"
        }
        "quartz_slab_from_stonecutting" => "quartz_slab_from_quartz_block_stonecutting",
        "stone_brick_walls_from_stone_stonecutting" => "stone_brick_wall_from_stone_stonecutting",
        _ => return None,
    })
}
pub fn advancement(id: &str, v: i32) -> String {
    match path(id) {
        "recipes/misc/composter" if v < 2566 => {
            return "minecraft:recipes/decorations/composter".into();
        }
        "nether/use_lodestone" => return "minecraft:adventure/use_lodestone".into(),
        _ => {}
    }
    if let Some((folder, name)) = path(id).rsplit_once('/')
        && folder.starts_with("recipes")
        && let Some(new) = recipe(name, v)
    {
        return format!("minecraft:{folder}/{new}");
    }
    id.into()
}
/// Biomes that 1.18 merged or renamed.
fn biome(id: &str) -> Option<&'static str> {
    Some(match path(id) {
        "badlands_plateau" | "modified_badlands_plateau" => "badlands",
        "bamboo_jungle_hills" => "bamboo_jungle",
        "birch_forest_hills" => "birch_forest",
        "dark_forest_hills" => "dark_forest",
        "desert_hills" | "desert_lakes" => "desert",
        "giant_spruce_taiga" | "giant_spruce_taiga_hills" => "old_growth_spruce_taiga",
        "giant_tree_taiga" | "giant_tree_taiga_hills" => "old_growth_pine_taiga",
        "gravelly_mountains" | "modified_gravelly_mountains" => "windswept_gravelly_hills",
        "jungle_edge" | "modified_jungle_edge" => "sparse_jungle",
        "jungle_hills" | "modified_jungle" => "jungle",
        "mountains" | "mountain_edge" => "windswept_hills",
        "mushroom_field_shore" => "mushroom_fields",
        "shattered_savanna" | "shattered_savanna_plateau" => "windswept_savanna",
        "snowy_mountains" | "snowy_tundra" => "snowy_plains",
        "snowy_taiga_hills" | "snowy_taiga_mountains" => "snowy_taiga",
        "stone_shore" => "stony_shore",
        "swamp_hills" => "swamp",
        "taiga_hills" | "taiga_mountains" => "taiga",
        "tall_birch_forest" | "tall_birch_hills" => "old_growth_birch_forest",
        "wooded_badlands_plateau" | "modified_wooded_badlands_plateau" => "wooded_badlands",
        "wooded_hills" => "forest",
        "wooded_mountains" => "windswept_forest",
        "deep_warm_ocean" => "warm_ocean",
        _ => return None,
    })
}
/// The new name of a criterion of `advancement`.
pub fn criterion_of(advancement: &str, name: &str, v: i32) -> String {
    match path(advancement) {
        "adventure/adventuring_time" if v < 2860 => {
            biome(name).map_or_else(|| name.into(), minecraft)
        }
        "adventure/kill_a_mob" | "adventure/kill_all_mobs" | "husbandry/bred_all_animals" => {
            entity_id(name, v)
        }
        "husbandry/complete_catalogue" if v < 3105 => name
            .strip_prefix("textures/entity/cat/")
            .and_then(|n| n.strip_suffix(".png"))
            .map_or_else(|| name.into(), minecraft),
        _ => name.into(),
    }
}
pub fn recipe_book(c: &mut Compound, v: i32) {
    let Some(book) = compound_mut(c, "recipeBook") else {
        return;
    };
    for k in ["recipes", "toBeDisplayed"] {
        if let Some(Tag::List(List::String(ids))) = book.get_mut(k) {
            for id in ids {
                if let Some(new) = recipe(id, v) {
                    *id = minecraft(new);
                }
            }
        }
    }
}
/// `folder` is `stats` or `advancements`. Unknown content is kept.
pub fn json(folder: &str, root: serde_json::Value, v: i32) -> serde_json::Value {
    use serde_json::{Map, Value};
    let Value::Object(root) = root else {
        return root;
    };
    let mut out = Map::new();
    for (key, value) in root {
        let (key, value) = match value {
            Value::Object(kinds) if folder == "stats" && key == "stats" => {
                let kinds = kinds.into_iter().map(|(kind, value)| {
                    let value = match value {
                        Value::Object(ids) => ids
                            .into_iter()
                            .map(|(id, n)| (stat(&kind, &id, v), n))
                            .collect(),
                        value => value,
                    };
                    (kind, value)
                });
                (key, kinds.collect())
            }
            Value::Object(mut done) if folder == "advancements" => {
                if let Some(Value::Object(old)) = done.get_mut("criteria") {
                    *old = std::mem::take(old)
                        .into_iter()
                        .map(|(name, when)| (criterion_of(&key, &name, v), when))
                        .collect();
                }
                (advancement(&key, v), Value::Object(done))
            }
            value => (key, value),
        };
        out.insert(key, value);
    }
    Value::Object(out)
}

pub fn scoreboard(d: &mut Compound, v: i32) {
    if v < 3578
        && let Some(slots) = compound_mut(d, "DisplaySlots")
    {
        *slots = std::mem::take(slots)
            .into_iter()
            .map(|(k, objective)| {
                let new = match k.strip_prefix("slot_").and_then(|n| n.parse().ok()) {
                    Some(0) => "list".into(),
                    Some(1) => "sidebar".into(),
                    Some(2) => "below_name".into(),
                    Some(n @ 3..=18) => format!("sidebar.team.{}", TEAMS[n as usize - 3]),
                    _ => k,
                };
                (new, objective)
            })
            .collect();
    }
    for o in entries_mut(d, "Objectives") {
        if let Some(new) = criterion(text(o, "CriteriaName"), v) {
            o.insert("CriteriaName".into(), new.into());
        }
        if v < 4325 {
            message::field(o, "DisplayName");
        }
    }
    if v < 4325 {
        for t in entries_mut(d, "Teams") {
            for k in ["DisplayName", "MemberNamePrefix", "MemberNameSuffix"] {
                message::field(t, k);
            }
        }
        for s in entries_mut(d, "PlayerScores") {
            message::field(s, "display");
        }
    }
}
const TEAMS: [&str; 16] = [
    "black",
    "dark_blue",
    "dark_green",
    "dark_aqua",
    "dark_red",
    "dark_purple",
    "gold",
    "gray",
    "dark_gray",
    "blue",
    "green",
    "aqua",
    "red",
    "light_purple",
    "yellow",
    "white",
];
pub fn map(d: &mut Compound, v: i32) {
    if v < 2566
        && let Some(name) = get_int(d, "dimension").and_then(super::dimension)
    {
        d.insert("dimension".into(), name.into());
    }
    if v < 3837 {
        for m in entries_mut(d, "banners") {
            position(m, "Pos", "pos");
            renames(m, &[("Color", "color"), ("Name", "name")]);
        }
        for m in entries_mut(d, "frames") {
            position(m, "Pos", "pos");
            renames(m, &[("Rotation", "rotation"), ("EntityId", "entity_id")]);
        }
    }
    if v < 4325 {
        for m in entries_mut(d, "banners") {
            message::field(m, "name");
        }
    }
}
pub fn raids(d: &mut Compound, v: i32) {
    if v >= 4325 {
        return;
    }
    renames(
        d,
        &[
            ("Raids", "raids"),
            ("NextAvailableID", "next_id"),
            ("Tick", "tick"),
        ],
    );
    for r in entries_mut(d, "raids") {
        if v < 2566
            && let Some(heroes) = take_entries(r, "HeroesOfTheVillage")
        {
            let ids = heroes.into_iter().filter_map(|mut h| {
                join_uuid(&mut h, "UUIDMost", "UUIDLeast", "id");
                match h.shift_remove("id") {
                    Some(Tag::IntArray(id)) => Some(id),
                    _ => None,
                }
            });
            let ids = Tag::List(List::IntArray(ids.collect()));
            r.insert("HeroesOfTheVillage".into(), ids);
        }
        flat_position(r, ["CX", "CY", "CZ"], "center");
        renames(
            r,
            &[
                ("Id", "id"),
                ("Started", "started"),
                ("Active", "active"),
                ("TicksActive", "ticks_active"),
                ("BadOmenLevel", "raid_omen_level"),
                ("GroupsSpawned", "groups_spawned"),
                ("PreRaidTicks", "cooldown_ticks"),
                ("PostRaidTicks", "post_raid_ticks"),
                ("TotalHealth", "total_health"),
                ("NumGroups", "group_count"),
                ("Status", "status"),
                ("HeroesOfTheVillage", "heroes_of_the_village"),
            ],
        );
    }
}
pub fn tickets(d: &mut Compound, v: i32) {
    if v < 4325
        && let Some(Tag::LongArray(ids)) = d.get("Forced")
    {
        let list = ids
            .iter()
            .map(|id| {
                make([
                    ("type", "minecraft:forced".into()),
                    ("level", 31.into()),
                    ("ticks_left", 0i64.into()),
                    (
                        "chunk_pos",
                        Tag::IntArray(vec![*id as i32, (*id >> 32) as i32]),
                    ),
                ])
            })
            .collect();
        d.shift_remove("Forced");
        d.insert("tickets".into(), compounds(list));
    }
}
pub fn random_sequences(d: &mut Compound, v: i32) {
    if v < 3578 && !d.is_empty() {
        let old = std::mem::take(d);
        d.insert("sequences".into(), old.into());
    }
}
/// Points of interest. Dropping `Valid` makes the game scan the section again.
pub fn points(c: &mut Compound, v: i32) {
    let Some(sections) = compound_mut(c, "Sections") else {
        return;
    };
    for (_, s) in sections.iter_mut() {
        let Tag::Compound(s) = s else { continue };
        if v < 2225 {
            s.shift_remove("Valid");
        }
        if v < 3105
            && let Some(mut list) = take_entries(s, "Records")
        {
            list.retain(|r| !matches!(path(text(r, "type")), "unemployed" | "nitwit"));
            s.insert("Records".into(), compounds(list));
        }
    }
}
pub fn dragon_fight(d: &mut Compound) {
    join_uuid(d, "DragonUUIDMost", "DragonUUIDLeast", "dragon_uuid");
    // The official converter leaves a compound position, which the game cannot read.
    position(d, "ExitPortalLocation", "exit_portal_location");
    renames(
        d,
        &[
            ("Gateways", "gateways"),
            ("DragonKilled", "dragon_killed"),
            ("PreviouslyKilled", "previously_killed"),
            ("NeedsStateScanning", "needs_state_scanning"),
            ("ExitPortalLocation", "exit_portal_location"),
            ("Dragon", "dragon_uuid"),
        ],
    );
    if flag(d, "IsRespawning") {
        d.insert("respawn_stage".into(), "start".into());
        d.insert("respawn_time".into(), 0.into());
    }
    d.shift_remove("IsRespawning");
}
pub fn scheduled_events(events: &mut [Compound]) {
    for e in events {
        renames(
            e,
            &[
                ("Name", "id"),
                ("TriggerTime", "trigger_time"),
                ("Callback", "callback"),
            ],
        );
        if let Some(c) = compound_mut(e, "callback") {
            renames(c, &[("Type", "type"), ("Name", "id")]);
        }
    }
}
pub fn boss_bars(bars: &mut Compound, v: i32) {
    for (_, bar) in bars.iter_mut() {
        let Tag::Compound(bar) = bar else { continue };
        if v < 4325 {
            message::field(bar, "Name");
        }
        if v < 2566
            && let Some(players) = take_entries(bar, "Players")
        {
            let ids = players
                .iter()
                .filter_map(|p| match (p.get("M")?, p.get("L")?) {
                    (Tag::Long(m), Tag::Long(l)) => match halves(*m, *l) {
                        Tag::IntArray(id) => Some(id),
                        _ => None,
                    },
                    _ => None,
                })
                .collect();
            bar.insert("Players".into(), Tag::List(List::IntArray(ids)));
        }
    }
}
/// Saved data below `data`, by its 26.3 name.
pub fn saved(name: &str, d: &mut Compound, v: i32) {
    match name {
        "raids" => raids(d, v),
        "chunk_tickets" => tickets(d, v),
        "scoreboard" => scoreboard(d, v),
        "random_sequences" => random_sequences(d, v),
        _ if name.starts_with("map") => map(d, v),
        _ => {}
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn renamed_statistics_and_advancements() {
        let old = serde_json::json!({"stats":{"minecraft:used":{"minecraft:scute":2,"mod:x":1},
            "minecraft:custom":{"minecraft:play_one_minute":9}},"DataVersion":1519});
        assert_eq!(
            json("stats", old.clone(), 1519),
            serde_json::json!({"stats":{"minecraft:used":{"minecraft:turtle_scute":2,"mod:x":1},
                "minecraft:custom":{"minecraft:play_time":9}},"DataVersion":1519})
        );
        assert_eq!(json("stats", old.clone(), 4903), old);
        let old = serde_json::json!({"minecraft:adventure/adventuring_time":
            {"criteria":{"minecraft:mountains":"a"},"done":false},
            "minecraft:recipes/misc/sugar":{"done":true}});
        assert_eq!(
            json("advancements", old, 1519),
            serde_json::json!({"minecraft:adventure/adventuring_time":
                {"criteria":{"minecraft:windswept_hills":"a"},"done":false},
                "minecraft:recipes/misc/sugar_from_sugar_cane":{"done":true}})
        );
    }
}
