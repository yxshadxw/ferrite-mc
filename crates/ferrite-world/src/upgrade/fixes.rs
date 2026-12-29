//! Entry points for whole files, and the defaults that a running server adds to its records.
use super::*;
use ferrite_nbt::List;

pub(super) use super::records::value::{rename, text};

#[derive(Default)]
pub(super) struct Issues(pub std::collections::BTreeMap<(String, String), usize>);
impl Issues {
    pub fn add(&mut self, key: &str, value: &str) {
        *self.0.entry((key.into(), value.into())).or_default() += 1;
    }
}
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Root {
    Player,
    Data,
}
pub(super) fn record(
    c: &mut Compound,
    root: Root,
    fallback: i32,
    issues: &mut Issues,
) -> io::Result<i32> {
    let v = match c.get("DataVersion") {
        Some(Tag::Int(v)) => *v,
        None => fallback,
        _ => return Err(io::Error::other("invalid DataVersion")),
    };
    if !(1519..=DATA_VERSION).contains(&v) {
        return Err(io::Error::other(format!("unsupported DataVersion {v}")));
    }
    match root {
        Root::Player => records::player(c, v, issues),
        Root::Data => records::visit_children(c, v, issues),
    }
    if v < DATA_VERSION {
        settle(c);
    }
    c.insert("DataVersion".into(), DATA_VERSION.into());
    Ok(v)
}
/// Apply the running server's defaults everywhere below a vanilla compound.
fn settle(c: &mut Compound) {
    let id = text(c, "id");
    if id.contains(':') && !id.starts_with("minecraft:") {
        return;
    }
    for (key, tag) in c.iter_mut() {
        if key == "minecraft:custom_data" || key.contains(':') && !key.starts_with("minecraft:") {
            continue;
        }
        match tag {
            Tag::Compound(child) => settle(child),
            Tag::List(List::Compound(children)) => children.iter_mut().for_each(settle),
            _ => {}
        }
    }
    current(c);
}
fn current(c: &mut Compound) {
    living(c);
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
        c.entry("components".into())
            .or_insert_with(|| Compound::new().into());
    }
}
fn living(c: &mut Compound) {
    if !c.contains_key("Pos") {
        return;
    }
    let id = text(c, "id").to_owned();
    if !id.starts_with("minecraft:") {
        return;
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
    }
    if id == "minecraft:villager"
        && let Some(Tag::Compound(offers)) = c.get_mut("Offers")
        && let Some(Tag::List(List::Compound(recipes))) = offers.get_mut("Recipes")
    {
        for trade in recipes {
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

#[cfg(test)]
mod tests {
    use super::*;
    fn parse(s: &str) -> Compound {
        let Tag::Compound(c) = ferrite_nbt::snbt::parse(s).unwrap() else {
            panic!()
        };
        c
    }
    /// Convert one field of a file from 1.13.
    fn fix(key: &str, s: &str) -> Compound {
        let mut root = Compound::new();
        root.insert(key.into(), parse(s).into());
        record(&mut root, Root::Data, 1519, &mut Issues::default()).unwrap();
        match root.shift_remove(key) {
            Some(Tag::Compound(c)) => c,
            _ => panic!(),
        }
    }
    #[test]
    fn opaque_mod_compound() {
        let c = fix(
            "block_entities",
            r#"{id:"mod:sign",Text1:"raw",UUIDMost:1L,UUIDLeast:2L}"#,
        );
        assert!(c.contains_key("Text1") && c.contains_key("UUIDLeast"));
    }
    #[test]
    fn a_sign_keeps_its_block_entity_id() {
        let c = fix("a", r#"{id:"minecraft:sign",x:1,y:2,z:3,Text1:'"hello"'}"#);
        assert!(c.contains_key("front_text") && c.contains_key("back_text"));
        assert_eq!(text(&c, "id"), "minecraft:sign");
    }
    #[test]
    fn unknown_item_data_is_kept() {
        let c = fix("a", r#"{id:"minecraft:apple",Count:3b,tag:{foo:1}}"#);
        assert_eq!(
            c,
            parse(r#"{id:"minecraft:apple",count:3,components:{"minecraft:custom_data":{foo:1}}}"#)
        );
    }
    #[test]
    fn plain_data_may_use_old_names() {
        // A player or tag called `grass` is not a block state.
        assert_eq!(
            text(&fix("a", r#"{Name:"minecraft:grass"}"#), "Name"),
            "minecraft:grass"
        );
        assert_eq!(
            text(&fix("Palette", r#"{Name:"minecraft:grass"}"#), "id"),
            "minecraft:short_grass"
        );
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
    fn no_downgrade_or_double_conversion() {
        let mut c = parse("{DataVersion:5023,Entities:[{UUIDMost:1L,UUIDLeast:2L}]}");
        let before = c.clone();
        record(&mut c, Root::Data, 1519, &mut Issues::default()).unwrap();
        assert_eq!(c, before);
        c.insert("DataVersion".into(), 5024.into());
        assert!(record(&mut c, Root::Data, 1519, &mut Issues::default()).is_err());
    }
}
