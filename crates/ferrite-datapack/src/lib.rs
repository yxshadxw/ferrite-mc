//! Data packs as one resource tree: the generated vanilla data with every enabled pack on top.
//!
//! [`Pack`] opens a folder or a ZIP and works out its overlays and filters. [`Resources`] merges
//! packs over the vanilla data, lowest priority first: a later file replaces an earlier one, tag
//! files add up unless they say `replace`, and a pack's filter hides matching files of
//! everything below it. Loaders read the result through [`Source`], so the same loader serves a
//! plain directory and a set of packs.

mod pack;
mod stage;

pub use pack::{DATA_VERSION, Filter, Pack, is_pack};
pub use stage::{MARKER, Staged, stage};

use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// One resource: its id (`ns:path`) and its JSON.
pub type Entry = (String, Arc<Value>);

/// Where a loader gets its files from.
pub trait Source {
    /// Every file of `kind` (`loot_table`, `tags/item`, ...), sorted by id. A kind without files
    /// is empty.
    fn entries(&self, kind: &str) -> Vec<Entry>;
}

/// A file that could not be used, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub path: PathBuf,
    pub reason: String,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path.display(), self.reason)
    }
}

/// A `data` folder read as it is, every time it is asked. Files that cannot be read are logged
/// and left out.
#[derive(Debug, Clone)]
pub struct Folder(pub PathBuf);

impl Source for Folder {
    fn entries(&self, kind: &str) -> Vec<Entry> {
        let resources = Resources::load::<Pack>(&self.0, &[], &[kind]);
        for failure in resources.failures() {
            tracing::warn!(%failure, "cannot read a data file");
        }
        resources.entries(kind)
    }
}

impl Source for BTreeMap<String, Vec<Entry>> {
    fn entries(&self, kind: &str) -> Vec<Entry> {
        self.get(kind).cloned().unwrap_or_default()
    }
}

/// Full ids of the members of every tag, sorted.
pub type Tags = BTreeMap<String, Vec<String>>;

/// `id` with the namespace it may leave out.
pub fn full_id(id: &str) -> String {
    if id.contains(':') {
        id.to_owned()
    } else {
        format!("minecraft:{id}")
    }
}

/// Works out the members of every tag among `files` (`TagLoader.build`). A tag that requires an
/// entry `exists` does not know, a tag that is missing or did not load, or itself, does not load;
/// the second list says which and why.
pub fn resolve_tags(
    files: &[Entry],
    exists: &dyn Fn(&str) -> bool,
) -> (Tags, Vec<(String, String)>) {
    struct Build<'a> {
        raw: BTreeMap<&'a str, &'a Value>,
        exists: &'a dyn Fn(&str) -> bool,
        /// `None` while a tag is being worked out and when it did not load.
        done: BTreeMap<String, Option<Vec<String>>>,
        failed: Vec<(String, String)>,
    }
    impl Build<'_> {
        fn tag(&mut self, name: &str) -> bool {
            if let Some(done) = self.done.get(name) {
                return done.is_some();
            }
            let Some(value) = self.raw.get(name).copied() else {
                return false;
            };
            self.done.insert(name.to_owned(), None);
            let mut members = std::collections::BTreeSet::new();
            for entry in value["values"].as_array().into_iter().flatten() {
                let Some(id) = entry.as_str().or_else(|| entry["id"].as_str()) else {
                    continue;
                };
                let required = entry["required"].as_bool().unwrap_or(true);
                let found = match id.strip_prefix('#') {
                    Some(tag) => {
                        let tag = full_id(tag);
                        let found = self.tag(&tag);
                        if let Some(Some(inner)) = self.done.get(&tag) {
                            members.extend(inner.iter().cloned());
                        }
                        found
                    }
                    None => {
                        let id = full_id(id);
                        let found = (self.exists)(&id);
                        if found {
                            members.insert(id);
                        }
                        found
                    }
                };
                if !found && required {
                    self.failed
                        .push((name.to_owned(), format!("missing reference {id}")));
                    return false;
                }
            }
            self.done
                .insert(name.to_owned(), Some(members.into_iter().collect()));
            true
        }
    }
    let mut build = Build {
        raw: files.iter().map(|(id, value)| (&**id, &**value)).collect(),
        exists,
        done: BTreeMap::new(),
        failed: Vec::new(),
    };
    for (name, _) in files {
        build.tag(name);
    }
    let tags = (build.done.into_iter())
        .filter_map(|(name, members)| Some((name, members?)))
        .collect();
    (tags, build.failed)
}

/// The merged files of the kinds asked for.
#[derive(Debug, Clone, Default)]
pub struct Resources {
    kinds: BTreeMap<String, BTreeMap<String, Arc<Value>>>,
    /// Ids a pack added or changed, per kind.
    changed: BTreeMap<String, std::collections::BTreeSet<String>>,
    failures: Vec<Failure>,
}

impl Source for Resources {
    fn entries(&self, kind: &str) -> Vec<Entry> {
        self.kinds
            .get(kind)
            .into_iter()
            .flatten()
            .map(|(id, value)| (id.clone(), Arc::clone(value)))
            .collect()
    }
}

impl Resources {
    /// Reads `kinds` from the vanilla `data` folder and from `packs`, lowest priority first.
    /// A file that cannot be used is left out, keeping what lower packs have, and is listed in
    /// [`Resources::failures`].
    pub fn load<P: std::borrow::Borrow<Pack>>(vanilla: &Path, packs: &[P], kinds: &[&str]) -> Self {
        let mut resources = Self::default();
        for kind in kinds {
            resources.kinds.insert((*kind).to_owned(), BTreeMap::new());
        }
        resources.add_layer(vanilla, kinds, false);
        for pack in packs {
            let pack = pack.borrow();
            resources.hide(pack);
            for layer in pack.layers() {
                resources.add_layer(&layer.join("data"), kinds, true);
            }
        }
        resources
    }

    /// The file `id` of `kind`.
    pub fn get(&self, kind: &str, id: &str) -> Option<&Arc<Value>> {
        self.kinds.get(kind)?.get(id)
    }

    /// Files that could not be used.
    pub fn failures(&self) -> &[Failure] {
        &self.failures
    }

    /// Whether a pack added, changed or hid a file of one of `kinds`.
    pub fn changes(&self, kinds: &[&str]) -> bool {
        kinds
            .iter()
            .any(|kind| self.changed.get(*kind).is_some_and(|ids| !ids.is_empty()))
    }

    /// The files of `kind` a pack added or changed that are there.
    pub fn changed(&self, kind: &str) -> impl Iterator<Item = &str> {
        let files = self.kinds.get(kind);
        (self.changed.get(kind).into_iter().flatten())
            .filter(move |id| files.is_some_and(|files| files.contains_key(*id)))
            .map(String::as_str)
    }

    fn hide(&mut self, pack: &Pack) {
        if pack.filters().is_empty() {
            return;
        }
        for (kind, files) in &mut self.kinds {
            let changed = self.changed.entry(kind.clone()).or_default();
            files.retain(|id, _| {
                let hidden = pack.hides(kind, id, "json");
                if hidden {
                    changed.insert(id.clone());
                }
                !hidden
            });
        }
    }

    fn add_layer(&mut self, data: &Path, kinds: &[&str], pack: bool) {
        for (namespace, dir) in namespaces(data) {
            for kind in kinds {
                for (relative, path) in files_in(&dir.join(kind), "json") {
                    let id = format!("{namespace}:{relative}");
                    match self.add(kind, &id, &path) {
                        Ok(()) if pack => {
                            self.changed
                                .entry((*kind).to_owned())
                                .or_default()
                                .insert(id);
                        }
                        Ok(()) => {}
                        Err(reason) => self.failures.push(Failure { path, reason }),
                    }
                }
            }
        }
    }

    fn add(&mut self, kind: &str, id: &str, path: &Path) -> Result<(), String> {
        let text = std::fs::read(path).map_err(|error| error.to_string())?;
        let mut value: Value = serde_json::from_slice(&text).map_err(|error| error.to_string())?;
        let files = self.kinds.entry(kind.to_owned()).or_default();
        if kind.starts_with("tags/") {
            check_tag(&value)?;
            if value["replace"] != Value::Bool(true)
                && let Some(below) = files.get(id)
            {
                let mut values = below["values"].as_array().cloned().unwrap_or_default();
                values.extend(value["values"].as_array().cloned().unwrap_or_default());
                value = serde_json::json!({ "values": values });
            }
        }
        files.insert(id.to_owned(), Arc::new(value));
        Ok(())
    }
}

/// `TagFile.CODEC`: `values` holds ids, `#tags`, or either with a `required` flag.
fn check_tag(value: &Value) -> Result<(), String> {
    if !matches!(value.get("replace"), None | Some(Value::Bool(_))) {
        return Err("`replace` must be a boolean".into());
    }
    let values = value
        .get("values")
        .and_then(Value::as_array)
        .ok_or("a tag needs a `values` array")?;
    for entry in values {
        let id = match entry {
            Value::Object(map) => {
                if !matches!(map.get("required"), None | Some(Value::Bool(_))) {
                    return Err("`required` must be a boolean".into());
                }
                map.get("id").and_then(Value::as_str)
            }
            other => other.as_str(),
        };
        let id = id.ok_or("a tag entry needs an id")?;
        if !valid_id(id.strip_prefix('#').unwrap_or(id)) {
            return Err(format!("invalid id `{id}`"));
        }
    }
    Ok(())
}

/// Whether `id` is a resource location, with or without a namespace.
pub fn valid_id(id: &str) -> bool {
    let (namespace, path) = id.split_once(':').unwrap_or(("minecraft", id));
    let part = |text: &str, extra: &[u8]| {
        text.bytes().all(|b| {
            b.is_ascii_lowercase()
                || b.is_ascii_digit()
                || b"_-.".contains(&b)
                || extra.contains(&b)
        })
    };
    part(namespace, b"") && !path.is_empty() && part(path, b"/")
}

/// The namespace folders of a `data` folder, sorted.
pub fn namespaces(data: &Path) -> Vec<(String, PathBuf)> {
    let mut found: Vec<_> = std::fs::read_dir(data)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| Some((entry.file_name().to_str()?.to_owned(), entry.path())))
        .collect();
    found.sort();
    found
}

/// Every file below `dir` with `extension`, as its path without the extension, sorted.
pub fn files_in(dir: &Path, extension: &str) -> Vec<(String, PathBuf)> {
    fn visit(dir: &Path, prefix: &str, extension: &str, out: &mut Vec<(String, PathBuf)>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                visit(&path, &format!("{prefix}{name}/"), extension, out);
            } else if path.extension().and_then(|value| value.to_str()) == Some(extension)
                && let Some(stem) = path.file_stem().and_then(|stem| stem.to_str())
                && !format!("{prefix}{stem}").contains(stage::NAMESPACE_MARK)
            {
                out.push((format!("{prefix}{stem}"), path));
            }
        }
    }
    let mut out = Vec::new();
    visit(dir, "", extension, &mut out);
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, file: &str, text: &str) {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn ids(resources: &Resources, kind: &str) -> Vec<String> {
        resources.entries(kind).into_iter().map(|e| e.0).collect()
    }

    const KINDS: &[&str] = &["loot_table", "tags/item"];

    #[test]
    fn packs_add_replace_and_hide_files() {
        let root = tempfile::tempdir().unwrap();
        let vanilla = root.path().join("vanilla");
        write(
            &vanilla,
            "minecraft/loot_table/blocks/dirt.json",
            r#"{"from":"vanilla"}"#,
        );
        write(
            &vanilla,
            "minecraft/loot_table/blocks/stone.json",
            r#"{"from":"vanilla"}"#,
        );
        let (low, high) = (root.path().join("low"), root.path().join("high"));
        write(
            &low,
            "data/minecraft/loot_table/blocks/dirt.json",
            r#"{"from":"low"}"#,
        );
        write(&low, "data/test/loot_table/own.json", r#"{"from":"low"}"#);
        write(&high, "data/test/loot_table/top.json", r#"{"from":"high"}"#);
        write(
            &high,
            "pack.mcmeta",
            r#"{"pack":{"min_format":121,"max_format":121},"filter":{"block":[{"namespace":"minecraft","path":"loot_table/blocks/stone\\.json"}]}}"#,
        );
        let packs = [Pack::open(&low).unwrap(), Pack::open(&high).unwrap()];
        let resources = Resources::load(&vanilla, &packs, KINDS);
        assert_eq!(resources.failures(), []);
        assert_eq!(
            ids(&resources, "loot_table"),
            ["minecraft:blocks/dirt", "test:own", "test:top"]
        );
        let dirt = resources
            .get("loot_table", "minecraft:blocks/dirt")
            .unwrap();
        assert_eq!(dirt["from"], "low");
        assert!(resources.changes(&["loot_table"]));
        assert!(!resources.changes(&["tags/item"]));
    }

    #[test]
    fn a_tag_with_a_missing_requirement_does_not_load() {
        let tag = |name: &str, values: Value| {
            let value = serde_json::json!({ "values": values });
            (name.to_owned(), Arc::new(value))
        };
        let files = [
            tag("t:all", serde_json::json!(["#t:ok", "stick"])),
            tag("t:bad", serde_json::json!(["#t:none"])),
            tag("t:loop", serde_json::json!(["#t:loop"])),
            tag("t:needs_bad", serde_json::json!(["#t:bad"])),
            tag(
                "t:ok",
                serde_json::json!(["apple", {"id": "#t:none", "required": false}, {"id": "t:x", "required": false}]),
            ),
        ];
        let (tags, failed) = resolve_tags(&files, &|id| id != "t:x");
        assert_eq!(tags["t:all"], ["minecraft:apple", "minecraft:stick"]);
        assert_eq!(tags["t:ok"], ["minecraft:apple"]);
        assert_eq!(tags.len(), 2);
        let failed: Vec<_> = failed.iter().map(|(name, _)| &**name).collect();
        assert_eq!(failed, ["t:bad", "t:loop", "t:needs_bad"]);
    }

    #[test]
    fn tags_add_up_until_one_replaces() {
        let root = tempfile::tempdir().unwrap();
        let vanilla = root.path().join("vanilla");
        write(
            &vanilla,
            "minecraft/tags/item/logs.json",
            r#"{"values":["oak_log"]}"#,
        );
        let (a, b) = (root.path().join("a"), root.path().join("b"));
        write(
            &a,
            "data/minecraft/tags/item/logs.json",
            r#"{"values":["stick"]}"#,
        );
        write(
            &b,
            "data/minecraft/tags/item/logs.json",
            r#"{"replace":true,"values":["apple"]}"#,
        );
        let (a, b) = (Pack::open(&a).unwrap(), Pack::open(&b).unwrap());
        let logs = |packs: &[Pack]| {
            let resources = Resources::load(&vanilla, packs, KINDS);
            resources.get("tags/item", "minecraft:logs").unwrap()["values"].clone()
        };
        assert_eq!(
            logs(std::slice::from_ref(&a)),
            serde_json::json!(["oak_log", "stick"])
        );
        assert_eq!(logs(&[a, b]), serde_json::json!(["apple"]));
    }

    #[test]
    fn a_bad_file_is_reported_and_leaves_the_lower_one() {
        let root = tempfile::tempdir().unwrap();
        let vanilla = root.path().join("vanilla");
        write(
            &vanilla,
            "minecraft/loot_table/a.json",
            r#"{"from":"vanilla"}"#,
        );
        let pack = root.path().join("pack");
        write(&pack, "data/minecraft/loot_table/a.json", "{");
        write(
            &pack,
            "data/test/tags/item/bad.json",
            r#"{"values":["Not An Id"]}"#,
        );
        write(&pack, "data/test/tags/item/none.json", "{}");
        let packs = [Pack::open(&pack).unwrap()];
        let resources = Resources::load(&vanilla, &packs, KINDS);
        assert_eq!(resources.failures().len(), 3, "{:?}", resources.failures());
        assert_eq!(
            resources.get("loot_table", "minecraft:a").unwrap()["from"],
            "vanilla"
        );
        assert!(!resources.changes(KINDS));
    }
}
