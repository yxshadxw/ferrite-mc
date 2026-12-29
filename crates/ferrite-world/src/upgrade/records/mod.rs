//! Typed record conversion from 1.13 (data version 1519) to the current format.
//!
//! Every compound is classified as an entity, block entity, item stack, block state or plain
//! data. Children are converted before their parent, each with rules gated on the version that
//! wrote it. Data of other namespaces keeps its shape.
use super::fixes::Issues;
use ferrite_nbt::{Compound, List, Tag};
mod attribute;
mod block_entity;
mod effect;
mod entity;
mod item;
pub(super) mod message;
pub(super) mod progress;
mod state;
pub(super) mod value;
use value::*;

pub(super) use block_entity::block_entity;
pub(super) use entity::{dimension, entity, player};
pub(super) use item::{item_id, stack};
pub(super) use state::{block_id, block_state};

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Entity,
    BlockEntity,
    Item,
    State,
    Player,
    Plain,
}
fn kind(key: &str, c: &Compound) -> Kind {
    match key {
        "Entities"
        | "entities"
        | "Passengers"
        | "entity"
        | "Entity"
        | "EntityData"
        | "entity_data"
        | "EntityTag"
        | "ShoulderEntityLeft"
        | "ShoulderEntityRight"
        | "ender_pearls"
            if !c.contains_key("nbt") =>
        {
            return Kind::Entity;
        }
        "Player" if c.contains_key("Pos") || c.contains_key("Inventory") => return Kind::Player,
        "SpawnData" if !c.contains_key("entity") => return Kind::Entity,
        "TileEntityData" | "BlockEntityTag" | "block_entity_data" | "TileEntities"
        | "block_entities" => return Kind::BlockEntity,
        "palette" | "Palette" | "BlockState" | "blockState" | "block_state"
        | "carriedBlockState" | "inBlockState" | "DisplayState" | "default_block"
        | "default_fluid" | "block"
            if c.contains_key("Name") || c.contains_key("id") =>
        {
            return Kind::State;
        }
        _ => {}
    }
    let named = matches!(c.get("id"), Some(Tag::String(_)));
    if c.contains_key("Pos") && c.contains_key("Motion") {
        Kind::Entity
    } else if named
        && ["x", "y", "z"]
            .iter()
            .all(|k| matches!(c.get(*k), Some(Tag::Int(_))))
    {
        Kind::BlockEntity
    } else if named
        && ["Count", "count", "components"]
            .iter()
            .any(|k| c.contains_key(*k))
    {
        Kind::Item
    } else {
        Kind::Plain
    }
}
fn convert(key: &str, c: &mut Compound, v: i32, issues: &mut Issues) {
    match kind(key, c) {
        Kind::Entity => entity(c, v, issues),
        Kind::BlockEntity => block_entity(c, v, issues),
        Kind::Item => stack(c, v, issues),
        Kind::State => block_state(c, v),
        Kind::Player => player(c, v, issues),
        Kind::Plain => visit(c, v, issues),
    }
}
/// Convert the records below a compound that is not a record itself.
pub(super) fn visit(c: &mut Compound, v: i32, issues: &mut Issues) {
    let id = text(c, "id");
    if id.contains(':') && !id.starts_with("minecraft:") {
        issues.add("custom id", id);
        return;
    }
    visit_children(c, v, issues);
}
pub(super) fn visit_children(c: &mut Compound, v: i32, issues: &mut Issues) {
    // Structure templates keep a block entity beside its palette index.
    let template = c.contains_key("state") && c.contains_key("pos");
    let placed = c.contains_key("blockPos") && c.contains_key("pos");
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
            Tag::Compound(child) if key == "nbt" && template => block_entity(child, v, issues),
            Tag::Compound(child) if key == "nbt" && placed => entity(child, v, issues),
            Tag::Compound(child) => convert(key, child, v, issues),
            Tag::List(List::Compound(ticks))
                if matches!(key.as_str(), "TileTicks" | "block_ticks") =>
            {
                for t in ticks {
                    if let Some(new) = block_id(text(t, "i"), v) {
                        t.insert("i".into(), minecraft(new).into());
                    }
                }
            }
            Tag::List(List::Compound(children)) => {
                for child in children {
                    convert(key, child, v, issues);
                }
            }
            // Several structure palettes, one list of states each.
            Tag::List(List::List(lists)) if key == "palettes" => {
                for list in lists {
                    if let List::Compound(states) = list {
                        for s in states {
                            block_state(s, v);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}
/// Convert one record of a known type. Used by the comparison with the official converter.
pub(super) fn single(kind: &str, tag: Tag, v: i32) -> Option<Tag> {
    let issues = &mut Issues::default();
    let mut c = match tag {
        Tag::String(s) if kind == "text_component" => {
            return Some(if v < 4325 {
                message::parse(&s)
            } else {
                s.into()
            });
        }
        Tag::Compound(c) => c,
        t => return Some(t),
    };
    match kind {
        "item_stack" => stack(&mut c, v, issues),
        "entity" => entity(&mut c, v, issues),
        "block_entity" => block_entity(&mut c, v, issues),
        "block_state" => block_state(&mut c, v),
        "player" => player(&mut c, v, issues),
        "poi_chunk" => progress::points(&mut c, v),
        "stats" | "advancements" => {
            // The same rules as for the JSON files, which hold no other number types.
            for (key, tag) in std::mem::take(&mut c) {
                let Tag::Compound(mut inner) = tag else {
                    c.insert(key, tag);
                    continue;
                };
                if kind == "stats" {
                    for (kind, ids) in inner.iter_mut() {
                        if let Tag::Compound(ids) = ids {
                            *ids = std::mem::take(ids)
                                .into_iter()
                                .map(|(id, n)| (progress::stat(kind, &id, v), n))
                                .collect();
                        }
                    }
                    c.insert(key, inner.into());
                } else {
                    if let Some(old) = compound_mut(&mut inner, "criteria") {
                        *old = std::mem::take(old)
                            .into_iter()
                            .map(|(n, when)| (progress::criterion_of(&key, &n, v), when))
                            .collect();
                    }
                    c.insert(progress::advancement(&key, v), inner.into());
                }
            }
        }
        _ if kind.starts_with("saved_data_") => {
            let name = match &kind[11..] {
                "tickets" => "chunk_tickets",
                "map_index" => "index",
                name => name,
            };
            progress::saved(name, compound_mut(&mut c, "data")?, v);
        }
        "structure" | "entity_chunk" | "hotbar" => visit(&mut c, v, issues),
        _ => return None,
    }
    Some(c.into())
}
#[cfg(test)]
mod tests {
    use super::*;
    use ferrite_nbt::snbt;
    /// Inputs written for this test, with results that agreed with the official 26.3 converter
    /// (see `examples/compare_records.rs`).
    #[test]
    fn agrees_with_the_official_converter() {
        for line in include_str!("cases.tsv").lines() {
            let cells: Vec<_> = line.split('\t').collect();
            let [kind, version, input, expected] = cells[..] else {
                panic!("{line}")
            };
            let ours = single(kind, snbt::parse(input).unwrap(), version.parse().unwrap());
            assert_eq!(
                ours.as_ref().map(snbt::format).as_deref(),
                Some(expected),
                "{kind} {version} {input}"
            );
        }
    }
    #[test]
    fn a_locked_container_still_opens_with_its_key() {
        let old = snbt::parse(r#"{id:"minecraft:chest",x:1,y:2,z:3,Lock:"key"}"#).unwrap();
        let new = snbt::parse(
            r#"{id:"minecraft:chest",x:1,y:2,z:3,lock:{components:{"minecraft:custom_name":"key"}}}"#,
        );
        assert_eq!(single("block_entity", old, 3465), new.ok());
    }
}
