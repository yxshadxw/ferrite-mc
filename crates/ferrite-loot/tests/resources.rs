//! Loot tables read from merged resources instead of one folder.

use ferrite_loot::{LootContext, LootTables, Rng};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;

struct Zero;

impl Rng for Zero {
    fn next_int(&mut self, _bound: i32) -> i32 {
        0
    }

    fn next_float(&mut self) -> f32 {
        0.0
    }
}

fn source(files: &[(&str, &str, Value)]) -> BTreeMap<String, Vec<ferrite_datapack::Entry>> {
    let mut out: BTreeMap<String, Vec<_>> = BTreeMap::new();
    for (kind, id, value) in files {
        let files = out.entry((*kind).to_owned()).or_default();
        files.push(((*id).to_owned(), Arc::new(value.clone())));
    }
    out
}

#[test]
fn tables_of_every_namespace_load_and_bad_ones_are_told() {
    let gives =
        |entry: Value| json!({"type": "block", "pools": [{"rolls": 1, "entries": [entry]}]});
    let source = source(&[
        ("tags/item", "test:gems", json!({"values": ["ruby:gem"]})),
        (
            "loot_table",
            "minecraft:blocks/dirt",
            gives(json!({"type": "loot_table", "value": "test:own"})),
        ),
        (
            "loot_table",
            "test:own",
            gives(json!({"type": "tag", "items": "#test:gems", "expand": true})),
        ),
        (
            "loot_table",
            "test:slab",
            json!({"type": "minecraft:block", "pools": [{"rolls": 1, "entries": [{
                "type": "minecraft:item", "name": "stone",
                "conditions": [{"condition": "minecraft:block_state_property",
                    "block": "minecraft:stone_slab", "properties": {"type": "double"}}]
            }]}]}),
        ),
        ("loot_table", "test:list", json!([])),
        (
            "loot_table",
            "test:loop",
            gives(json!({"type": "minecraft:loot_table", "value": "test:loop"})),
        ),
        (
            "loot_table",
            "test:odd",
            gives(json!({"type": "minecraft:nothing_known"})),
        ),
    ]);
    let (tables, failures) = LootTables::from_source(&source);
    let failed: Vec<_> = failures.iter().map(|(id, _)| &**id).collect();
    assert_eq!(failed, ["test:list", "test:loop"]);
    let drops = tables
        .get("minecraft:blocks/dirt")
        .unwrap()
        .roll(&LootContext::default(), &mut Zero);
    assert_eq!(drops, [("ruby:gem".to_owned(), 1)]);
    assert!(tables.unsupported_in("test:own").is_empty());
    assert_eq!(
        tables.unsupported_in("test:odd"),
        ["entry:minecraft:nothing_known"]
    );
    let context = LootContext {
        block_state: BTreeMap::from([("type".to_owned(), "double".to_owned())]),
        ..LootContext::default()
    };
    let slab = tables.get("test:slab").unwrap();
    assert_eq!(slab.roll(&context, &mut Zero).len(), 1);
}
