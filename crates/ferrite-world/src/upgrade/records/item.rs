//! Item stacks. 1.20.5 replaced the free-form `tag` with typed components.
use super::{attribute, block_entity, effect, entity, message, state, value::*, visit};
use crate::upgrade::fixes::Issues;
use ferrite_nbt::{Compound, List, Tag};

const COLORS: [&str; 16] = [
    "white",
    "orange",
    "magenta",
    "light_blue",
    "yellow",
    "lime",
    "pink",
    "gray",
    "light_gray",
    "cyan",
    "purple",
    "blue",
    "brown",
    "green",
    "red",
    "black",
];
pub fn color(n: i32) -> &'static str {
    COLORS.get(n as usize).copied().unwrap_or("white")
}
pub fn item_id(id: &str, v: i32) -> Option<String> {
    let new = match path(id) {
        "rose_red" if v < 1952 => "red_dye",
        "cactus_green" if v < 1952 => "green_dye",
        "dandelion_yellow" if v < 1952 => "yellow_dye",
        "zombie_pigman_spawn_egg" if v < 2566 => "zombified_piglin_spawn_egg",
        "scute" if v < 3837 => "turtle_scute",
        _ => state::block_id(id, v)?,
    };
    Some(minecraft(new))
}
/// The block entity an item places, where old data did not have to name it.
fn block_entity_of(item: &str) -> Option<&'static str> {
    Some(match item {
        "chest" | "trapped_chest" => "chest",
        "shield" => "banner",
        "bee_nest" | "beehive" => "beehive",
        "spawner" => "mob_spawner",
        "command_block" | "chain_command_block" | "repeating_command_block" => "command_block",
        "player_head"
        | "zombie_head"
        | "creeper_head"
        | "dragon_head"
        | "piglin_head"
        | "skeleton_skull"
        | "wither_skeleton_skull" => "skull",
        "furnace" => "furnace",
        "blast_furnace" => "blast_furnace",
        "smoker" => "smoker",
        "ender_chest" => "ender_chest",
        "jukebox" => "jukebox",
        "dispenser" => "dispenser",
        "dropper" => "dropper",
        "brewing_stand" => "brewing_stand",
        "beacon" => "beacon",
        "hopper" => "hopper",
        "daylight_detector" => "daylight_detector",
        "structure_block" => "structure_block",
        "jigsaw" => "jigsaw",
        "barrel" => "barrel",
        "lectern" => "lectern",
        "bell" => "bell",
        "campfire" => "campfire",
        "conduit" => "conduit",
        "decorated_pot" => "decorated_pot",
        "chiseled_bookshelf" => "chiseled_bookshelf",
        "suspicious_sand" | "suspicious_gravel" => "brushable_block",
        "crafter" => "crafter",
        "trial_spawner" => "trial_spawner",
        "vault" => "vault",
        "sculk_sensor" => "sculk_sensor",
        "calibrated_sculk_sensor" => "calibrated_sculk_sensor",
        "sculk_shrieker" => "sculk_shrieker",
        _ if item.ends_with("shulker_box") => "shulker_box",
        _ if item.ends_with("_banner") => "banner",
        _ if item.ends_with("_hanging_sign") => return None,
        _ if item.ends_with("_sign") || item == "sign" => "sign",
        _ if item.ends_with("_bed") => "bed",
        _ => return None,
    })
}
fn entity_of(item: &str) -> Option<String> {
    if let Some(mob) = item.strip_suffix("_spawn_egg") {
        return Some(mob.into());
    }
    let own = item == "minecart"
        || item.ends_with("_minecart")
        || item.ends_with("_boat")
        || item.ends_with("_raft")
        || matches!(item, "armor_stand" | "item_frame" | "painting");
    own.then(|| {
        if item.ends_with("chest_boat") || item.ends_with("chest_raft") {
            "chest_boat".into()
        } else if item.ends_with("_boat") || item.ends_with("_raft") {
            "boat".into()
        } else {
            item.into()
        }
    })
}
pub fn valid_name(s: &str) -> bool {
    s.chars().count() <= 16 && s.chars().all(|c| c > ' ' && c < '\u{7f}')
}
/// A skull owner as a player profile.
pub fn profile(owner: Tag) -> Option<Tag> {
    let mut old = match owner {
        Tag::String(s) if valid_name(&s) => return Some(make([("name", s.into())]).into()),
        Tag::Compound(c) => c,
        _ => return None,
    };
    let mut out = Compound::new();
    let name = text(&old, "Name");
    if valid_name(name) {
        out.insert("name".into(), name.into());
    }
    text_uuid(&mut old, "Id", "Id");
    if let Some(id @ Tag::IntArray(_)) = old.shift_remove("Id") {
        out.insert("id".into(), id);
    }
    if let Some(props) = take_compound(&mut old, "Properties") {
        let mut list = vec![];
        for name in props.keys() {
            for p in entries(&props, name) {
                let mut new = make([
                    ("name", name.as_str().into()),
                    ("value", text(p, "Value").into()),
                ]);
                if p.contains_key("Signature") {
                    new.insert("signature".into(), text(p, "Signature").into());
                }
                list.push(new);
            }
        }
        if !list.is_empty() {
            out.insert("properties".into(), compounds(list));
        }
    }
    Some(out.into())
}
/// `block[state=value]{nbt}` as a block predicate.
fn predicate(s: &str) -> Compound {
    let split = s.find(['[', '{']).unwrap_or(s.len());
    let (id, rest) = s.split_at(split);
    let id = if let Some(tag) = id.strip_prefix('#') {
        format!("#{}", minecraft(tag))
    } else {
        minecraft(id)
    };
    let mut out = make([("blocks", id.into())]);
    let (state, nbt) = match rest.strip_prefix('[') {
        Some(r) => {
            let (state, nbt) = r.split_once(']').unwrap_or((r, ""));
            (Some(state), nbt)
        }
        None => (None, rest),
    };
    if let Some(state) = state {
        let mut map = Compound::new();
        for pair in state.split(',').filter(|p| !p.trim().is_empty()) {
            let Some((k, v)) = pair.split_once('=') else {
                continue;
            };
            map.insert(k.trim().into(), v.trim().into());
        }
        if !map.is_empty() {
            out.insert("state".into(), map.into());
        }
    }
    if !nbt.is_empty() {
        out.insert("nbt".into(), nbt.into());
    }
    out
}
fn axolotl(n: i32) -> &'static str {
    ["lucy", "wild", "gold", "cyan", "blue"]
        .get(n as usize)
        .copied()
        .unwrap_or("lucy")
}
fn fish_pattern(n: i32) -> &'static str {
    let index = (n >> 8 & 255) as usize;
    let names = match n & 255 {
        0 => ["kob", "sunstreak", "snooper", "dasher", "brinely", "spotty"],
        1 => [
            "flopper",
            "stripey",
            "glitter",
            "blockfish",
            "betty",
            "clayfish",
        ],
        _ => return "kob",
    };
    names.get(index).copied().unwrap_or("kob")
}
const BUCKETS: [&str; 6] = [
    "pufferfish_bucket",
    "salmon_bucket",
    "cod_bucket",
    "tropical_fish_bucket",
    "axolotl_bucket",
    "tadpole_bucket",
];
/// Variants stored among bucket data became components of their own in 1.21.5.
fn bucket(id: &str, parts: &mut Compound) {
    let Some(data) = compound_mut(parts, "minecraft:bucket_entity_data") else {
        return;
    };
    let mut new: Vec<(&str, &str)> = vec![];
    match id {
        "axolotl_bucket" => {
            if let Some(n) = get_int(data, "Variant") {
                data.shift_remove("Variant");
                new.push(("axolotl/variant", axolotl(n)));
            }
        }
        "tropical_fish_bucket" => {
            if let Some(n) = get_int(data, "BucketVariantTag") {
                data.shift_remove("BucketVariantTag");
                new.push(("tropical_fish/pattern", fish_pattern(n)));
                new.push(("tropical_fish/base_color", color(n >> 16 & 255)));
                new.push(("tropical_fish/pattern_color", color(n >> 24 & 255)));
            }
        }
        "salmon_bucket" => {
            let size = match text(data, "type") {
                "small" => "small",
                "large" => "large",
                "medium" => "medium",
                _ => return,
            };
            data.shift_remove("type");
            new.push(("salmon/size", size));
        }
        _ => return,
    }
    for (k, v) in new {
        parts.insert(minecraft(k), v.into());
    }
}
fn painting(id: &str, parts: &mut Compound) {
    if id != "painting" {
        return;
    }
    if let Some(data) = compound_mut(parts, "minecraft:entity_data")
        && let Some(v) = data.shift_remove("variant")
    {
        if data.keys().all(|k| k == "id") {
            parts.shift_remove("minecraft:entity_data");
        }
        parts.insert("minecraft:painting/variant".into(), v);
    }
}
fn tooltip(parts: &mut Compound, hidden: Vec<String>) {
    if !hidden.is_empty() {
        let display = compound_entry(parts, "minecraft:tooltip_display");
        display.insert("hide_tooltip".into(), false.into());
        display.insert("hidden_components".into(), Tag::List(List::String(hidden)));
    }
}
fn compound_entry<'a>(c: &'a mut Compound, k: &str) -> &'a mut Compound {
    let slot = c.entry(k.into()).or_insert_with(|| Compound::new().into());
    if !matches!(slot, Tag::Compound(_)) {
        *slot = Compound::new().into();
    }
    match slot {
        Tag::Compound(c) => c,
        _ => unreachable!(),
    }
}
/// A container key was a plain name and is now an item predicate.
pub fn lock(key: &str) -> Compound {
    make([(
        "components",
        make([("minecraft:custom_name", key.into())]).into(),
    )])
}
/// Components that the "hide additional" flag covered.
const ADDITIONAL: &[&str] = &[
    "banner_patterns",
    "bees",
    "block_entity_data",
    "block_state",
    "bundle_contents",
    "charged_projectiles",
    "container",
    "container_loot",
    "firework_explosion",
    "fireworks",
    "instrument",
    "map_id",
    "painting/variant",
    "pot_decorations",
    "potion_contents",
    "tropical_fish/pattern",
    "written_book_content",
];
fn hide_additional(parts: &Compound, hidden: &mut Vec<String>) {
    for name in ADDITIONAL {
        let id = minecraft(name);
        if parts.contains_key(&id) {
            hidden.push(id);
        }
    }
}

pub fn stack(c: &mut Compound, v: i32, issues: &mut Issues) {
    let old_id = text(c, "id").to_owned();
    if let Some(new) = item_id(&old_id, v) {
        c.insert("id".into(), new.into());
    } else if !old_id.is_empty() && !old_id.contains(':') {
        c.insert("id".into(), minecraft(&old_id).into());
    }
    let id = path(text(c, "id")).to_owned();
    if v < 3837 {
        if let Some(Tag::Byte(n)) = c.get("Count") {
            let n = i32::from(*n);
            c.shift_remove("Count");
            c.insert("count".into(), n.into());
        }
        // Every written book has contents now, even one that was never signed.
        if id == "written_book" {
            c.entry("tag".into())
                .or_insert_with(|| Compound::new().into());
        }
        if let Some(mut tag) = take_compound(c, "tag") {
            nested_tag(&id, &mut tag, v, issues);
            let mut parts = take_compound(c, "components").unwrap_or_default();
            if legacy(&id, tag, &mut parts, v) || !parts.is_empty() {
                if parts.contains_key("minecraft:custom_data") {
                    issues.add(
                        "legacy item tags kept as custom data",
                        "minecraft:custom_data",
                    );
                }
                c.insert("components".into(), parts.into());
            }
        }
    } else if let Some(parts) = compound_mut(c, "components") {
        nested_components(parts, v, issues);
        components(&id, parts, v);
    }
    if v < 5023 {
        explorer_map(c, &id);
    }
    let id = text(c, "id");
    if !id.is_empty() {
        if id.contains(':') && !id.starts_with("minecraft:") {
            issues.add("custom id", id);
        } else if ferrite_data::registries::id("item", id).is_none() {
            issues.add("unknown item", id);
        }
    }
}
fn nested_tag(id: &str, tag: &mut Compound, v: i32, issues: &mut Issues) {
    for k in ["Items", "ChargedProjectiles"] {
        for i in entries_mut(tag, k) {
            stack(i, v, issues);
        }
    }
    if let Some(e) = compound_mut(tag, "EntityTag") {
        let named = e.contains_key("id");
        if !named && let Some(own) = entity_of(id) {
            e.insert("id".into(), minecraft(&own).into());
        }
        entity::entity(e, v, issues);
    }
    if let Some(b) = compound_mut(tag, "BlockEntityTag") {
        if !b.contains_key("id")
            && let Some(own) = block_entity_of(id)
        {
            b.insert("id".into(), minecraft(own).into());
        }
        block_entity::block_entity(b, v, issues);
    }
}
/// Returns true when the result must be written even if it is empty.
fn legacy(id: &str, mut tag: Compound, parts: &mut Compound, v: i32) -> bool {
    let mut put = |k: &str, t: Tag| {
        parts.insert(minecraft(k), t);
    };
    let flags = tag
        .shift_remove("HideFlags")
        .and_then(|t| int(&t))
        .unwrap_or(0);
    let mut hidden: Vec<String> = vec![];
    let hide = |hidden: &mut Vec<String>, bit: i64, k: &str| {
        if flags & bit != 0 {
            hidden.push(minecraft(k));
        }
    };

    for (k, new) in [("Damage", "damage"), ("RepairCost", "repair_cost")] {
        if let Some(n) = get_int(&tag, k) {
            tag.shift_remove(k);
            if n != 0 {
                put(new, n.into());
            }
        }
    }
    if tag.contains_key("Unbreakable") && flag(&tag, "Unbreakable") {
        put("unbreakable", Compound::new().into());
        hide(&mut hidden, 4, "unbreakable");
    }
    if get_int(&tag, "Unbreakable").is_some() {
        tag.shift_remove("Unbreakable");
    }

    for (key, new, bit) in [
        ("Enchantments", "enchantments", 1),
        ("StoredEnchantments", "stored_enchantments", 32),
    ] {
        let stored = bit == 32;
        if stored && id != "enchanted_book" {
            continue;
        }
        let present = matches!(tag.get(key), Some(Tag::List(_)));
        let mut levels = Compound::new();
        for e in entries(&tag, key) {
            let name = match path(text(e, "id")) {
                "" if text(e, "id").is_empty() => continue,
                "" => text(e, "id").to_owned(),
                "sweeping" => minecraft("sweeping_edge"),
                p => minecraft(p),
            };
            if let Some(level) = get_int(e, "lvl").filter(|n| *n > 0) {
                levels.insert(name, level.min(255).into());
            }
        }
        if present {
            tag.shift_remove(key);
        }
        if present && levels.is_empty() {
            put("enchantment_glint_override", true.into());
        }
        if !levels.is_empty() || flags & bit != 0 {
            put(new, levels.into());
            hide(&mut hidden, bit, new);
        }
    }

    display(id, &mut tag, &mut put, v);
    if let Some(Tag::Compound(d)) = tag.get_mut("display") {
        if let Some(n) = get_int(d, "color") {
            d.shift_remove("color");
            put("dyed_color", n.into());
            hide(&mut hidden, 64, "dyed_color");
        } else if flags & 64 != 0 {
            put("dyed_color", 10_511_680.into());
            hide(&mut hidden, 64, "dyed_color");
        }
        if d.is_empty() {
            tag.shift_remove("display");
        }
    } else if flags & 64 != 0 {
        put("dyed_color", 10_511_680.into());
        hide(&mut hidden, 64, "dyed_color");
    }

    if let Some(modifiers) = take_entries(&mut tag, "AttributeModifiers") {
        let list = modifiers
            .into_iter()
            .map(|mut m| {
                join_uuid(&mut m, "UUIDMost", "UUIDLeast", "UUID");
                let mut new = make([
                    ("type", attribute::name(text(&m, "AttributeName"), v).into()),
                    (
                        "id",
                        attribute::modifier_id(m.get("UUID"), text(&m, "Name")).into(),
                    ),
                    ("amount", get_float(&m, "Amount").unwrap_or(0.).into()),
                    ("operation", attribute::operation(&m, "Operation").into()),
                ]);
                if let Some(slot) = m.shift_remove("Slot") {
                    new.insert("slot".into(), slot);
                }
                new
            })
            .collect();
        put("attribute_modifiers", compounds(list));
        hide(&mut hidden, 2, "attribute_modifiers");
    }
    for (key, new, bit) in [
        ("CanDestroy", "can_break", 8),
        ("CanPlaceOn", "can_place_on", 16),
    ] {
        let list: Vec<_> = strings(&tag, key).iter().map(|s| predicate(s)).collect();
        if matches!(tag.get(key), Some(Tag::List(_))) {
            tag.shift_remove(key);
        }
        if !list.is_empty() {
            put(new, compounds(list));
            hide(&mut hidden, bit, new);
        }
    }
    if let Some(n) = get_float(&tag, "CustomModelData") {
        tag.shift_remove("CustomModelData");
        put(
            "custom_model_data",
            make([("floats", Tag::List(List::Float(vec![n as f32])))]).into(),
        );
    }
    if let Some(trim) = tag.shift_remove("Trim") {
        put("trim", trim);
        hide(&mut hidden, 128, "trim");
    }
    if let Some(state) = take_compound(&mut tag, "BlockStateTag") {
        let state = state
            .into_iter()
            .map(|(k, v)| {
                let v = match v {
                    Tag::String(_) => v,
                    v => int(&v).map(|n| n.to_string()).unwrap_or_default().into(),
                };
                (k, v)
            })
            .collect::<Compound>();
        put("block_state", state.into());
    }
    if let Some(e) = tag.shift_remove("EntityTag") {
        put("entity_data", e);
    }
    if id == "knowledge_book"
        && let Some(v) = tag.shift_remove("Recipes")
    {
        put("recipes", v);
    }
    special(id, &mut tag, &mut put, v);
    let dropped = placed(id, &mut tag, &mut put, v);
    if !tag.is_empty() {
        put("custom_data", tag.into());
    }
    if BUCKETS.contains(&id) {
        bucket(id, parts);
    }
    painting(id, parts);
    if flags & 32 != 0 {
        hide_additional(parts, &mut hidden);
    }
    tooltip(parts, hidden);
    dropped
}
fn display(id: &str, tag: &mut Compound, put: &mut impl FnMut(&str, Tag), v: i32) {
    let Some(d) = compound_mut(tag, "display") else {
        return;
    };
    if let Some(Tag::String(name)) = d.get("Name") {
        let name = name.clone();
        d.shift_remove("Name");
        if name.is_empty() || message::valid(&name) {
            let name = message::parse(&name);
            let own = id == "filled_map" && explorer_name(&name);
            put(if own { "item_name" } else { "custom_name" }, name);
        }
    }
    if let Some(Tag::List(_)) = d.get("Lore") {
        let lines = strings(d, "Lore")
            .into_iter()
            .filter_map(|s| {
                if v < 1952 {
                    Some(make([("text", s.into())]).into())
                } else {
                    message::valid(&s).then(|| message::parse(&s))
                }
            })
            .collect();
        d.shift_remove("Lore");
        put("lore", ferrite_nbt::snbt::list_of(lines));
    }
    if let Some(Tag::String(key)) = d.get("LocName") {
        let name = make([("translate", key.as_str().into())]);
        d.shift_remove("LocName");
        put("item_name", name.into());
    }
    if id == "filled_map" {
        d.shift_remove("MapColor");
    }
}
fn explosion(mut e: Compound) -> Compound {
    let shape = ["small_ball", "large_ball", "star", "creeper", "burst"]
        .get(get_int(&e, "Type").unwrap_or(0) as usize)
        .copied()
        .unwrap_or("small_ball");
    let mut out = make([("shape", shape.into())]);
    for (k, new) in [("Colors", "colors"), ("FadeColors", "fade_colors")] {
        if let Some(v @ Tag::IntArray(_)) = e.shift_remove(k) {
            out.insert(new.into(), v);
        }
    }
    for (k, new) in [("Trail", "has_trail"), ("Flicker", "has_twinkle")] {
        if e.contains_key(k) {
            out.insert(new.into(), flag(&e, k).into());
        }
    }
    out
}
fn decoration(n: i32) -> String {
    match n {
        1 => "frame".into(),
        2 => "red_marker".into(),
        3 => "blue_marker".into(),
        4 => "target_x".into(),
        5 => "target_point".into(),
        6 => "player_off_map".into(),
        7 => "player_off_limits".into(),
        8 => "mansion".into(),
        9 => "monument".into(),
        10..=25 => format!("banner_{}", color(n - 10)),
        26 => "red_x".into(),
        27 => "village_desert".into(),
        28 => "village_plains".into(),
        29 => "village_savanna".into(),
        30 => "village_snowy".into(),
        31 => "village_taiga".into(),
        32 => "jungle_temple".into(),
        33 => "swamp_hut".into(),
        _ => "player".into(),
    }
}
/// Names that the game itself gave to explorer maps.
fn explorer_name(name: &Tag) -> bool {
    let Tag::Compound(c) = name else { return false };
    text(c, "translate")
        .strip_prefix("filled_map.")
        .is_some_and(|n| {
            matches!(
                n,
                "mansion" | "monument" | "buried_treasure" | "trial_chambers"
            ) || n.starts_with("village_")
                || n.starts_with("explorer_")
        })
}
fn explorer_map(c: &mut Compound, id: &str) {
    if id != "filled_map" {
        return;
    }
    let Some(parts) = compound_mut(c, "components") else {
        return;
    };
    parts.shift_remove("minecraft:map_color");
    if !parts.contains_key("minecraft:map_id") {
        return;
    }
    let Some(Tag::Compound(marks)) = parts.get("minecraft:map_decorations") else {
        return;
    };
    let new = marks.values().find_map(|m| {
        let Tag::Compound(m) = m else { return None };
        Some(match path(text(m, "type")) {
            "mansion" => "woodland_mansion_map",
            "monument" => "ocean_monument_map",
            "red_x" => "buried_treasure_map",
            "village_desert" => "desert_village_map",
            "village_plains" => "plains_village_map",
            "village_savanna" => "savanna_village_map",
            "village_snowy" => "snowy_village_map",
            "village_taiga" => "taiga_village_map",
            "jungle_temple" => "jungle_pyramid_map",
            "swamp_hut" => "swamp_hut_map",
            "trial_chambers" => "buried_trial_chambers_map",
            _ => return None,
        })
    });
    if let Some(new) = new {
        // The new items have the old translated names built in.
        if parts.get("minecraft:item_name").is_some_and(explorer_name) {
            parts.shift_remove("minecraft:item_name");
        }
        c.insert("id".into(), minecraft(new).into());
    }
}
/// Data that only some items carry.
fn special(id: &str, tag: &mut Compound, put: &mut impl FnMut(&str, Tag), v: i32) {
    match id {
        "potion" | "splash_potion" | "lingering_potion" | "tipped_arrow" => {
            if let Some(p) = potion_contents(tag, "CustomPotionColor", "CustomPotionEffects", v) {
                put("potion_contents", p.into());
            }
        }
        "firework_rocket" => {
            if let Some(mut f) = take_compound(tag, "Fireworks") {
                let list = take_entries(&mut f, "Explosions").unwrap_or_default();
                put(
                    "fireworks",
                    make([
                        (
                            "explosions",
                            compounds(list.into_iter().map(explosion).collect()),
                        ),
                        (
                            "flight_duration",
                            Tag::Byte(get_int(&f, "Flight").unwrap_or(0) as i8),
                        ),
                    ])
                    .into(),
                );
            }
        }
        "firework_star" => {
            if let Some(e) = take_compound(tag, "Explosion") {
                put("firework_explosion", explosion(e).into());
            }
        }
        "player_head" => {
            if let Some(owner) = tag.shift_remove("SkullOwner")
                && let Some(p) = profile(owner)
            {
                put("profile", p);
            }
        }
        "compass" => {
            let pos = compound_mut(tag, "LodestonePos").and_then(|p| xyz(p, ["X", "Y", "Z"]));
            let dimension = tag.get("LodestoneDimension").cloned();
            let tracked = tag.get("LodestoneTracked").and_then(int);
            // A compass whose lodestone is gone keeps the dimension without a position.
            if pos.is_some() || dimension.is_some() {
                let target = pos
                    .zip(dimension)
                    .map(|(pos, dim)| make([("pos", pos), ("dimension", dim)]));
                for k in ["LodestonePos", "LodestoneDimension", "LodestoneTracked"] {
                    tag.shift_remove(k);
                }
                let mut out = Compound::new();
                if let Some(t) = target {
                    out.insert("target".into(), t.into());
                }
                if tracked == Some(0) {
                    out.insert("tracked".into(), false.into());
                }
                put("lodestone_tracker", out.into());
            }
        }
        "filled_map" => {
            if let Some(n) = get_int(tag, "map") {
                tag.shift_remove("map");
                put("map_id", n.into());
            }
            if let Some(list) = take_entries(tag, "Decorations") {
                let mut marks = Compound::new();
                for d in list {
                    marks.insert(
                        text(&d, "id").into(),
                        make([
                            ("type", decoration(get_int(&d, "type").unwrap_or(0)).into()),
                            ("x", get_float(&d, "x").unwrap_or(0.).into()),
                            ("z", get_float(&d, "z").unwrap_or(0.).into()),
                            (
                                "rotation",
                                Tag::Float(get_float(&d, "rot").unwrap_or(0.) as f32),
                            ),
                        ])
                        .into(),
                    );
                }
                if !marks.is_empty() {
                    put("map_decorations", marks.into());
                }
            }
        }
        "written_book" | "writable_book" => book(id == "written_book", tag, put, v),
        "suspicious_stew" => {
            if let Some(list) = take_entries(tag, if v < 3578 { "Effects" } else { "effects" }) {
                put("suspicious_stew_effects", stew(list, v));
            }
        }
        "goat_horn" => {
            if let Some(v) = tag.shift_remove("instrument") {
                put("instrument", v);
            }
        }
        "crossbow" => {
            if let Some(list) = take_entries(tag, "ChargedProjectiles")
                && !list.is_empty()
            {
                put("charged_projectiles", compounds(list));
            }
            tag.shift_remove("Charged");
        }
        "bundle" => {
            if let Some(list) = take_entries(tag, "Items")
                && !list.is_empty()
            {
                put("bundle_contents", compounds(list));
            }
        }
        "debug_stick" => {
            if let Some(v) = tag.shift_remove("DebugProperty") {
                put("debug_stick_state", v);
            }
        }
        _ if BUCKETS.contains(&id) => {
            let mut data = Compound::new();
            for k in [
                "NoAI",
                "Silent",
                "NoGravity",
                "Glowing",
                "Invulnerable",
                "Health",
                "Age",
                "Variant",
                "HuntingCooldown",
                "BucketVariantTag",
            ] {
                if let Some(v) = tag.shift_remove(k) {
                    data.insert(k.into(), v);
                }
            }
            if !data.is_empty() {
                put("bucket_entity_data", data.into());
            }
        }
        _ => {}
    }
}
pub fn stew(list: Vec<Compound>, v: i32) -> Tag {
    compounds(
        list.into_iter()
            .filter_map(|e| {
                let (id, time) = if v < 3578 {
                    (
                        effect::name(get_int(&e, "EffectId")?)?.to_owned(),
                        "EffectDuration",
                    )
                } else {
                    (minecraft(text(&e, "id")), "duration")
                };
                Some(make([
                    ("id", minecraft(&id).into()),
                    ("duration", get_int(&e, time).unwrap_or(160).into()),
                ]))
            })
            .collect(),
    )
}
pub fn potion_contents(tag: &mut Compound, color: &str, effects: &str, v: i32) -> Option<Compound> {
    let mut out = Compound::new();
    let potion = text(tag, "Potion").to_owned();
    if tag.shift_remove("Potion").is_some() && !potion.is_empty() && path(&potion) != "empty" {
        out.insert("potion".into(), minecraft(&potion).into());
    }
    if let Some(n) = get_int(tag, color) {
        tag.shift_remove(color);
        out.insert("custom_color".into(), n.into());
    }
    for k in [effects, "custom_potion_effects"] {
        if let Some(mut list) = take_entries(tag, k) {
            for e in &mut list {
                effect::effect(e, v);
            }
            if !list.is_empty() {
                out.insert("custom_effects".into(), compounds(list));
            }
        }
    }
    (!out.is_empty()).then_some(out)
}
fn book(written: bool, tag: &mut Compound, put: &mut impl FnMut(&str, Tag), v: i32) {
    let filtered = take_compound(tag, "filtered_pages").filter(|_| v >= 3105);
    let page = |s: &str| -> Tag { if written { message::parse(s) } else { s.into() } };
    let pages: Vec<Compound> = strings(tag, "pages")
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let mut p = make([("raw", page(s))]);
            if let Some(Tag::String(f)) = filtered.as_ref().and_then(|f| f.get(&i.to_string())) {
                p.insert("filtered".into(), page(f));
            }
            p
        })
        .collect();
    if matches!(tag.get("pages"), Some(Tag::List(_))) {
        tag.shift_remove("pages");
    }
    let mut out = Compound::new();
    if !pages.is_empty() {
        out.insert("pages".into(), compounds(pages));
    }
    if !written {
        if !out.is_empty() {
            put("writable_book_content", out.into());
        }
        return;
    }
    let mut title = make([("raw", text(tag, "title").into())]);
    tag.shift_remove("title");
    if let Some(f) = tag.shift_remove("filtered_title")
        && v >= 3105
    {
        title.insert("filtered".into(), f);
    }
    out.insert("title".into(), title.into());
    for k in ["author", "generation", "resolved"] {
        if let Some(v) = tag.shift_remove(k) {
            out.insert(k.into(), v);
        }
    }
    put("written_book_content", out.into());
}
/// Contents of the block that an item places.
fn placed(id: &str, tag: &mut Compound, put: &mut impl FnMut(&str, Tag), _v: i32) -> bool {
    let Some(mut b) = take_compound(tag, "BlockEntityTag") else {
        return false;
    };
    if id.ends_with("_bed") {
        return true;
    }
    if id == "shield"
        && let Some(n) = get_int(&b, "Base")
    {
        b.shift_remove("Base");
        put("base_color", color(n).into());
    }
    if let Some(list) = take_entries(&mut b, "patterns")
        && !list.is_empty()
    {
        put("banner_patterns", compounds(list));
    }
    if id != "chiseled_bookshelf"
        && let Some(items) = take_entries(&mut b, "Items")
        && !items.is_empty()
    {
        let slots = items
            .into_iter()
            .map(|mut item| {
                let slot = get_int(&item, "Slot").unwrap_or(0) & 255;
                item.shift_remove("Slot");
                make([("slot", slot.into()), ("item", item.into())])
            })
            .collect();
        put("container", compounds(slots));
    }
    if let Some(table) = b.shift_remove("LootTable") {
        let mut loot = make([("loot_table", table)]);
        if let Some(seed) = b.shift_remove("LootTableSeed")
            && int(&seed) != Some(0)
        {
            loot.insert("seed".into(), seed);
        }
        put("container_loot", loot.into());
    }
    for (k, new) in [("lock", "lock"), ("bees", "bees")] {
        if let Some(v) = b.shift_remove(k) {
            put(new, v);
        }
    }
    if let Some(v) = b.shift_remove("sherds") {
        put("pot_decorations", v);
    }
    if id == "player_head"
        && let Some(v) = b.shift_remove("note_block_sound")
    {
        put("note_block_sound", v);
    }
    if b.keys().any(|k| k != "id") {
        put("block_entity_data", b.into());
    }
    false
}

fn nested_components(parts: &mut Compound, v: i32, issues: &mut Issues) {
    for k in ["bundle_contents", "charged_projectiles"] {
        for i in entries_mut(parts, &minecraft(k)) {
            stack(i, v, issues);
        }
    }
    for slot in entries_mut(parts, "minecraft:container") {
        if let Some(i) = compound_mut(slot, "item") {
            stack(i, v, issues);
        }
    }
    if let Some(i) = compound_mut(parts, "minecraft:use_remainder") {
        stack(i, v, issues);
    }
    if let Some(e) = compound_mut(parts, "minecraft:entity_data") {
        entity::entity(e, v, issues);
    }
    if let Some(b) = compound_mut(parts, "minecraft:block_entity_data") {
        block_entity::block_entity(b, v, issues);
    }
    for bee in entries_mut(parts, "minecraft:bees") {
        if let Some(e) = compound_mut(bee, "entity_data") {
            entity::entity(e, v, issues);
        }
    }
    for (k, tag) in parts.iter_mut() {
        if !k.starts_with("minecraft:") && k.contains(':') {
            issues.add("custom key", k);
        } else if k == "minecraft:custom_data" {
            issues.add("opaque component", k);
        } else if let Tag::Compound(c) = tag
            && k == "minecraft:food"
            && let Some(i) = compound_mut(c, "using_converts_to")
        {
            visit(i, v, issues);
        }
    }
}
/// Component layouts that changed between 1.20.5 and 26.3.
fn components(id: &str, parts: &mut Compound, v: i32) {
    let get = |k: &str| minecraft(k);
    if v < 4080 {
        if let Some(food) = compound_mut(parts, "minecraft:food") {
            let mut eat = make([(
                "consume_seconds",
                Tag::Float(get_float(food, "eat_seconds").unwrap_or(1.6) as f32),
            )]);
            food.shift_remove("eat_seconds");
            let effects: Vec<_> = take_entries(food, "effects")
                .unwrap_or_default()
                .into_iter()
                .filter_map(|mut e| {
                    let effect = take_compound(&mut e, "effect")?;
                    Some(make([
                        ("type", "minecraft:apply_effects".into()),
                        ("effects", compounds(vec![effect])),
                        (
                            "probability",
                            Tag::Float(get_float(&e, "probability").unwrap_or(1.) as f32),
                        ),
                    ]))
                })
                .collect();
            eat.insert("on_consume_effects".into(), compounds(effects));
            let left = food.shift_remove("using_converts_to");
            parts.insert(get("consumable"), eat.into());
            if let Some(left) = left {
                parts.insert(get("use_remainder"), left);
            }
        }
        if let Some(Tag::String(key)) = parts.get("minecraft:lock") {
            let new = lock(key);
            let empty = key.is_empty();
            parts.shift_remove("minecraft:lock");
            if !empty {
                parts.insert(get("lock"), new.into());
            }
        }
        if parts.shift_remove("minecraft:fire_resistant").is_some() {
            parts.insert(
                get("damage_resistant"),
                make([("types", "#minecraft:is_fire".into())]).into(),
            );
        }
    }
    let mut hidden = vec![];
    if v < 4325 {
        if v < 4189
            && let Some(n) = get_float(parts, "minecraft:custom_model_data")
        {
            parts.insert(
                get("custom_model_data"),
                make([("floats", Tag::List(List::Float(vec![n as f32])))]).into(),
            );
        }
        for k in ["minecraft:custom_name", "minecraft:item_name"] {
            message::field(parts, k);
        }
        if let Some(lore) = parts.get_mut("minecraft:lore") {
            message::list(lore);
        }
        if let Some(b) = compound_mut(parts, "minecraft:written_book_content") {
            if let Some(Tag::List(List::String(raw))) = b.get("pages") {
                let pages = raw.iter().map(|s| make([("raw", s.as_str().into())]));
                let pages = compounds(pages.collect());
                b.insert("pages".into(), pages);
            }
            for p in entries_mut(b, "pages") {
                message::field(p, "raw");
                message::field(p, "filtered");
            }
        }
        for (k, inner) in [
            ("enchantments", "levels"),
            ("stored_enchantments", "levels"),
            ("can_break", "predicates"),
            ("can_place_on", "predicates"),
            ("dyed_color", "rgb"),
            ("attribute_modifiers", "modifiers"),
            ("jukebox_playable", "song"),
            ("trim", ""),
            ("unbreakable", ""),
        ] {
            let key = get(k);
            let Some(c) = compound_mut(parts, &key) else {
                continue;
            };
            if c.shift_remove("show_in_tooltip")
                .is_some_and(|t| int(&t) == Some(0))
            {
                hidden.push(key.clone());
            }
            if !inner.is_empty()
                && let Some(value) = c.shift_remove(inner)
            {
                parts.insert(key, value);
            }
        }
        for m in entries_mut(parts, "minecraft:attribute_modifiers") {
            if v < 3953 {
                let id = attribute::modifier_id(m.get("uuid"), text(m, "name"));
                m.shift_remove("uuid");
                m.shift_remove("name");
                m.insert("id".into(), id.into());
            }
            if v < 4080 {
                let name = attribute::name(text(m, "type"), v);
                m.insert("type".into(), name.into());
            }
        }
        bucket(id, parts);
        painting(id, parts);
        if parts
            .shift_remove("minecraft:hide_additional_tooltip")
            .is_some()
        {
            hide_additional(parts, &mut hidden);
        }
        let all = parts.shift_remove("minecraft:hide_tooltip").is_some();
        if all || !hidden.is_empty() {
            let d = make([
                ("hide_tooltip", all.into()),
                ("hidden_components", Tag::List(List::String(hidden))),
            ]);
            parts.insert(get("tooltip_display"), d.into());
        }
    }
    if v < 5023
        && let Some(Tag::List(List::String(sides))) = parts.get("minecraft:pot_decorations")
    {
        let new = sherds(sides);
        parts.insert(get("pot_decorations"), new.into());
    }
}
pub fn sherds(sides: &[String]) -> Compound {
    ["back", "left", "right", "front"]
        .into_iter()
        .enumerate()
        .map(|(i, side)| {
            let id = sides.get(i).map_or("minecraft:brick", String::as_str);
            (side.into(), make([("id", minecraft(id).into())]).into())
        })
        .collect()
}
