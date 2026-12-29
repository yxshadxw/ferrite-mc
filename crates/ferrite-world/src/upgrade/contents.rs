//! Nested item content was already visited when its enclosing stack is fixed.
use super::{
    fixes::{plain, rename, text},
    *,
};
use ferrite_nbt::List;

fn raw(value: &str) -> Compound {
    let mut out = Compound::new();
    out.insert("raw".into(), value.into());
    out
}
pub(super) fn components(id: &str, old: &mut Compound, parts: &mut Compound) {
    if old.get("Damage") == Some(&Tag::Int(0)) && id.starts_with("minecraft:") {
        old.shift_remove("Damage");
    }
    if (id == "minecraft:bundle" || id.ends_with("_bundle"))
        && id.starts_with("minecraft:")
        && let Some(items @ Tag::List(_)) = old.get("Items")
    {
        parts.insert("minecraft:bundle_contents".into(), items.clone());
        old.shift_remove("Items");
    }
    if id.starts_with("minecraft:")
        && id.ends_with("shulker_box")
        && let Some(Tag::Compound(block)) = old.get_mut("BlockEntityTag")
        && let Some(Tag::List(List::Compound(items))) = block.get("Items")
    {
        let mut slots = Vec::new();
        for entry in items {
            let Some(Tag::Byte(slot)) = entry.get("Slot") else {
                return;
            };
            if !(0..27).contains(slot) {
                return;
            }
            let mut item = entry.clone();
            item.shift_remove("Slot");
            slots.push(
                [
                    ("slot".into(), Tag::Int(i32::from(*slot))),
                    ("item".into(), item.into()),
                ]
                .into_iter()
                .collect(),
            );
        }
        block.shift_remove("Items");
        if block.len() == 1 && text(block, "id") == "minecraft:shulker_box" {
            old.shift_remove("BlockEntityTag");
        }
        if !slots.is_empty() {
            parts.insert(
                "minecraft:container".into(),
                Tag::List(List::Compound(slots)),
            );
        }
    }
    if matches!(id, "minecraft:written_book" | "minecraft:writable_book")
        && let Some(Tag::List(List::String(pages))) = old.get("pages")
    {
        let written = id == "minecraft:written_book";
        let mut content = Compound::new();
        let pages = pages
            .iter()
            .map(|page| {
                if written {
                    raw(&plain(page))
                } else {
                    raw(page)
                }
            })
            .collect();
        content.insert("pages".into(), Tag::List(List::Compound(pages)));
        old.shift_remove("pages");
        let name = if written {
            if let Some(Tag::String(t)) = old.get("title") {
                content.insert("title".into(), raw(t).into());
                old.shift_remove("title");
            }
            for key in ["author", "generation", "resolved"] {
                if let Some(v) = old.shift_remove(key) {
                    content.insert(key.into(), v);
                }
            }
            "minecraft:written_book_content"
        } else {
            "minecraft:writable_book_content"
        };
        parts.insert(name.into(), content.into());
    }
}

fn effect(c: &mut Compound) {
    let Some(Tag::Byte(n)) = c.get("Id") else {
        return;
    };
    let names = [
        "",
        "speed",
        "slowness",
        "haste",
        "mining_fatigue",
        "strength",
        "instant_health",
        "instant_damage",
        "jump_boost",
        "nausea",
        "regeneration",
        "resistance",
        "fire_resistance",
        "water_breathing",
        "invisibility",
        "blindness",
        "night_vision",
        "hunger",
        "weakness",
        "poison",
        "wither",
        "health_boost",
        "absorption",
        "saturation",
        "glowing",
        "levitation",
        "luck",
        "unluck",
        "slow_falling",
        "conduit_power",
        "dolphins_grace",
        "bad_omen",
        "hero_of_the_village",
        "darkness",
    ];
    let Some(name) = names.get(*n as usize).filter(|s| !s.is_empty()) else {
        return;
    };
    c.shift_remove("Id");
    c.insert("id".into(), format!("minecraft:{name}").into());
    for (old, new) in [
        ("Duration", "duration"),
        ("Ambient", "ambient"),
        ("ShowParticles", "show_particles"),
        ("ShowIcon", "show_icon"),
        ("HiddenEffect", "hidden_effect"),
    ] {
        rename(c, old, new);
    }
    if let Some(Tag::Byte(a)) = c.get("Amplifier") {
        c.insert("amplifier".into(), Tag::Int(i32::from(*a as u8)));
        c.shift_remove("Amplifier");
    }
    if let Some(Tag::Compound(child)) = c.get_mut("hidden_effect") {
        effect(child);
    }
}
pub(super) fn effects(c: &mut Compound) {
    if let Some(Tag::List(List::Compound(list))) = c.get_mut("ActiveEffects") {
        for entry in list {
            effect(entry);
        }
        rename(c, "ActiveEffects", "active_effects");
    }
}

pub(super) fn living(c: &mut Compound) {
    if !c.contains_key("Pos") {
        return;
    }
    let id = text(c, "id").to_owned();
    if !id.starts_with("minecraft:") {
        return;
    }
    for key in ["HandDropChances", "ArmorDropChances"] {
        if matches!(c.get(key),Some(Tag::List(List::Float(v))) if v.iter().all(|x|*x==0.085)) {
            c.shift_remove(key);
        }
    }
    if c.contains_key("Age") {
        c.entry("AgeLocked".into()).or_insert(false.into());
    }
    if matches!(
        id.as_str(),
        "minecraft:pig" | "minecraft:chicken" | "minecraft:cow"
    ) {
        c.entry("variant".into())
            .or_insert("minecraft:temperate".into());
        c.entry("sound_variant".into())
            .or_insert("minecraft:classic".into());
        if c.get("Saddle") == Some(&Tag::Byte(0)) {
            c.shift_remove("Saddle");
        }
    }
    if id == "minecraft:villager" {
        if c.contains_key("VillagerData") {
            c.entry("VillagerDataFinalized".into())
                .or_insert(true.into());
        }
        if let Some(Tag::Compound(offers)) = c.get_mut("Offers")
            && let Some(Tag::List(List::Compound(recipes))) = offers.get_mut("Recipes")
        {
            for trade in recipes {
                if let Some(Tag::Compound(extra)) = trade.get("buyB")
                    && text(extra, "id") == "minecraft:air"
                    && extra.get("count") == Some(&Tag::Int(0))
                {
                    trade.shift_remove("buyB");
                }
                for (k, v) in [
                    ("specialPrice", Tag::Int(0)),
                    ("xp", Tag::Int(1)),
                    ("rewardExp", Tag::Byte(1)),
                    ("demand", Tag::Int(0)),
                    ("priceMultiplier", Tag::Float(0.)),
                    ("uses", Tag::Int(0)),
                ] {
                    if trade.get(k) == Some(&v) {
                        trade.shift_remove(k);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn parse(s: &str) -> Compound {
        let Tag::Compound(c) = ferrite_nbt::snbt::parse(s).unwrap() else {
            panic!()
        };
        c
    }
    #[test]
    fn keeps_nested_effect_duration() {
        let mut c = parse(
            "{ActiveEffects:[{Id:1b,Duration:100,Amplifier:2b,HiddenEffect:{Id:1b,Duration:200}}]}",
        );
        effects(&mut c);
        assert_eq!(
            c,
            parse(
                r#"{active_effects:[{id:"minecraft:speed",duration:100,amplifier:2,hidden_effect:{id:"minecraft:speed",duration:200}}]}"#
            )
        );
    }
    #[test]
    fn trades_keep_real_cost_and_nondefault_prices() {
        let mut c = parse(
            r#"{id:"minecraft:villager",Pos:[],Offers:{Recipes:[{specialPrice:3,buyB:{id:"minecraft:air",count:0}},{buyB:{id:"minecraft:apple",count:1}}]}}"#,
        );
        living(&mut c);
        assert_eq!(
            c,
            parse(
                r#"{id:"minecraft:villager",Pos:[],Offers:{Recipes:[{specialPrice:3},{buyB:{id:"minecraft:apple",count:1}}]}}"#
            )
        );
    }
    #[test]
    fn nested_components() {
        for (name, input, expected) in [
            (
                "bundle",
                r#"{Items:[{id:"minecraft:arrow",count:12}]}"#,
                r#"{"minecraft:bundle_contents":[{id:"minecraft:arrow",count:12}]}"#,
            ),
            (
                "blue_shulker_box",
                r#"{BlockEntityTag:{id:"minecraft:shulker_box",Items:[{id:"minecraft:apple",count:3,Slot:4b}]}}"#,
                r#"{"minecraft:container":[{item:{id:"minecraft:apple",count:3},slot:4}]}"#,
            ),
            (
                "written_book",
                r#"{author:"A",title:"B",pages:['{"text":"Hello"}']}"#,
                r#"{"minecraft:written_book_content":{author:"A",title:{raw:"B"},pages:[{raw:"Hello"}]}}"#,
            ),
        ] {
            let mut old = parse(input);
            let mut parts = Compound::new();
            components(&format!("minecraft:{name}"), &mut old, &mut parts);
            assert!(old.is_empty());
            assert_eq!(parts, parse(expected));
        }
    }
}
