//! Block entities, in chunks, structures and items.
use super::{effect, item, message, value::*, visit_children};
use crate::upgrade::fixes::Issues;
use ferrite_nbt::{Compound, Tag};

const PATTERNS: &[(&str, &str)] = &[
    ("b", "base"),
    ("bl", "square_bottom_left"),
    ("br", "square_bottom_right"),
    ("tl", "square_top_left"),
    ("tr", "square_top_right"),
    ("bs", "stripe_bottom"),
    ("ts", "stripe_top"),
    ("ls", "stripe_left"),
    ("rs", "stripe_right"),
    ("cs", "stripe_center"),
    ("ms", "stripe_middle"),
    ("drs", "stripe_downright"),
    ("dls", "stripe_downleft"),
    ("ss", "small_stripes"),
    ("cr", "cross"),
    ("sc", "straight_cross"),
    ("bt", "triangle_bottom"),
    ("tt", "triangle_top"),
    ("bts", "triangles_bottom"),
    ("tts", "triangles_top"),
    ("ld", "diagonal_left"),
    ("rd", "diagonal_up_right"),
    ("lud", "diagonal_up_left"),
    ("rud", "diagonal_right"),
    ("mc", "circle"),
    ("mr", "rhombus"),
    ("vh", "half_vertical"),
    ("hh", "half_horizontal"),
    ("vhr", "half_vertical_right"),
    ("hhb", "half_horizontal_bottom"),
    ("bo", "border"),
    ("cbo", "curly_border"),
    ("gra", "gradient"),
    ("gru", "gradient_up"),
    ("bri", "bricks"),
    ("glb", "globe"),
    ("cre", "creeper"),
    ("sku", "skull"),
    ("flo", "flower"),
    ("moj", "mojang"),
    ("pig", "piglin"),
];

pub fn block_entity(c: &mut Compound, v: i32, issues: &mut Issues) {
    let full = text(c, "id").to_owned();
    if full.contains(':') && !full.starts_with("minecraft:") {
        issues.add("custom id", &full);
        return;
    }
    let id = path(&full).to_owned();
    // Spawner data must be wrapped only after its entities are converted.
    visit_children(c, v, issues);
    if v < 1952 {
        loot_table(c);
    }
    if v < 4080
        && let Some(Tag::String(key)) = c.get("Lock")
    {
        let new = item::lock(key);
        let empty = key.is_empty();
        c.shift_remove("Lock");
        if !empty {
            c.insert("lock".into(), new.into());
        }
    }
    if v < 4325 {
        message::field(c, "CustomName");
        if id == "command_block" {
            message::field(c, "LastOutput");
        }
        if id == "skull" {
            message::field(c, "custom_name");
        }
    }
    match id.as_str() {
        "banner" if v < 3837 => banner(c),
        "skull" if v < 3837 => skull(c),
        "beacon" if v < 3578 => {
            for (from, to) in [
                ("Primary", "primary_effect"),
                ("Secondary", "secondary_effect"),
            ] {
                if let Some(n) = get_int(c, from) {
                    c.shift_remove(from);
                    if let Some(name) = effect::name(n) {
                        c.insert(to.into(), minecraft(name).into());
                    }
                }
            }
        }
        "beehive" if v < 3837 => {
            position(c, "FlowerPos", "flower_pos");
            for bee in entries_mut(c, "Bees") {
                renames(
                    bee,
                    &[
                        ("EntityData", "entity_data"),
                        ("TicksInHive", "ticks_in_hive"),
                        ("MinOccupationTicks", "min_ticks_in_hive"),
                    ],
                );
            }
            rename(c, "Bees", "bees");
        }
        "conduit" if v < 2566 => {
            for k in ["target_uuid", "TargetUUID"] {
                nested_uuid(c, k, "Target");
            }
        }
        "end_gateway" if v < 3837 => position(c, "ExitPortal", "exit_portal"),
        "furnace" | "blast_furnace" | "smoker" => furnace(c, v),
        "jigsaw" if v < 2566 => {
            let target = c
                .shift_remove("attachement_type")
                .unwrap_or_else(|| "minecraft:empty".into());
            let pool = c
                .shift_remove("target_pool")
                .unwrap_or_else(|| "minecraft:empty".into());
            c.insert("name".into(), target.clone());
            c.insert("target".into(), target);
            c.insert("pool".into(), pool);
        }
        "jukebox" if v < 3953 => {
            if let (Some(now), Some(start)) = (
                c.get("TickCount").and_then(int),
                c.get("RecordStartTick").and_then(int),
            ) {
                c.insert(
                    "ticks_since_song_started".into(),
                    Tag::Long((now - start).max(0)),
                );
            }
            for k in ["TickCount", "RecordStartTick", "IsPlaying"] {
                c.shift_remove(k);
            }
        }
        "mob_spawner" if v < 2860 => spawner(c),
        "sign" | "hanging_sign" => sign(c, v),
        "decorated_pot" => pot(c, v),
        "suspicious_sand" if v < 3463 => {
            c.insert("id".into(), "minecraft:brushable_block".into());
            brushable(c);
        }
        "brushable_block" if v < 3463 => brushable(c),
        _ => {}
    }
}
fn brushable(c: &mut Compound) {
    renames(
        c,
        &[
            ("loot_table", "LootTable"),
            ("loot_table_seed", "LootTableSeed"),
        ],
    );
}
pub fn loot_table(c: &mut Compound) {
    if path(text(c, "LootTable")) == "chests/village_blacksmith" {
        c.insert(
            "LootTable".into(),
            "minecraft:chests/village/village_weaponsmith".into(),
        );
    }
}
fn banner(c: &mut Compound) {
    if let Some(list) = take_entries(c, "Patterns") {
        let list = list
            .into_iter()
            .map(|p| {
                let code = text(&p, "Pattern");
                let name = PATTERNS
                    .iter()
                    .find(|(k, _)| *k == code)
                    .map_or(code, |(_, n)| *n);
                let color = item::color(get_int(&p, "Color").unwrap_or(0));
                make([("pattern", minecraft(name).into()), ("color", color.into())])
            })
            .collect::<Vec<_>>();
        if !list.is_empty() {
            c.insert("patterns".into(), compounds(list));
        }
    }
}
fn skull(c: &mut Compound) {
    rename(c, "Owner", "SkullOwner");
    if let Some(owner) = c.shift_remove("SkullOwner")
        && let Some(p) = item::profile(owner)
    {
        c.insert("profile".into(), p);
    }
    c.shift_remove("ExtraType");
}
fn furnace(c: &mut Compound, v: i32) {
    if v < 2566 {
        let count = get_int(c, "RecipesUsedSize").unwrap_or(0);
        c.shift_remove("RecipesUsedSize");
        let mut used = Compound::new();
        for i in 0..count.clamp(0, 4096) {
            let (k, n) = (format!("RecipeLocation{i}"), format!("RecipeAmount{i}"));
            let id = text(c, &k).to_owned();
            let amount = get_int(c, &n);
            c.shift_remove(&k);
            c.shift_remove(&n);
            if let Some(amount) = amount
                && !id.is_empty()
            {
                used.insert(id, amount.into());
            }
        }
        c.insert("RecipesUsed".into(), used.into());
    }
    if v < 4189 {
        if let Some(lit) = c.shift_remove("BurnTime") {
            c.insert("lit_time_remaining".into(), lit.clone());
            c.insert("lit_total_time".into(), lit);
        }
        renames(
            c,
            &[
                ("CookTime", "cooking_time_spent"),
                ("CookTimeTotal", "cooking_total_time"),
            ],
        );
    }
}
/// Spawner entries carry their entity below `entity` since 1.18.
pub fn spawner(c: &mut Compound) {
    let wrap = |e: Tag| make([("entity", e)]);
    if let Some(Tag::Compound(data)) = c.get("SpawnData")
        && !data.contains_key("entity")
    {
        let data = data.clone();
        c.insert("SpawnData".into(), wrap(data.into()).into());
    }
    for e in entries_mut(c, "SpawnPotentials") {
        if !e.contains_key("data")
            && let Some(entity) = e.shift_remove("Entity")
        {
            e.insert("data".into(), wrap(entity).into());
        }
        rename(e, "Weight", "weight");
    }
}
fn blank() -> Tag {
    make([("text", "".into())]).into()
}
fn sign(c: &mut Compound, v: i32) {
    if v < 3463 {
        let line = |k: String| match c.get(&k) {
            Some(Tag::String(s)) => Some(message::parse(s)),
            _ => None,
        };
        let plain = |i: i32| line(format!("Text{i}")).unwrap_or_else(blank);
        let messages = ferrite_nbt::snbt::list_of((1..=4).map(plain).collect());
        let mut front = make([
            ("messages", messages),
            (
                "color",
                match text(c, "Color") {
                    "" => "black",
                    s => s,
                }
                .into(),
            ),
            ("has_glowing_text", flag(c, "GlowingText").into()),
        ]);
        if v >= 3105 && (1..=4).any(|i| c.contains_key(&format!("FilteredText{i}"))) {
            let filtered = (1..=4)
                .map(|i| line(format!("FilteredText{i}")).unwrap_or_else(|| plain(i)))
                .collect();
            front.insert(
                "filtered_messages".into(),
                ferrite_nbt::snbt::list_of(filtered),
            );
        }
        for i in 1..=4 {
            c.shift_remove(&format!("Text{i}"));
            c.shift_remove(&format!("FilteredText{i}"));
        }
        c.shift_remove("Color");
        c.shift_remove("GlowingText");
        c.insert("front_text".into(), front.into());
        c.insert(
            "back_text".into(),
            make([
                ("messages", ferrite_nbt::snbt::list_of(vec![blank(); 4])),
                ("color", "black".into()),
                ("has_glowing_text", false.into()),
            ])
            .into(),
        );
        c.insert("is_waxed".into(), false.into());
    } else if v < 4325 {
        for side in ["front_text", "back_text"] {
            if let Some(s) = compound_mut(c, side) {
                for k in ["messages", "filtered_messages"] {
                    if let Some(list) = s.get_mut(k) {
                        message::list(list);
                    }
                }
            }
        }
    }
    if v < 5023 {
        c.insert("allow_op_features".into(), true.into());
    }
}
fn pot(c: &mut Compound, v: i32) {
    if v < 3463 {
        rename(c, "shards", "sherds");
    }
    if v < 5023 {
        let mut sides = strings(c, "sherds");
        if v < 3463 {
            for s in &mut sides {
                if let Some(name) = path(s).strip_prefix("pottery_shard_") {
                    *s = format!("minecraft:{name}_pottery_sherd");
                }
            }
        }
        c.insert("sherds".into(), item::sherds(&sides).into());
    }
}
