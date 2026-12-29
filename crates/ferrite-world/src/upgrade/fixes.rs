//! Version gates use release boundaries. Each record selects its own starting point.
use super::*;
use ferrite_nbt::List;

pub(super) fn rename(c: &mut Compound, old: &str, new: &str) {
    if !c.contains_key(new)
        && let Some(v) = c.shift_remove(old)
    {
        c.insert(new.into(), v);
    }
}
pub(super) fn text<'a>(c: &'a Compound, k: &str) -> &'a str {
    if let Some(Tag::String(s)) = c.get(k) {
        s
    } else {
        ""
    }
}
fn minecraft(s: &str) -> String {
    if s.contains(':') {
        s.into()
    } else {
        format!("minecraft:{s}")
    }
}
fn uuid(c: &mut Compound) {
    if let (Some(Tag::Long(a)), Some(Tag::Long(b))) = (c.get("UUIDMost"), c.get("UUIDLeast")) {
        let parts = vec![(a >> 32) as i32, *a as i32, (b >> 32) as i32, *b as i32];
        c.insert("UUID".into(), Tag::IntArray(parts));
        c.shift_remove("UUIDMost");
        c.shift_remove("UUIDLeast");
    }
    if let Some(Tag::Int(i)) = c.get("Dimension") {
        let name = match i {
            -1 => "the_nether",
            0 => "overworld",
            1 => "the_end",
            _ => return,
        };
        c.insert("Dimension".into(), minecraft(name).into());
    }
}
fn spawner(c: &mut Compound) {
    if !matches!(
        text(c, "id"),
        "minecraft:mob_spawner" | "minecraft:spawner_minecart"
    ) {
        return;
    }
    let wrap = |entity: Tag| {
        let mut data = Compound::new();
        data.insert("entity".into(), entity);
        Tag::Compound(data)
    };
    if let Some(tag @ Tag::Compound(_)) = c.get_mut("SpawnData")
        && matches!(&*tag,Tag::Compound(data) if data.contains_key("id") && !data.contains_key("entity"))
    {
        *tag = wrap(tag.clone());
    }
    if let Some(Tag::List(List::Compound(potentials))) = c.get_mut("SpawnPotentials") {
        for entry in potentials {
            if !entry.contains_key("data")
                && let Some(entity) = entry.shift_remove("Entity")
            {
                entry.insert("data".into(), wrap(entity));
            }
            rename(entry, "Weight", "weight");
        }
    }
}
fn sign(c: &mut Compound) {
    if !text(c, "id").ends_with("sign") || !c.contains_key("Text1") {
        return;
    }
    let messages = (1..=4)
        .map(|i| {
            let k = format!("Text{i}");
            let s = plain(text(c, &k));
            c.shift_remove(&k);
            s
        })
        .collect();
    let mut front = Compound::new();
    front.insert("messages".into(), Tag::List(List::String(messages)));
    for (a, b) in [("Color", "color"), ("GlowingText", "has_glowing_text")] {
        if let Some(v) = c.shift_remove(a) {
            front.insert(b.into(), v);
        }
    }
    c.insert("front_text".into(), front.into());
    c.insert("back_text".into(), Compound::new().into());
}
pub(super) fn plain(s: &str) -> String {
    match serde_json::from_str(s) {
        Ok(serde_json::Value::String(v)) => v,
        Ok(serde_json::Value::Object(m))
            if m.len() == 1 && m.get("text").is_some_and(serde_json::Value::is_string) =>
        {
            m["text"].as_str().unwrap().into()
        }
        _ => s.into(),
    }
}
fn stack(c: &mut Compound) {
    if text(c, "id").is_empty() {
        return;
    }
    if let Some(Tag::Byte(n)) = c.get("Count") {
        c.insert("count".into(), i32::from(*n).into());
        c.shift_remove("Count");
    }
    if !c.contains_key("count") || !matches!(c.get("tag"), Some(Tag::Compound(_))) {
        return;
    }
    let Some(Tag::Compound(mut old)) = c.shift_remove("tag") else {
        return;
    };
    let mut parts = match c.shift_remove("components") {
        Some(Tag::Compound(parts)) => parts,
        Some(other) => {
            c.insert("components".into(), other);
            c.insert("tag".into(), old.into());
            return;
        }
        None => Compound::new(),
    };
    contents::components(text(c, "id"), &mut old, &mut parts);
    for (a, b) in [
        ("Damage", "damage"),
        ("RepairCost", "repair_cost"),
        ("CustomModelData", "custom_model_data"),
        ("map", "map_id"),
        ("BlockEntityTag", "block_entity_data"),
        ("EntityTag", "entity_data"),
    ] {
        if let Some(v) = old.shift_remove(a) {
            parts.insert(minecraft(b), v);
        }
    }
    if let Some(Tag::Compound(display)) = old.get_mut("display") {
        if let Some(Tag::String(n)) = display.shift_remove("Name") {
            parts.insert(minecraft("custom_name"), plain(&n).into());
        }
        if let Some(Tag::List(List::String(lines))) = display.shift_remove("Lore") {
            parts.insert(
                minecraft("lore"),
                Tag::List(List::String(lines.iter().map(|s| plain(s)).collect())),
            );
        }
        if display.is_empty() {
            old.shift_remove("display");
        }
    }
    for (key, name) in [
        ("Enchantments", "enchantments"),
        ("StoredEnchantments", "stored_enchantments"),
    ] {
        if let Some(Tag::List(List::Compound(entries))) = old.get(key) {
            let mut levels = Compound::new();
            for e in entries {
                let lvl = match e.get("lvl") {
                    Some(Tag::Short(v)) => i32::from(*v),
                    Some(Tag::Int(v)) => *v,
                    _ => continue,
                };
                levels.insert(minecraft(text(e, "id")), lvl.into());
            }
            if levels.len() == entries.len() {
                old.shift_remove(key);
            }
            parts.insert(minecraft(name), levels.into());
        }
    }
    if !old.is_empty() {
        parts.insert(minecraft("custom_data"), old.into());
    }
    if !parts.is_empty() {
        c.insert("components".into(), parts.into());
    }
}
fn equipment(c: &mut Compound) {
    let mut slots = Compound::new();
    for (key, names) in [
        ("ArmorItems", &["feet", "legs", "chest", "head"][..]),
        ("HandItems", &["mainhand", "offhand"][..]),
    ] {
        if let Some(Tag::List(List::Compound(items))) = c.get(key)
            && items.len() <= names.len()
        {
            for (s, v) in names.iter().zip(items) {
                if !v.is_empty() {
                    slots.insert((*s).into(), v.clone().into());
                }
            }
            c.shift_remove(key);
        }
    }
    if !slots.is_empty() {
        c.insert("equipment".into(), slots.into());
    }
    if let Some(Tag::Float(v)) = c.get("FallDistance") {
        c.insert("fall_distance".into(), f64::from(*v).into());
        c.shift_remove("FallDistance");
    }
    rename(c, "Attributes", "attributes");
    if let Some(Tag::List(List::Compound(a))) = c.get_mut("attributes") {
        for attr in a {
            rename(attr, "Name", "id");
            rename(attr, "Base", "base");
            rename(attr, "Modifiers", "modifiers");
            if let Some(Tag::String(id)) = attr.get_mut("id") {
                let s = id
                    .trim_start_matches("minecraft:")
                    .trim_start_matches("generic.");
                *id = minecraft(match s {
                    "maxHealth" => "max_health",
                    "movementSpeed" => "movement_speed",
                    "knockbackResistance" => "knockback_resistance",
                    "armorToughness" => "armor_toughness",
                    _ => s,
                });
            }
        }
    }
    if let Some(Tag::Compound(parts)) = c.get_mut("components") {
        for k in ["minecraft:enchantments", "minecraft:stored_enchantments"] {
            if let Some(Tag::Compound(e)) = parts.get_mut(k)
                && let Some(Tag::Compound(levels)) = e.shift_remove("levels")
            {
                *e = levels;
            }
        }
        if let Some(Tag::Int(v)) = parts.get("minecraft:custom_model_data") {
            let mut data = Compound::new();
            data.insert("floats".into(), Tag::List(List::Float(vec![*v as f32])));
            parts.insert(minecraft("custom_model_data"), data.into());
        }
    }
}
fn current(c: &mut Compound) {
    contents::living(c);
    if c.contains_key("Pos") && c.contains_key("Motion") {
        if c.get("HurtByTimestamp") == Some(&Tag::Int(0)) {
            c.shift_remove("HurtByTimestamp");
        }
        c.entry("current_impulse_context_reset_grace_time".into())
            .or_insert(Tag::Int(0));
        if text(c, "id") == "minecraft:armor_stand" {
            c.shift_remove("Dimension");
            c.entry("Brain".into()).or_insert_with(|| {
                let mut brain = Compound::new();
                brain.insert("memories".into(), Compound::new().into());
                brain.into()
            });
            let attr: Compound = [
                ("id".into(), Tag::from("minecraft:movement_speed")),
                ("base".into(), Tag::Double(0.7)),
            ]
            .into_iter()
            .collect();
            let attrs = c.entry("attributes".into()).or_insert(Tag::List(List::End));
            if matches!(attrs, Tag::List(List::End)) {
                *attrs = Tag::List(List::Compound(vec![attr]));
            } else if let Tag::List(List::Compound(items)) = attrs
                && items.is_empty()
            {
                items.push(attr);
            }
        }
    }
    if c.contains_key("Items") && c.contains_key("x") && c.contains_key("id") {
        if matches!(c.get("Lock"),Some(Tag::String(v)) if v.is_empty()) {
            c.shift_remove("Lock");
        }
        c.entry("components".into())
            .or_insert_with(|| Compound::new().into());
    }
    for k in ["Name", "id"] {
        if let Some(Tag::String(id)) = c.get_mut(k) {
            let name = match id.as_str() {
                "minecraft:grass" => "short_grass",
                "minecraft:grass_path" => "dirt_path",
                "minecraft:zombie_pigman" => "zombified_piglin",
                "minecraft:sign" => "oak_sign",
                "minecraft:wall_sign" => "oak_wall_sign",
                "minecraft:scute" => "turtle_scute",
                "minecraft:illager_beast" => "ravager",
                _ => continue,
            };
            if id == "minecraft:sign" && c.contains_key("x") {
                continue;
            }
            c.insert(k.into(), minecraft(name).into());
        }
    }
}

type Fix = fn(&mut Compound);
const STEPS: &[(i32, Fix)] = &[
    (2566, uuid),
    (2860, spawner),
    (3463, sign),
    (3578, contents::effects),
    (3837, stack),
    (4325, equipment),
    (DATA_VERSION, current),
];

#[derive(Default)]
pub(super) struct Issues(pub std::collections::BTreeMap<(String, String), usize>);
impl Issues {
    pub fn add(&mut self, key: &str, value: &str) {
        *self.0.entry((key.into(), value.into())).or_default() += 1;
    }
}
fn visit(c: &mut Compound, v: i32, issues: &mut Issues) {
    let item = c.contains_key("Count") || c.contains_key("count");
    let id = text(c, "id");
    if !item && id.contains(':') && !id.starts_with("minecraft:") {
        issues.add("custom id", id);
        return;
    }
    for (key, tag) in c.iter_mut() {
        if key.contains(':') && !key.starts_with("minecraft:") {
            issues.add("custom key", key);
            continue;
        }
        if key == "minecraft:custom_data" {
            issues.add("opaque component", key);
            continue;
        }
        match tag {
            Tag::Compound(child) => visit(child, v, issues),
            Tag::List(List::Compound(children)) => {
                for child in children {
                    visit(child, v, issues)
                }
            }
            _ => {}
        }
    }
    for &(at, fix) in STEPS {
        if v < at {
            fix(c);
        }
    }
    if v < 3837
        && let Some(Tag::Compound(parts)) = c.get("components")
        && parts.contains_key("minecraft:custom_data")
    {
        issues.add(
            "legacy item tags kept as custom data",
            "minecraft:custom_data",
        );
    }
    let id = text(c, "id");
    if !id.is_empty() {
        if c.contains_key("count") && ferrite_data::registries::id("item", id).is_none() {
            issues.add("unknown item", id);
        } else if id.contains(':') && !id.starts_with("minecraft:") {
            issues.add("custom id", id);
        }
    }
}
pub(super) fn record(c: &mut Compound, fallback: i32, issues: &mut Issues) -> io::Result<i32> {
    let v = match c.get("DataVersion") {
        Some(Tag::Int(v)) => *v,
        None => fallback,
        _ => return Err(io::Error::other("invalid DataVersion")),
    };
    if !(1519..=DATA_VERSION).contains(&v) {
        return Err(io::Error::other(format!("unsupported DataVersion {v}")));
    }
    visit(c, v, issues);
    c.insert("DataVersion".into(), DATA_VERSION.into());
    Ok(v)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn fix(s: &str) -> Compound {
        let Tag::Compound(mut c) = ferrite_nbt::snbt::parse(s).unwrap() else {
            panic!()
        };
        record(&mut c, 1519, &mut Issues::default()).unwrap();
        c
    }
    #[test]
    fn opaque_mod_compound() {
        let c = fix(r#"{id:"mod:sign",Text1:"raw",UUIDMost:1L,UUIDLeast:2L}"#);
        assert!(c.contains_key("Text1") && c.contains_key("UUIDLeast"));
    }
    #[test]
    fn only_empty_container_locks_are_removed() {
        let Tag::Compound(mut c) =
            ferrite_nbt::snbt::parse(r#"{id:"minecraft:chest",Items:[],x:0,Lock:""}"#).unwrap()
        else {
            panic!()
        };
        current(&mut c);
        assert!(!c.contains_key("Lock"));
        c.insert("Lock".into(), "key".into());
        current(&mut c);
        assert_eq!(c["Lock"], Tag::from("key"));
    }
    #[test]
    fn armor_stand_defaults_do_not_replace_explicit_attributes() {
        let Tag::Compound(mut c) = ferrite_nbt::snbt::parse(
            r#"{id:"minecraft:armor_stand",Pos:[],Motion:[],attributes:[],HurtByTimestamp:0}"#,
        )
        .unwrap() else {
            panic!()
        };
        current(&mut c);
        assert!(!c.contains_key("HurtByTimestamp"));
        assert_eq!(c["current_impulse_context_reset_grace_time"], Tag::Int(0));
        let Tag::List(List::Compound(attrs)) = c.get_mut("attributes").unwrap() else {
            panic!()
        };
        assert_eq!(attrs[0]["base"], Tag::Double(0.7));
        attrs[0].insert("base".into(), Tag::Double(0.5));
        let expected = c.clone();
        current(&mut c);
        assert_eq!(c, expected);
    }
    #[test]
    fn spawner_wraps_entities_and_preserves_weights() {
        let Tag::Compound(mut c)=ferrite_nbt::snbt::parse(r#"{id:"minecraft:mob_spawner",SpawnData:{id:"minecraft:blaze"},SpawnPotentials:[{Entity:{id:"minecraft:blaze"},Weight:3}]}"#).unwrap() else{panic!()};
        spawner(&mut c);
        spawner(&mut c);
        assert_eq!(Tag::Compound(c),ferrite_nbt::snbt::parse(r#"{id:"minecraft:mob_spawner",SpawnData:{entity:{id:"minecraft:blaze"}},SpawnPotentials:[{data:{entity:{id:"minecraft:blaze"}},weight:3}]}"#).unwrap());
    }
    #[test]
    fn uuid_halves() {
        assert_eq!(
            fix("{UUIDMost:1L,UUIDLeast:-1L}")["UUID"],
            Tag::IntArray(vec![0, 1, -1, -1])
        );
    }
    #[test]
    fn sign_sides() {
        let c = fix(r#"{id:"minecraft:sign",x:1,Text1:'"hello"'}"#);
        assert!(c.contains_key("front_text") && c.contains_key("back_text"));
        assert_eq!(text(&c, "id"), "minecraft:sign");
    }
    #[test]
    fn nested_item() {
        let c = fix(r#"{id:"minecraft:apple",Count:3b,tag:{foo:1}}"#);
        assert_eq!(c["count"], 3.into());
        let Tag::Compound(p) = &c["components"] else {
            panic!()
        };
        assert!(p.contains_key("minecraft:custom_data"));
    }
    #[test]
    fn hands() {
        let c = fix(r#"{HandItems:[{id:"minecraft:apple",Count:1b},{}]}"#);
        let Tag::Compound(e) = &c["equipment"] else {
            panic!()
        };
        let Tag::Compound(a) = &e["mainhand"] else {
            panic!()
        };
        assert_eq!(a["count"], 1.into());
    }
    #[test]
    fn renamed_block() {
        assert_eq!(
            text(&fix(r#"{Name:"minecraft:grass"}"#), "Name"),
            "minecraft:short_grass"
        );
    }
    #[test]
    fn no_downgrade_or_double_conversion() {
        assert!(STEPS.windows(2).all(|w| w[0].0 < w[1].0));
        let mut c = fix("{DataVersion:5023,UUIDMost:1L,UUIDLeast:2L}");
        assert!(c.contains_key("UUIDMost"));
        c.insert("DataVersion".into(), 5024.into());
        assert!(record(&mut c, 1519, &mut Issues::default()).is_err());
    }
}
