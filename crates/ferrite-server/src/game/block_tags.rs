//! Block and item tags (`data/minecraft/tags/{block,item}/*.json`) for block and item
//! predicates (`#minecraft:logs`).
//!
//! Tags are read from the extracted vanilla data once and cached. When data packs change tags,
//! the merged set of [`ferrite_data::tags::live`] answers instead.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, OnceLock, PoisonError, RwLock};

type Members = Arc<HashSet<String>>;

/// Kind, then tag name, so a lookup needs no owned key. World generation asks from every worker,
/// per block in places, hence a read lock.
type Cache = RwLock<HashMap<&'static str, HashMap<String, Option<Members>>>>;

fn cache() -> &'static Cache {
    static CACHE: OnceLock<Cache> = OnceLock::new();
    CACHE.get_or_init(Cache::default)
}

fn tags_root(kind: &str) -> std::path::PathBuf {
    static ROOT: OnceLock<std::path::PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        ferrite_protocol::vanilla_generated_dir(Some(Path::new(env!("CARGO_MANIFEST_DIR"))))
            .join("data/minecraft/tags")
    })
    .join(kind)
}

fn tag_file(kind: &str, name: &str) -> Option<std::sync::Arc<serde_json::Value>> {
    if name.contains("..") {
        return None;
    }
    type JsonCache = RwLock<HashMap<(String, String), Option<std::sync::Arc<serde_json::Value>>>>;
    static CACHE: OnceLock<JsonCache> = OnceLock::new();
    let cache = CACHE.get_or_init(JsonCache::default);
    let key = (kind.to_owned(), name.to_owned());
    if let Some(hit) = cache
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&key)
        .cloned()
    {
        return hit;
    }
    let path = tags_root(kind).join(format!("{name}.json"));
    let parsed = std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .map(std::sync::Arc::new);
    cache
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(key, parsed.clone());
    parsed
}

fn expand(kind: &str, name: &str, depth: u8, out: &mut HashSet<String>) -> bool {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    let Some(json) = tag_file(kind, name) else {
        return false;
    };
    if depth > 16 {
        return true;
    }
    for value in json["values"].as_array().into_iter().flatten() {
        let id = value.as_str().or_else(|| value["id"].as_str());
        let Some(id) = id else { continue };
        if let Some(inner) = id.strip_prefix('#') {
            expand(kind, inner, depth + 1, out);
        } else {
            let id = if id.contains(':') {
                id.to_owned()
            } else {
                format!("minecraft:{id}")
            };
            out.insert(id);
        }
    }
    true
}

/// The block ids a tag (with or without `#` and `minecraft:`) expands to, or `None` when no
/// such tag exists.
pub fn members(tag: &str) -> Option<Members> {
    members_of("block", tag)
}

/// The members of a `block` or `item` tag.
pub fn members_of(kind: &'static str, tag: &str) -> Option<Members> {
    let name = tag.trim_start_matches('#');
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    if let Some(live) = ferrite_data::tags::live() {
        return live.members(kind, name).cloned();
    }
    let cached = cache()
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .get(kind)
        .and_then(|tags| tags.get(name).cloned());
    if let Some(found) = cached {
        return found;
    }
    let mut set = HashSet::new();
    let found = expand(kind, name, 0, &mut set).then(|| Arc::new(set));
    cache()
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .entry(kind)
        .or_default()
        .insert(name.to_owned(), found.clone());
    found
}

/// Whether `registry` has the tag `id`, data packs included.
pub(super) fn has_tag(registry: &str, id: &str) -> bool {
    let kind = registry.strip_prefix("minecraft:").unwrap_or(registry);
    let name = id.strip_prefix("minecraft:").unwrap_or(id);
    if let Some(live) = ferrite_data::tags::live() {
        return live.members(kind, name).is_some();
    }
    tag_file(kind, name).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logs_expands_nested_tags_and_unknown_tags_are_none() {
        let logs = members("#minecraft:logs").expect("logs tag");
        assert!(
            logs.contains("minecraft:oak_log"),
            "nested via logs_that_burn"
        );
        assert!(logs.contains("minecraft:crimson_stem"));
        assert!(!logs.contains("minecraft:stone"));
        assert!(members("logs").is_some(), "namespace and # are optional");
        assert!(members("#minecraft:no_such_tag").is_none());
        let planks = members_of("item", "#minecraft:planks").expect("item tag");
        assert!(planks.contains("minecraft:oak_planks"));
    }
}
