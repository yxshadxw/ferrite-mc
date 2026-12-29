//! Recipes read from merged resources instead of one folder.

use ferrite_recipe::{ItemTags, RecipeBook};
use serde_json::json;
use std::sync::Arc;

#[test]
fn recipes_of_every_namespace_load_and_bad_ones_are_told() {
    let tag = (
        "test:gems".to_owned(),
        Arc::new(json!({"values": ["minecraft:diamond"]})),
    );
    let (tags, _) = ferrite_datapack::resolve_tags(&[tag], &|_| true);
    let file = |id: &str, value| (id.to_owned(), Arc::new(value));
    let files = [
        file("test:bad", json!({"type": "minecraft:crafting_shaped"})),
        file("test:brew", json!({"type": "minecraft:brewing"})),
        file(
            "test:gem",
            json!({"type": "minecraft:crafting_shapeless", "ingredients": ["#test:gems"],
                "result": {"id": "minecraft:stick", "count": 3}}),
        ),
    ];
    let (book, failures) = RecipeBook::from_entries(&files, ItemTags::from_resolved(&tags));
    let failed: Vec<_> = failures.iter().map(|(id, _)| &**id).collect();
    assert_eq!(failed, ["test:bad"]);
    assert_eq!(book.len(), 1);
    let found = book.match_crafting(&[Some("minecraft:diamond")], 1, 1);
    assert_eq!(found.unwrap().id, "test:gem");
}
