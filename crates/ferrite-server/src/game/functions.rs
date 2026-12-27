//! Datapack functions: `.mcfunction` loading, tags, macros and the `/function` command.
//!
//! The loader reads `<world>/datapacks/*/data/<namespace>/function/**/*.mcfunction` and the
//! matching `tags/function` JSON files, so a world can ship a datapack without a jar. A
//! function line runs through the server command tree on the calling thread and its actions
//! join the caller's action channel, exactly like a command typed by that source.

mod archive;
use super::commands::Source;
use super::commands_data::SourceKind;
use ferrite_command::{
    ArgumentType, CommandContext, CommandDispatcher, CommandError, NodeBuilder, NodeId, argument,
    literal,
};
use ferrite_nbt::{Compound, Tag, snbt};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The vanilla tag run once after startup.
pub const LOAD_TAG: &str = "minecraft:load";
/// The vanilla tag run at the start of every tick.
pub const TICK_TAG: &str = "minecraft:tick";
/// One parsed `.mcfunction` file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Function {
    /// Command lines, with comments, blank lines and continuation backslashes removed.
    pub lines: Vec<String>,
    /// Whether at least one line starts with `$` and takes macro arguments.
    pub macros: bool,
}

impl Function {
    /// Parses a function file (`CommandFunction.fromLines`). A line ending in `\` continues on the
    /// next one; lines that start with `#` are comments. The error names what vanilla rejects.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut function = Self::default();
        let mut lines = text.lines().enumerate();
        while let Some((index, line)) = lines.next() {
            let number = index + 1;
            let mut line = java_trim(line).to_owned();
            while line.ends_with('\\') {
                let Some((_, next)) = lines.next() else {
                    return Err("Line continuation at end of file".into());
                };
                line.pop();
                line.push_str(java_trim(next));
            }
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line.starts_with('/') {
                return Err(format!(
                    "Unknown or invalid command '{line}' on line {number}"
                ));
            }
            if let Some(template) = line.strip_prefix('$') {
                variables(template)
                    .map_err(|error| format!("{error} in macro line {number}: '{line}'"))?;
                function.macros = true;
            }
            function.lines.push(line);
        }
        Ok(function)
    }

    /// Whether every line without macro arguments is a command `tree` knows.
    fn check(&self, tree: &CommandDispatcher<Source>, source: &Source) -> Result<(), CommandError> {
        for line in self.lines.iter().filter(|line| !line.starts_with('$')) {
            tree.check(&tree.parse(line, source.clone()))?;
        }
        Ok(())
    }

    /// The command lines to run, with macro arguments put in
    /// (`CommandFunction.instantiate`).
    fn instantiate(
        &self,
        id: &str,
        arguments: Option<&Compound>,
        source: &Source,
    ) -> Result<Vec<String>, CommandError> {
        if !self.macros {
            return Ok(self.lines.clone());
        }
        let failed = |key: &'static str, args: Vec<String>| {
            let reason = super::commands::failure(key, args).to_string();
            super::commands::failure(
                "commands.function.instantiationFailure",
                vec![id.to_owned(), reason],
            )
        };
        let Some(arguments) = arguments else {
            return Err(failed(
                "commands.function.error.missing_arguments",
                vec![id.to_owned()],
            ));
        };
        let mut lines = Vec::with_capacity(self.lines.len());
        for line in &self.lines {
            let Some(template) = line.strip_prefix('$') else {
                lines.push(line.clone());
                continue;
            };
            let line = substitute(template, arguments).map_err(|name| {
                failed(
                    "commands.function.error.missing_argument",
                    vec![id.to_owned(), name],
                )
            })?;
            if let Some(tree) = &source.tree
                && let Err(error) = tree.check(&tree.parse(&line, source.clone()))
            {
                return Err(failed(
                    "commands.function.error.parse",
                    vec![id.to_owned(), line, error.to_string()],
                ));
            }
            lines.push(line);
        }
        Ok(lines)
    }
}

/// `String.trim`: everything up to the space character goes, on both ends.
fn java_trim(line: &str) -> &str {
    line.trim_matches(|c: char| c <= ' ')
}

/// The macro variables of a line (`StringTemplate.fromString`), with their places in it.
fn variables(template: &str) -> Result<Vec<(std::ops::Range<usize>, &str)>, String> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(start) = template[from..].find("$(").map(|at| from + at) {
        let Some(end) = template[start..].find(')').map(|at| start + at) else {
            return Err("Unterminated macro variable".into());
        };
        let name = &template[start + 2..end];
        if !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
            return Err(format!("Invalid macro variable name '{name}'"));
        }
        found.push((start..end + 1, name));
        from = end + 1;
    }
    if found.is_empty() {
        return Err("No variables in macro".into());
    }
    Ok(found)
}

/// Puts the compound's values in place of every `$(name)` of a macro line. The error is the name
/// of a missing argument.
pub fn substitute(template: &str, arguments: &Compound) -> Result<String, String> {
    let mut out = String::with_capacity(template.len());
    let mut from = 0;
    for (range, name) in variables(template).unwrap_or_default() {
        let value = arguments.get(name).ok_or_else(|| name.to_owned())?;
        out.push_str(&template[from..range.start]);
        out.push_str(&argument_text(value));
        from = range.end;
    }
    out.push_str(&template[from..]);
    Ok(out)
}

/// `MacroFunction.stringify`: strings as they are, numbers without a type suffix and with at most
/// 15 decimals.
fn argument_text(tag: &Tag) -> String {
    let decimal = |value: f64| {
        let short = value.to_string();
        match short.split_once('.') {
            Some((_, decimals)) if decimals.len() > 15 => format!("{value:.15}")
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_owned(),
            _ => short,
        }
    };
    match tag {
        Tag::String(text) => text.clone(),
        Tag::Byte(value) => value.to_string(),
        Tag::Short(value) => value.to_string(),
        Tag::Int(value) => value.to_string(),
        Tag::Long(value) => value.to_string(),
        Tag::Float(value) => decimal(f64::from(*value)),
        Tag::Double(value) => decimal(*value),
        other => snbt::format(other),
    }
}

/// One entry of a tag file: a function, or a `#tag` whose functions join.
#[derive(Debug, Clone, PartialEq)]
struct TagEntry {
    id: String,
    required: bool,
}

/// Every function and function tag loaded from one world's `datapacks` folder.
#[derive(Debug, Clone, Default)]
pub struct FunctionStore {
    pack_failed: bool,
    functions: BTreeMap<String, Function>,
    tag_files: BTreeMap<String, Vec<TagEntry>>,
    /// The functions of every tag that loaded.
    tags: BTreeMap<String, Vec<String>>,
    /// `data/<ns>/item_modifier/**/*.json`; a file that fails to load keeps its reason.
    item_modifiers:
        BTreeMap<String, Result<std::sync::Arc<super::item_modifier::ItemModifier>, String>>,
    /// `data/<ns>/predicate/**/*.json`, raw JSON, later packs overriding earlier ones.
    predicates: BTreeMap<String, serde_json::Value>,
    /// `data/<ns>/test_instance/**/*.json`, raw JSON, for `/test`.
    test_instances: BTreeMap<String, serde_json::Value>,
}

impl FunctionStore {
    /// Loads `<world>/datapacks/*`, later packs overriding earlier ones. A world without a
    /// datapacks folder (or a memory-only world) gives an empty store.
    #[cfg(test)]
    pub fn load(world: Option<&Path>) -> Self {
        Self::load_with_disabled(world, &BTreeSet::new())
    }

    /// Loads every pack except the disabled ones. `/datapack disable` persists its choice in
    /// `<world>/datapacks/.ferrite-disabled` and reloads through this function.
    pub fn load_with_disabled(world: Option<&Path>, disabled: &BTreeSet<String>) -> Self {
        let mut store = Self::default();
        let Some(packs) = world.map(|world| world.join("datapacks")) else {
            return store;
        };
        let Ok(entries) = std::fs::read_dir(&packs) else {
            return store;
        };
        let mut packs: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| archive::is_pack(path))
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| !disabled.contains(name))
            })
            .collect();
        packs.sort();
        // `/datapack enable ... first|last|before|after` persists a load order; packs it does
        // not mention keep their alphabetical place after the ordered ones. Later packs
        // override earlier ones.
        let order = world.map(read_order).unwrap_or_default();
        let rank = |path: &PathBuf| {
            path.file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| order.iter().position(|ordered| ordered == name))
                .unwrap_or(usize::MAX)
        };
        packs.sort_by_key(rank);
        for pack in packs {
            if pack.is_dir() {
                store.load_pack(&pack);
            } else {
                match archive::stage(&pack) {
                    Ok(root) => store.load_pack(root.path()),
                    Err(error) => {
                        store.pack_failed = true;
                        tracing::warn!(%error, path=%pack.display(),"cannot load data pack")
                    }
                }
            }
        }
        store.resolve_tags();
        store
    }

    /// Drops the functions with a line `source` cannot run, and the tags that needed them.
    pub fn verify(&mut self, tree: &CommandDispatcher<Source>, source: &Source) {
        let mut invalid = false;
        self.functions
            .retain(|id, function| match function.check(tree, source) {
                Ok(()) => true,
                Err(error) => {
                    tracing::error!(%error, function = %id, "Failed to load function");
                    invalid = true;
                    false
                }
            });
        self.pack_failed |= invalid;
        self.resolve_tags();
    }

    /// Works out the functions of every tag (`TagLoader.build`). A tag that requires something
    /// missing does not load at all.
    fn resolve_tags(&mut self) {
        fn members(
            store: &FunctionStore,
            id: &str,
            path: &mut Vec<String>,
            out: &mut Vec<String>,
        ) -> Result<(), String> {
            let entries = store.tag_files.get(id).ok_or_else(|| format!("#{id}"))?;
            if path.iter().any(|seen| seen == id) {
                return Err(format!("#{id}"));
            }
            path.push(id.to_owned());
            for entry in entries {
                let found = match entry.id.strip_prefix('#') {
                    Some(tag) => {
                        let mut nested = Vec::new();
                        members(store, tag, path, &mut nested).map(|()| nested)
                    }
                    None if store.functions.contains_key(&entry.id) => Ok(vec![entry.id.clone()]),
                    None => Err(entry.id.clone()),
                };
                match found {
                    Ok(found) => {
                        for id in found {
                            if !out.contains(&id) {
                                out.push(id);
                            }
                        }
                    }
                    Err(missing) if entry.required => return Err(missing),
                    Err(_) => {}
                }
            }
            path.pop();
            Ok(())
        }
        let mut tags = BTreeMap::new();
        for id in self.tag_files.keys() {
            let mut out = Vec::new();
            match members(self, id, &mut Vec::new(), &mut out) {
                Ok(()) => {
                    tags.insert(id.clone(), out);
                }
                Err(missing) => {
                    self.pack_failed = true;
                    tracing::error!("Couldn't load tag {id}: missing reference {missing}");
                }
            }
        }
        self.tags = tags;
    }

    fn load_pack(&mut self, pack: &Path) {
        match archive::metadata(pack) {
            Ok(metadata) => {
                if !metadata.filters.is_empty() {
                    let keep = |id: &str, kind: &str, extension: &str| {
                        let Some((namespace, key)) = id.split_once(':') else {
                            return true;
                        };
                        let path = format!("{kind}/{key}.{extension}");
                        !metadata
                            .filters
                            .iter()
                            .any(|rule| rule.excludes(namespace, &path))
                    };
                    self.functions
                        .retain(|id, _| keep(id, "function", "mcfunction"));
                    self.tag_files
                        .retain(|id, _| keep(id, "tags/function", "json"));
                    self.item_modifiers
                        .retain(|id, _| keep(id, "item_modifier", "json"));
                    self.predicates
                        .retain(|id, _| keep(id, "predicate", "json"));
                    self.test_instances
                        .retain(|id, _| keep(id, "test_instance", "json"));
                }
                for path in metadata.layers {
                    self.load_layer(&path);
                }
            }
            Err(error) => {
                self.pack_failed = true;
                tracing::warn!(%error,path=%pack.display(),"invalid pack metadata");
            }
        }
    }

    fn load_layer(&mut self, pack: &Path) {
        let data = pack.join("data");
        let Ok(namespaces) = std::fs::read_dir(&data) else {
            return;
        };
        let mut namespaces: Vec<PathBuf> = namespaces
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect();
        namespaces.sort();
        for namespace in namespaces {
            let Some(name) = namespace
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_owned)
            else {
                continue;
            };
            for (relative, path) in files_in(&namespace.join("function"), "mcfunction") {
                let id = format!("{name}:{relative}");
                match std::fs::read_to_string(&path)
                    .map_err(|error| error.to_string())
                    .and_then(|text| Function::parse(&text))
                {
                    Ok(function) => {
                        self.functions.insert(id, function);
                    }
                    Err(error) => {
                        tracing::error!(%error, function = %id, "Failed to load function");
                        self.functions.remove(&id);
                        self.pack_failed = true;
                    }
                }
            }
            for (relative, path) in files_in(&namespace.join("item_modifier"), "json") {
                let id = format!("{name}:{relative}");
                let loaded = std::fs::read_to_string(&path)
                    .map_err(|error| error.to_string())
                    .and_then(|text| super::item_modifier::ItemModifier::parse(&text))
                    .map(std::sync::Arc::new);
                if let Err(reason) = &loaded {
                    tracing::warn!(%reason, modifier = %id, "item modifier cannot be used");
                    self.pack_failed = true;
                }
                self.item_modifiers.insert(id, loaded);
            }
            for (kind, target) in [
                ("test_instance", &mut self.test_instances),
                ("predicate", &mut self.predicates),
            ] {
                for (relative, path) in files_in(&namespace.join(kind), "json") {
                    match std::fs::read_to_string(&path)
                        .map_err(|error| error.to_string())
                        .and_then(|text| serde_json::from_str(&text).map_err(|e| e.to_string()))
                    {
                        Ok(value) => {
                            target.insert(format!("{name}:{relative}"), value);
                        }
                        Err(reason) => {
                            self.pack_failed = true;
                            tracing::warn!(%reason, resource = kind, path = %path.display(), "cannot read pack resource");
                        }
                    }
                }
            }
            for (relative, path) in files_in(&namespace.join("tags/function"), "json") {
                self.load_tag(&format!("{name}:{relative}"), &path);
            }
        }
    }

    fn load_tag(&mut self, id: &str, path: &Path) {
        let Ok(text) = std::fs::read_to_string(path) else {
            self.pack_failed = true;
            tracing::warn!(path = %path.display(), "cannot read function tag");
            return;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
            self.pack_failed = true;
            tracing::warn!(path = %path.display(), "invalid function tag");
            return;
        };
        let Some(values) = value.get("values").and_then(serde_json::Value::as_array) else {
            self.pack_failed = true;
            tracing::warn!(path = %path.display(), "function tag has no values array");
            return;
        };
        let replace = value
            .get("replace")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        let tag = self.tag_files.entry(id.to_owned()).or_default();
        if replace {
            tag.clear();
        }
        for value in values {
            let (id, required) = match value {
                serde_json::Value::String(id) => (Some(id.as_str()), true),
                serde_json::Value::Object(map) => (
                    map.get("id").and_then(serde_json::Value::as_str),
                    map.get("required")
                        .and_then(serde_json::Value::as_bool)
                        .unwrap_or(true),
                ),
                _ => (None, true),
            };
            if let Some(id) = id {
                tag.push(TagEntry {
                    id: match id.strip_prefix('#') {
                        Some(tag) => format!("#{}", namespaced(tag)),
                        None => namespaced(id),
                    },
                    required,
                });
            } else {
                self.pack_failed = true;
                tracing::warn!(path = %path.display(), "invalid function tag entry");
            }
        }
    }

    /// The item modifier `id` (`ns:path`), or the reason it could not be loaded. `None` when no pack has it.
    pub fn item_modifier(
        &self,
        id: &str,
    ) -> Option<&Result<std::sync::Arc<super::item_modifier::ItemModifier>, String>> {
        self.item_modifiers.get(id)
    }

    /// The datapack test instances, by id.
    pub fn test_instances(&self) -> &BTreeMap<String, serde_json::Value> {
        &self.test_instances
    }

    /// The datapack predicate `id` (`ns:path`), if a loaded pack defines it.
    pub fn predicate(&self, id: &str) -> Option<&serde_json::Value> {
        self.predicates.get(id)
    }

    pub fn get(&self, name: &str) -> Option<&Function> {
        self.functions.get(name)
    }

    pub fn tag(&self, name: &str) -> Option<&[String]> {
        self.tags.get(name).map(Vec::as_slice)
    }

    pub fn function_names(&self) -> impl Iterator<Item = &str> {
        self.functions.keys().map(String::as_str)
    }

    pub fn tag_names(&self) -> impl Iterator<Item = &str> {
        self.tags.keys().map(String::as_str)
    }
}

/// Folder names of every data pack in `<world>/datapacks`.
pub fn datapack_names(world: Option<&Path>) -> Vec<String> {
    let Some(world) = world else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(world.join("datapacks")) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|entry| archive::is_pack(&entry.path()))
        .filter_map(|entry| entry.file_name().to_str().map(str::to_owned))
        // `.ferrite-disabled` is this server's own marker file, not a pack.
        .filter(|name| !name.starts_with('.'))
        .collect();
    names.sort();
    names
}

fn disabled_path(world: &Path) -> PathBuf {
    world.join("datapacks/.ferrite-disabled")
}

/// Pack folder names disabled by `/datapack disable`.
pub fn read_disabled(world: &Path) -> BTreeSet<String> {
    std::fs::read_to_string(disabled_path(world))
        .map(|text| {
            text.lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn order_path(world: &Path) -> PathBuf {
    world.join("datapacks/.ferrite-order")
}

/// The load order `/datapack enable` persisted, lowest priority first.
pub fn read_order(world: &Path) -> Vec<String> {
    std::fs::read_to_string(order_path(world))
        .map(|text| {
            text.lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

pub fn write_order(world: &Path, order: &[String]) -> std::io::Result<()> {
    let dir = world.join("datapacks");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(order_path(world), order.join("\n"))
}

/// Every pack on disk in load order (lowest priority first): the persisted order, then the
/// rest alphabetically.
pub fn ordered_packs(world: &Path) -> Vec<String> {
    let mut packs = datapack_names(Some(world));
    let order = read_order(world);
    packs.sort_by_key(|name| order.iter().position(|o| o == name).unwrap_or(usize::MAX));
    packs
}

/// One feedback line: translation key and its arguments.
pub type PackFeedback = (&'static str, Vec<String>);

fn pack_name(raw: &str) -> &str {
    raw.strip_prefix("file/").unwrap_or(raw)
}

/// `Pack.getChatLink`: packs with where they come from.
fn pack_labels(packs: &[String]) -> String {
    let label = |pack: &String| match pack.as_str() {
        "vanilla" => "[vanilla (built-in)]".to_owned(),
        _ => format!("[file/{pack} (world)]"),
    };
    packs.iter().map(label).collect::<Vec<_>>().join(", ")
}

/// `/datapack list [available|enabled]`. Includes the built-in `vanilla` pack alongside the
/// world's `datapacks` folder.
pub fn datapack_list(
    world: Option<&Path>,
    kind: super::commands_server::DatapackListKind,
) -> Vec<PackFeedback> {
    use super::commands_server::DatapackListKind as Kind;
    let packs = world.map(ordered_packs).unwrap_or_default();
    let disabled = world.map(read_disabled).unwrap_or_default();
    let (available, mut enabled): (Vec<String>, Vec<String>) =
        packs.into_iter().partition(|pack| disabled.contains(pack));
    if !enabled.iter().any(|p| p == "vanilla") {
        enabled.insert(0, "vanilla".to_owned());
    }
    let mut out = Vec::new();
    if kind != Kind::Available {
        if enabled.is_empty() {
            out.push(("commands.datapack.list.enabled.none", Vec::new()));
        } else {
            out.push((
                "commands.datapack.list.enabled.success",
                vec![enabled.len().to_string(), pack_labels(&enabled)],
            ));
        }
    }
    if kind != Kind::Enabled {
        if available.is_empty() {
            out.push(("commands.datapack.list.available.none", Vec::new()));
        } else {
            out.push((
                "commands.datapack.list.available.success",
                vec![available.len().to_string(), pack_labels(&available)],
            ));
        }
    }
    out
}

/// `/datapack enable|disable`. `Err` carries the failure line, `Ok` the success line.
pub fn datapack_set(
    world: &Path,
    pack: &str,
    enable: bool,
    placement: &super::commands_server::PackPlacement,
) -> Result<PackFeedback, PackFeedback> {
    use super::commands_server::PackPlacement as Placement;
    let typed = pack.to_owned();
    let pack = pack_name(pack).to_owned();
    if pack == "vanilla" {
        return Err((
            if enable {
                "commands.datapack.enable.failed"
            } else {
                "commands.datapack.disable.failed"
            },
            vec![pack],
        ));
    }
    let mut order = ordered_packs(world);
    if !order.contains(&pack) {
        return Err(("commands.datapack.unknown", vec![typed]));
    }
    let mut disabled = read_disabled(world);
    let already = !disabled.contains(&pack);
    if enable == already {
        let key = if enable {
            "commands.datapack.enable.failed"
        } else {
            "commands.datapack.disable.failed"
        };
        return Err((key, vec![typed]));
    }
    if enable {
        disabled.remove(&pack);
        order.retain(|name| *name != pack);
        let at = match placement {
            Placement::First => 0,
            Placement::Last => order.len(),
            Placement::Before(other) | Placement::After(other) => {
                let Some(index) = order.iter().position(|name| name == pack_name(other)) else {
                    return Err(("commands.datapack.unknown", vec![other.to_owned()]));
                };
                if matches!(placement, Placement::Before(_)) {
                    index
                } else {
                    index + 1
                }
            }
        };
        order.insert(at, pack.clone());
    } else {
        disabled.insert(pack.clone());
    }
    let io = |error: std::io::Error| ("commands.reload.failure", vec![error.to_string()]);
    write_disabled(world, &disabled).map_err(io)?;
    write_order(world, &order).map_err(io)?;
    let key = if enable {
        "commands.datapack.modify.enable"
    } else {
        "commands.datapack.modify.disable"
    };
    Ok((key, vec![pack_labels(&[pack])]))
}

/// `/datapack create <id> <description>`: an empty pack with the current data-pack format.
/// The invalid-name rules (path separators, control characters, leading dot) are inferred from
/// the lang keys; vanilla's exact check is not in the extracted data.
pub fn datapack_create(world: &Path, id: &str, description: &str) -> PackFeedback {
    let invalid = id.is_empty()
        || id.starts_with('.')
        || id
            .chars()
            .any(|c| c.is_control() || "/\\:*?\"<>|".contains(c));
    if invalid {
        return ("commands.datapack.create.invalid_name", vec![id.to_owned()]);
    }
    let dir = world.join("datapacks").join(id);
    if dir.exists() {
        return (
            "commands.datapack.create.already_exists",
            vec![id.to_owned()],
        );
    }
    let description = serde_json::from_str::<serde_json::Value>(description)
        .unwrap_or_else(|_| serde_json::Value::String(description.to_owned()));
    let mcmeta = serde_json::json!({
        "pack": { "description": description, "min_format": 121, "max_format": 121 }
    });
    let write = std::fs::create_dir_all(&dir).and_then(|()| {
        std::fs::write(
            dir.join("pack.mcmeta"),
            serde_json::to_string_pretty(&mcmeta).unwrap_or_default(),
        )
    });
    match write {
        Ok(()) => ("commands.datapack.create.success", vec![id.to_owned()]),
        Err(_) => ("commands.datapack.create.io_failure", vec![id.to_owned()]),
    }
}

/// Persists disabled pack names. Ferrite has no `level.dat` data-pack settings yet, so this
/// small marker file is the host-side equivalent.
pub fn write_disabled(world: &Path, disabled: &BTreeSet<String>) -> std::io::Result<()> {
    let dir = world.join("datapacks");
    std::fs::create_dir_all(&dir)?;
    let text = disabled.iter().cloned().collect::<Vec<_>>().join("\n");
    std::fs::write(disabled_path(world), text)
}

/// Loads the functions of `world` that `tree` can run, honouring the disabled packs.
pub fn load_verified(
    world: Option<&Path>,
    state: &Arc<std::sync::Mutex<super::commands::GameState>>,
    tree: &CommandDispatcher<Source>,
) -> FunctionStore {
    let disabled = world.map(read_disabled).unwrap_or_default();
    let mut store = FunctionStore::load_with_disabled(world, &disabled);
    let (actions, _unused) = tokio::sync::mpsc::unbounded_channel();
    store.verify(
        tree,
        &Source {
            permission: 2,
            origin: [0.0; 3],
            yaw: 0.0,
            pitch: 0.0,
            uuid: None,
            name: None,
            anchor: ferrite_command::EntityAnchor::Feet,
            dimension: super::Dimension::Overworld,
            world: None,
            dimensions: None,
            admin: None,
            state: Arc::clone(state),
            actions,
            tree: None,
            function_depth: 0,
            silent: true,
            editor: None,
        },
    );
    store
}

/// Reloads the function store from disk.
pub fn reload(
    world: Option<&Path>,
    state: &Arc<std::sync::Mutex<super::commands::GameState>>,
    tree: &CommandDispatcher<Source>,
) {
    let store = load_verified(world, state, tree);
    if store.pack_failed {
        tracing::warn!("data pack validation failed; keeping the live function store");
        return;
    }
    state.lock().unwrap().functions = Arc::new(store);
}

fn files_in(dir: &Path, extension: &str) -> Vec<(String, PathBuf)> {
    fn visit(dir: &Path, prefix: &str, extension: &str, out: &mut Vec<(String, PathBuf)>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                visit(&path, &format!("{prefix}{name}/"), extension, out);
            } else if path.extension().and_then(|value| value.to_str()) == Some(extension) {
                let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
                    continue;
                };
                out.push((format!("{prefix}{stem}"), path));
            }
        }
    }
    let mut out = Vec::new();
    visit(dir, "", extension, &mut out);
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn namespaced(raw: &str) -> String {
    if raw.contains(':') {
        raw.to_owned()
    } else {
        format!("minecraft:{raw}")
    }
}

fn unknown(name: &str) -> CommandError {
    CommandError::failed(super::feedback::render(
        "arguments.function.unknown",
        &[name],
    ))
}

/// What a function told by `return`: whether it succeeded and its value; `None` when it ended
/// without one.
pub type Returned = Option<(bool, i32)>;

/// The functions a `/function` argument names: `ns:name`, `name`, or `#ns:tag`.
fn named(source: &Source, raw: &str) -> Result<Vec<(String, Function)>, CommandError> {
    let store = Arc::clone(&source.state.lock().unwrap().functions);
    let Some(tag) = raw.strip_prefix('#') else {
        let id = namespaced(raw);
        let function = store.get(&id).cloned().ok_or_else(|| unknown(&id))?;
        return Ok(vec![(id, function)]);
    };
    let ids = store.tag(&namespaced(tag)).unwrap_or_default();
    Ok(ids
        .iter()
        .filter_map(|id| Some((id.clone(), store.get(id)?.clone())))
        .collect())
}

/// The source the lines of a function run as (`FunctionCommand.modifySenderForExecution`).
fn function_source(source: &Source) -> Source {
    let mut inner = source.clone();
    inner.permission = inner.permission.min(2);
    inner.silent = true;
    inner.function_depth = source.function_depth + 1;
    inner
}

/// `/function`: says which functions run, runs them, and passes on what they return.
pub fn run_command(
    source: &Source,
    raw: &str,
    arguments: Option<&Compound>,
) -> Result<i32, CommandError> {
    let as_return = ferrite_command::dispatcher::is_captured();
    let functions = named(source, raw)?;
    let say = |key: &'static str, args: Vec<String>| {
        super::commands::send(
            source,
            super::commands::Action::Feedback(super::commands::Feedback::new(key, args)),
        )
    };
    match functions.as_slice() {
        [] => {
            return Err(super::commands::failure(
                "commands.function.scheduled.no_functions",
                vec![namespaced(raw.trim_start_matches('#'))],
            ));
        }
        [(id, _)] => say("commands.function.scheduled.single", vec![id.clone()])?,
        many => {
            let ids: Vec<_> = many.iter().map(|(id, _)| id.as_str()).collect();
            say("commands.function.scheduled.multiple", vec![ids.join(", ")])?
        }
    };
    let single = functions.len() == 1;
    let inner = function_source(source);
    let mut outcome: Returned = None;
    for (id, function) in functions {
        let lines = function.instantiate(&id, arguments, &inner)?;
        let Some((success, value)) = run_lines(&inner, &lines)? else {
            continue;
        };
        say(
            "commands.function.result",
            vec![id.clone(), value.to_string()],
        )?;
        outcome = Some(match outcome {
            None if single || as_return => (success, value),
            None => (true, value),
            Some((_, sum)) => (true, sum.wrapping_add(value)),
        });
        if as_return {
            break;
        }
    }
    ferrite_command::dispatcher::report_outcome(outcome);
    Ok(outcome.map_or(0, |(_, value)| value))
}

/// `execute if function`: the value the first function to return one gives, 0 when none does.
/// `None` when the tag names no function at all.
pub fn condition(source: &Source, raw: &str) -> Result<Option<i32>, CommandError> {
    let functions = named(source, raw)?;
    if functions.is_empty() {
        return Ok(None);
    }
    let inner = function_source(source);
    for (id, function) in functions {
        let lines = function.instantiate(&id, None, &inner)?;
        if let Some((_, value)) = run_lines(&inner, &lines)? {
            return Ok(Some(value));
        }
    }
    Ok(Some(0))
}

/// Runs a scheduled, `load` or `tick` function or `#tag`, as `ServerFunctionManager.execute` does.
pub fn run_unattended(source: &Source, raw: &str) {
    let inner = function_source(source);
    for (id, function) in named(source, raw).unwrap_or_default() {
        if let Ok(lines) = function.instantiate(&id, None, &inner)
            && let Err(error) = run_lines(&inner, &lines)
        {
            tracing::warn!(%error, function = %id, "Failed to execute function");
        }
    }
}

/// Runs the lines of a function until one returns. A line that fails says nothing.
fn run_lines(inner: &Source, lines: &[String]) -> Result<Returned, CommandError> {
    let tree = inner
        .tree
        .as_ref()
        .ok_or_else(|| CommandError::failed("functions need a running command dispatcher"))?;
    // Vanilla queues the calls of a function; here they nest, so a deep recursion needs stack.
    stacker::maybe_grow(256 * 1024, 4 * 1024 * 1024, || {
        let _frame = Frame::enter();
        for line in lines {
            let _ = tree.execute(line, inner.clone());
            if let Some(returned) = Frame::returned() {
                return Ok(Some(returned));
            }
            if ferrite_command::dispatcher::is_exhausted() {
                break;
            }
        }
        Ok(None)
    })
}

thread_local! {
    /// One slot per function currently running on this thread: `Some` once a `return` ran in
    /// it. Functions run synchronously inside `tree.execute`, so a `return` reached through
    /// `execute ... run return` still finds the frame of the function that contains it.
    static FRAMES: std::cell::RefCell<Vec<Returned>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// A running function's return slot; popped when the function ends, however it ends.
struct Frame;

impl Frame {
    fn enter() -> Self {
        FRAMES.with(|frames| frames.borrow_mut().push(None));
        Self
    }

    /// What the innermost function returned, if it has.
    fn returned() -> Returned {
        FRAMES.with(|frames| frames.borrow().last().copied().flatten())
    }

    /// Records the innermost function's return value; the first `return` wins.
    fn set_return(success: bool, value: i32) {
        FRAMES.with(|frames| {
            if let Some(slot) = frames.borrow_mut().last_mut() {
                slot.get_or_insert((success, value));
            }
        });
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        FRAMES.with(|frames| {
            frames.borrow_mut().pop();
        });
    }
}

/// `/debug function`: runs the function line by line and writes each command and its result to
/// `debug/commands-<time>.txt`. Functions called from inside are run, not traced separately.
/// Returns (commands run, output file).
pub fn trace(source: &Source, raw: &str) -> Result<(usize, String), CommandError> {
    trace_into(source, raw, Path::new("debug"))
}

fn trace_into(source: &Source, raw: &str, dir: &Path) -> Result<(usize, String), CommandError> {
    let name = namespaced(raw);
    let function = {
        let state = source.state.lock().unwrap();
        state.functions.get(&name).cloned()
    };
    let Some(function) = function else {
        return Err(unknown(&name));
    };
    let nested = function_source(source);
    let lines = function.instantiate(&name, None, &nested)?;
    let tree = source
        .tree
        .as_ref()
        .ok_or_else(|| CommandError::failed("functions need a running command dispatcher"))?;
    let mut report = format!("# Tracing function {name}\n");
    let mut count = 0;
    for line in lines {
        let line = line.trim_start();
        if line == "return" || line.starts_with("return ") {
            return Err(CommandError::failed(crate::game::feedback::render(
                "commands.debug.function.noReturnRun",
                &[],
            )));
        }
        count += 1;
        report.push_str(&format!("$ {line}\n"));
        match tree.execute(line, nested.clone()) {
            Ok(result) => report.push_str(&format!("    = {result}\n")),
            Err(error) => report.push_str(&format!("    ! {error}\n")),
        }
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let file = dir.join(format!("commands-{stamp}.txt"));
    let written = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&file, report));
    if written.is_err() {
        return Err(CommandError::failed(crate::game::feedback::render(
            "commands.debug.function.traceFailed",
            &[],
        )));
    }
    Ok((count, file.to_string_lossy().replace('\\', "/")))
}

/// Adds `/function` and `/return` to the server tree.
pub fn register(tree: &mut CommandDispatcher<Source>) {
    tree.register(function_builder());
    let root = tree.root();
    tree.register(return_builder(root));
}

fn function_builder() -> NodeBuilder<Source> {
    literal::<Source>("function")
        .requires(|source| source.permission >= 2)
        .restricted(true)
        .then(
            argument::<Source>("name", ArgumentType::opaque("minecraft:function"))
                .suggests(|ctx, builder| {
                    let state = ctx.source().state.lock().unwrap();
                    for name in state.functions.function_names() {
                        builder.suggest(name.to_owned());
                    }
                    for name in state.functions.tag_names() {
                        builder.suggest(format!("#{name}"));
                    }
                })
                .executes(execute)
                .then(
                    argument::<Source>(
                        "arguments",
                        ArgumentType::opaque("minecraft:nbt_compound_tag"),
                    )
                    .executes(execute_with_arguments),
                )
                .then({
                    let mut with = literal::<Source>("with");
                    for (name, kind, ty) in [
                        (
                            "storage",
                            SourceKind::Storage,
                            ArgumentType::ResourceLocation,
                        ),
                        ("entity", SourceKind::Entity, ArgumentType::entity()),
                        ("block", SourceKind::Block, ArgumentType::BlockPos),
                    ] {
                        with = with.then(
                            literal::<Source>(name).then(
                                argument::<Source>("source", ty)
                                    .executes(move |ctx| execute_with_data(ctx, kind))
                                    .then(
                                        argument::<Source>(
                                            "path",
                                            ArgumentType::opaque("minecraft:nbt_path"),
                                        )
                                        .executes(move |ctx| execute_with_data(ctx, kind)),
                                    ),
                            ),
                        );
                    }
                    with
                }),
        )
}

/// `function <name> with storage|entity|block <source> [<path>]`: the compound at the path is
/// the macro argument set.
fn execute_with_data(ctx: &CommandContext<Source>, kind: SourceKind) -> Result<i32, CommandError> {
    let root = super::commands_data::read_whole(ctx, kind)?;
    let value = match ctx.string("path") {
        None => root,
        Some(path) => {
            let path = super::nbt_path::NbtPath::parse(path).map_err(CommandError::failed)?;
            let mut values = path.get_all(&root).map_err(CommandError::failed)?;
            if values.len() > 1 {
                return Err(super::commands::failure(
                    "commands.data.get.multiple",
                    vec![],
                ));
            }
            values.pop().unwrap_or(Tag::Compound(Compound::new()))
        }
    };
    match value {
        Tag::Compound(compound) => run_command(ctx.source(), name_arg(ctx)?, Some(&compound)),
        other => Err(super::commands::failure(
            "commands.function.error.argument_not_compound",
            vec![tag_type(&other).to_owned()],
        )),
    }
}

/// `TagType.getName`.
fn tag_type(tag: &Tag) -> &'static str {
    match tag {
        Tag::Byte(_) => "BYTE",
        Tag::Short(_) => "SHORT",
        Tag::Int(_) => "INT",
        Tag::Long(_) => "LONG",
        Tag::Float(_) => "FLOAT",
        Tag::Double(_) => "DOUBLE",
        Tag::String(_) => "STRING",
        Tag::List(_) => "LIST",
        Tag::Compound(_) => "COMPOUND",
        Tag::ByteArray(_) => "BYTE[]",
        Tag::IntArray(_) => "INT[]",
        Tag::LongArray(_) => "LONG[]",
        #[allow(unreachable_patterns)]
        _ => "END",
    }
}

fn name_arg(ctx: &CommandContext<Source>) -> Result<&str, CommandError> {
    ctx.string("name")
        .ok_or_else(|| CommandError::failed("Missing function name"))
}

fn execute(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    run_command(ctx.source(), name_arg(ctx)?, None)
}

fn execute_with_arguments(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let arguments = match snbt::parse(ctx.string("arguments").unwrap_or_default()) {
        Ok(Tag::Compound(compound)) => compound,
        Ok(_) => {
            return Err(CommandError::failed(
                "Function arguments must be a compound tag",
            ));
        }
        Err(error) => return Err(CommandError::failed(error.to_string())),
    };
    run_command(ctx.source(), name_arg(ctx)?, Some(&arguments))
}

fn return_builder(root: NodeId) -> NodeBuilder<Source> {
    literal::<Source>("return")
        .requires(|source| source.permission >= 2)
        .restricted(true)
        .then(
            argument::<Source>("value", ArgumentType::integer())
                .executes(|ctx| Ok(end_function(true, ctx.integer("value").unwrap_or(0)))),
        )
        .then(literal("fail").executes(|_| Ok(end_function(false, 0))))
        // Vanilla's `return run`: a root redirect whose modifier captures the result of the
        // command parsed after it, so a bad command fails at parse time like any other.
        .then(
            literal::<Source>("run")
                .redirect(root)
                .captures(|_, outcome| {
                    // A command that fails at run time makes the function return fail.
                    Frame::set_return(outcome.is_ok(), *outcome.as_ref().unwrap_or(&0));
                    Ok(outcome.unwrap_or(0))
                }),
        )
}

/// `return`: ends the running function, if there is one, and the command's remaining sources.
fn end_function(success: bool, value: i32) -> i32 {
    Frame::set_return(success, value);
    ferrite_command::dispatcher::halt_command(value);
    ferrite_command::dispatcher::report_outcome(Some((success, value)));
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::commands::{Action, GameState, Source};
    use std::sync::{Arc, Mutex};

    fn source(
        tree: &Arc<CommandDispatcher<Source>>,
        functions: FunctionStore,
    ) -> (Source, tokio::sync::mpsc::UnboundedReceiver<Action>) {
        let (actions, received) = tokio::sync::mpsc::unbounded_channel();
        let mut state = GameState::new(1, 0, 20);
        state.functions = Arc::new(functions);
        (
            Source {
                permission: 4,
                origin: [0.0, 64.0, 0.0],
                yaw: 0.0,
                pitch: 0.0,
                uuid: None,
                name: None,
                anchor: ferrite_command::EntityAnchor::Feet,
                dimension: crate::game::Dimension::Overworld,
                world: None,
                dimensions: None,
                admin: None,
                state: Arc::new(Mutex::new(state)),
                actions,
                tree: Some(Arc::clone(tree)),
                function_depth: 0,
                silent: false,
                editor: None,
            },
            received,
        )
    }

    fn store(functions: &[(&str, &str)]) -> FunctionStore {
        let mut store = FunctionStore::default();
        for (name, text) in functions {
            store
                .functions
                .insert((*name).to_owned(), Function::parse(text).unwrap());
        }
        store
    }

    fn compound(text: &str) -> Compound {
        match snbt::parse(text).unwrap() {
            Tag::Compound(compound) => compound,
            other => panic!("expected a compound, got {other:?}"),
        }
    }

    #[test]
    fn parser_skips_comments_and_blank_lines_and_joins_continuations() {
        let function =
            Function::parse("# a comment\n\n  # indented comment\nsay one \\\n two\nsay three\n")
                .unwrap();
        assert_eq!(
            function.lines,
            vec!["say one two".to_owned(), "say three".to_owned()]
        );
        assert!(!function.macros);
        for bad in [
            "say one \\",
            "/say one",
            "$say one",
            "$say $(a-b)",
            "$say $(a",
        ] {
            assert!(Function::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn datapack_create_list_enable_order_and_disable() {
        use super::super::commands_server::{DatapackListKind as Kind, PackPlacement as At};
        let dir = tempfile::tempdir().unwrap();
        let world = dir.path();
        let keys = |lines: Vec<PackFeedback>| lines.into_iter().map(|(k, _)| k).collect::<Vec<_>>();
        assert_eq!(
            keys(datapack_list(Some(world), Kind::Both)),
            vec![
                "commands.datapack.list.enabled.success",
                "commands.datapack.list.available.none"
            ]
        );
        assert_eq!(
            datapack_set(world, "vanilla", false, &At::Last)
                .unwrap_err()
                .0,
            "commands.datapack.disable.failed"
        );
        // create: a pack.mcmeta in the current format, then a duplicate and a bad name fail.
        let (key, _) = datapack_create(world, "a", r#"{"text":"A"}"#);
        assert_eq!(key, "commands.datapack.create.success");
        assert_eq!(
            datapack_create(world, "a", "x").0,
            "commands.datapack.create.already_exists"
        );
        assert_eq!(
            datapack_create(world, "x/y", "x").0,
            "commands.datapack.create.invalid_name"
        );
        datapack_create(world, "b", "plain text");
        let meta: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(world.join("datapacks/a/pack.mcmeta")).unwrap(),
        )
        .unwrap();
        assert_eq!(meta["pack"]["min_format"], 121);
        assert_eq!(meta["pack"]["description"]["text"], "A");
        // Both packs define the same function; the later one in the load order wins.
        for (pack, text) in [("a", "say from a"), ("b", "say from b")] {
            let f = world.join(format!("datapacks/{pack}/data/demo/function"));
            std::fs::create_dir_all(&f).unwrap();
            std::fs::write(f.join("f.mcfunction"), text).unwrap();
        }
        let winner = || {
            FunctionStore::load(Some(world))
                .get("demo:f")
                .unwrap()
                .lines[0]
                .clone()
        };
        assert_eq!(winner(), "say from b", "alphabetical by default");
        // disable b, then enable it `first` (lowest priority): a wins.
        assert_eq!(
            datapack_set(world, "b", false, &At::Last).unwrap().0,
            "commands.datapack.modify.disable"
        );
        assert_eq!(
            datapack_set(world, "b", false, &At::Last).unwrap_err().0,
            "commands.datapack.disable.failed"
        );
        let list = datapack_list(Some(world), Kind::Available);
        assert_eq!(
            list,
            vec![(
                "commands.datapack.list.available.success",
                vec!["1".into(), "[file/b (world)]".into()]
            )]
        );
        assert_eq!(
            datapack_set(world, "file/b", true, &At::First).unwrap().0,
            "commands.datapack.modify.enable"
        );
        assert_eq!(
            datapack_set(world, "b", true, &At::Last).unwrap_err().0,
            "commands.datapack.enable.failed"
        );
        assert_eq!(ordered_packs(world), vec!["b", "a"]);
        let disabled = read_disabled(world);
        let store = FunctionStore::load_with_disabled(Some(world), &disabled);
        assert_eq!(store.get("demo:f").unwrap().lines[0], "say from a");
        // after / before an existing pack, and unknown packs.
        datapack_set(world, "b", false, &At::Last).unwrap();
        datapack_set(world, "b", true, &At::After("a".into())).unwrap();
        assert_eq!(ordered_packs(world), vec!["a", "b"]);
        datapack_set(world, "a", false, &At::Last).unwrap();
        datapack_set(world, "a", true, &At::Before("b".into())).unwrap();
        assert_eq!(ordered_packs(world), vec!["a", "b"]);
        assert_eq!(
            datapack_set(world, "nope", true, &At::Last).unwrap_err().0,
            "commands.datapack.unknown"
        );
        assert_eq!(
            datapack_set(world, "a", true, &At::Before("nope".into()))
                .unwrap_err()
                .0,
            "commands.datapack.enable.failed"
        );
        assert_eq!(winner(), "say from b");
    }

    #[test]
    fn loader_reads_datapack_functions_and_tags() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("datapacks/pack/data");
        std::fs::create_dir_all(data.join("demo/function/nested")).unwrap();
        std::fs::write(
            data.join("demo/function/nested/greet.mcfunction"),
            "# greeting\n$say hi $(name)\n",
        )
        .unwrap();
        std::fs::create_dir_all(data.join("minecraft/tags/function")).unwrap();
        std::fs::write(
            data.join("minecraft/tags/function/tick.json"),
            r#"{"values":["demo:nested/greet",{"id":"demo:other","required":false}]}"#,
        )
        .unwrap();
        for (name, text) in [
            ("outer", r##"{"values":["#tick"]}"##),
            ("broken", r#"{"values":["demo:nested/greet","demo:other"]}"#),
        ] {
            std::fs::write(
                data.join(format!("minecraft/tags/function/{name}.json")),
                text,
            )
            .unwrap();
        }
        let store = FunctionStore::load(Some(dir.path()));
        assert!(store.tag("minecraft:broken").is_none());
        let greet = store.get("demo:nested/greet").expect("loaded function");
        assert_eq!(greet.lines, vec!["$say hi $(name)".to_owned()]);
        assert!(greet.macros);
        assert_eq!(
            store.tag("minecraft:tick").unwrap().to_vec(),
            vec!["demo:nested/greet".to_owned()],
            "a missing function that is not required is left out"
        );
        assert_eq!(
            store.tag("minecraft:outer").unwrap().to_vec(),
            vec!["demo:nested/greet".to_owned()]
        );
    }

    #[test]
    fn macros_substitute_compound_arguments() {
        let tree = Arc::new(crate::game::commands::dispatcher());
        let (source, _received) = source(&tree, FunctionStore::default());
        let function = Function::parse("$say $(name) has $(count) $(part)$(half)\n").unwrap();
        let run = |arguments: Option<&str>| {
            function
                .instantiate("a:b", arguments.map(compound).as_ref(), &source)
                .map_err(|error| error.to_string())
        };
        assert_eq!(
            run(Some("{name:\"Steve\",count:3b,part:0.1f,half:2.50d}")).unwrap(),
            vec!["say Steve has 3 0.1000000014901162.5".to_owned()]
        );
        assert_eq!(
            run(None).unwrap_err(),
            "Failed to instantiate function a:b: Missing arguments to function a:b"
        );
        assert_eq!(
            run(Some("{name:\"Steve\"}")).unwrap_err(),
            "Failed to instantiate function a:b: Missing argument count to function a:b"
        );
    }

    #[test]
    fn function_command_unknown_function_errors() {
        let tree = Arc::new(crate::game::commands::dispatcher());
        let (source, _received) = source(&tree, FunctionStore::default());
        let error = tree
            .execute("function test:missing", source)
            .expect_err("unknown function must fail");
        assert!(error.to_string().contains("Unknown function"), "{error}");
    }

    #[test]
    fn function_command_substitutes_macros_and_return_stops_the_function() {
        let functions = store(&[
            ("test:greet", "$say hello $(who)"),
            ("test:stop", "say before\nreturn 7\nsay after"),
        ]);
        let tree = Arc::new(crate::game::commands::dispatcher());
        let (source, mut received) = source(&tree, functions);
        tree.execute("function test:greet {who:\"Alex\"}", source.clone())
            .unwrap();
        let said = broadcasts(&mut received);
        assert!(
            matches!(said.as_slice(), [text] if text.contains("hello Alex")),
            "{said:?}"
        );
        let result = tree.execute("function test:stop", source).unwrap();
        assert_eq!(result, 7);
        let said = broadcasts(&mut received);
        assert!(
            matches!(said.as_slice(), [text] if text.contains("before")),
            "{said:?}"
        );
    }

    #[test]
    fn function_with_storage_entity_and_missing_data() {
        let functions = store(&[("test:greet", "$say hello $(who)")]);
        let tree = Arc::new(crate::game::commands::dispatcher());
        let (source, mut received) = source(&tree, functions);
        source.state.lock().unwrap().storage.insert(
            "test:args".into(),
            Tag::Compound(
                snbt::parse("{outer:{who:\"Storage\"}}")
                    .map(|tag| match tag {
                        Tag::Compound(c) => c,
                        _ => Compound::new(),
                    })
                    .unwrap(),
            ),
        );
        // commands.json: `function <name> with storage <source> <path>`.
        tree.execute(
            "function test:greet with storage test:args outer",
            source.clone(),
        )
        .unwrap();
        assert!(broadcasts(&mut received)[0].contains("hello Storage"));
        // The source alone (no path) is executable too and passes the whole compound.
        source
            .state
            .lock()
            .unwrap()
            .storage
            .insert("test:whole".into(), snbt::parse("{who:\"Whole\"}").unwrap());
        tree.execute(
            "function test:greet with storage test:whole",
            source.clone(),
        )
        .unwrap();
        assert!(broadcasts(&mut received)[0].contains("hello Whole"));
        // A path that is not a compound, or a missing storage, fails.
        assert!(
            tree.execute(
                "function test:greet with storage test:args outer.who",
                source.clone()
            )
            .is_err()
        );
        assert!(
            tree.execute(
                "function test:greet with storage test:none {}",
                source.clone()
            )
            .is_err()
        );
        // `with entity @s <path>` reads the player's data (a compound at the root).
        let result = tree.execute("function test:greet with entity @s Brain", source.clone());
        assert!(result.is_err(), "no such path in the player data");
    }

    fn broadcasts(received: &mut tokio::sync::mpsc::UnboundedReceiver<Action>) -> Vec<String> {
        std::iter::from_fn(|| received.try_recv().ok())
            .filter_map(|action| match action.heard().0 {
                Action::Broadcast(feedback) => Some(feedback.text),
                _ => None,
            })
            .collect()
    }

    fn set_points(source: &Source, value: i32) {
        let mut state = source.state.lock().unwrap();
        state.objectives.insert(
            "points".into(),
            crate::game::commands::Objective {
                criteria: "dummy".into(),
                display_name: "points".into(),
                render_type: 0,
            },
        );
        state
            .scores
            .insert(("Alice".into(), "points".into()), value);
    }

    #[test]
    fn a_conditional_return_inside_execute_stops_the_function() {
        let functions = store(&[(
            "test:gate",
            "say a\nexecute if score Alice points matches 5 run return 9\nsay b",
        )]);
        let tree = Arc::new(crate::game::commands::dispatcher());
        let (source, mut received) = source(&tree, functions);
        set_points(&source, 5);
        assert_eq!(
            tree.execute("function test:gate", source.clone()).unwrap(),
            9
        );
        assert_eq!(broadcasts(&mut received).len(), 1, "say b must not run");
        set_points(&source, 4);
        let _ = tree.execute("function test:gate", source);
        assert_eq!(broadcasts(&mut received).len(), 2, "both say lines run");
    }

    #[test]
    fn return_fail_and_return_run_end_only_their_own_function() {
        let functions = store(&[
            ("test:fail", "say a\nreturn fail\nsay b"),
            ("test:run", "return run say x\nsay after"),
            ("test:inner", "return 3\nsay hidden"),
            ("test:outer", "function test:inner\nsay outer"),
        ]);
        let tree = Arc::new(crate::game::commands::dispatcher());
        let (source, mut received) = source(&tree, functions);
        assert_eq!(
            tree.execute("function test:fail", source.clone()).unwrap(),
            0
        );
        assert_eq!(broadcasts(&mut received).len(), 1);
        assert_eq!(
            tree.execute("function test:run", source.clone()).unwrap(),
            1
        );
        assert_eq!(
            broadcasts(&mut received).len(),
            1,
            "only the returned command"
        );
        tree.execute("function test:outer", source).unwrap();
        let said = broadcasts(&mut received);
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains("outer"), "{said:?}");
    }

    #[test]
    fn return_inside_a_forked_execute_stops_remaining_fork_branches() {
        let functions = store(&[("test:fork_ret", "execute as @e run return 9\nsay never")]);
        let tree = Arc::new(crate::game::commands::dispatcher());
        let (source, mut received) = source(&tree, functions);
        let pig_id = ferrite_data::entity_props::by_name("minecraft:pig")
            .unwrap()
            .id;
        {
            let state = source.state.lock().unwrap();
            let mut index = state.entities.lock().unwrap();
            for i in [1u128, 2u128, 3u128] {
                index.insert(crate::game::entity_index::CommandEntity {
                    called: Default::default(),
                    uuid: uuid::Uuid::from_u128(i),
                    network_id: i as i32,
                    kind: pig_id,
                    pos: [0.0, 64.0, 0.0],
                    yaw: 0.0,
                    pitch: 0.0,
                    dimension: crate::game::Dimension::Overworld,
                    tags: Default::default(),
                    custom_name: None,
                    health: Some(10.0),
                    attacker: None,
                    owner: None,
                    leasher: None,
                    target: None,
                });
            }
        }
        assert_eq!(
            tree.execute("function test:fork_ret", source).unwrap(),
            9,
            "return halts the fork on the first branch and returns 9"
        );
        assert!(broadcasts(&mut received).is_empty());
    }

    #[test]
    fn return_run_is_a_root_redirect_that_captures_the_inner_result() {
        let functions = store(&[(
            "test:bad",
            "return run data merge storage t {a:1}\nsay after",
        )]);
        let tree = Arc::new(crate::game::commands::dispatcher());
        let (source, mut received) = source(&tree, functions);
        // The inner command is parsed with the line, so a bad one fails as a syntax error.
        assert!(
            tree.execute("return run nonsense", source.clone()).is_err(),
            "unknown inner command"
        );
        let node = tree.find_node(&["return", "run"]).unwrap();
        assert_eq!(tree.node(node).redirect(), Some(tree.root()));
        assert!(tree.node(node).children().is_empty());
        // The first run changes storage (result 1); the function returns that and stops.
        assert_eq!(
            tree.execute("function test:bad", source.clone()).unwrap(),
            1
        );
        assert!(broadcasts(&mut received).is_empty());
        // A command failing at run time makes the function return fail (0).
        assert_eq!(
            tree.execute("function test:bad", source.clone()).unwrap(),
            0
        );
        assert!(broadcasts(&mut received).is_empty());
    }

    #[test]
    fn return_outside_a_function_gives_its_value() {
        let tree = Arc::new(crate::game::commands::dispatcher());
        let (source, _received) = source(&tree, FunctionStore::default());
        assert_eq!(tree.execute("return 4", source.clone()).unwrap(), 4);
        assert_eq!(tree.execute("return fail", source).unwrap(), 0);
    }

    #[test]
    fn a_function_says_only_that_it_runs_and_what_it_returned() {
        // The second merge changes nothing and fails; vanilla says nothing and runs the rest.
        let functions = store(&[(
            "test:carry",
            "data merge storage t {a:1}\ndata merge storage t {a:1}\nsay after\nreturn 3",
        )]);
        let tree = Arc::new(crate::game::commands::dispatcher());
        let (source, mut received) = source(&tree, functions);
        tree.execute("function test:carry", source).unwrap();
        let actions: Vec<Action> = std::iter::from_fn(|| received.try_recv().ok()).collect();
        let texts: Vec<&str> = actions
            .iter()
            .map(|action| match action {
                Action::Feedback(feedback) => feedback.text.as_str(),
                Action::Quiet(quiet) => match &**quiet {
                    Action::Broadcast(said) => said.text.as_str(),
                    other => panic!("{other:?}"),
                },
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(texts.len(), 3, "{texts:?}");
        assert_eq!(texts[0], "Running function test:carry");
        assert!(texts[1].contains("after"));
        assert_eq!(texts[2], "Function test:carry returned 3");
    }

    #[test]
    fn stores_hear_what_a_function_returned() {
        let mut functions = store(&[
            ("test:none", "say a"),
            ("test:five", "return 5"),
            ("test:six", "return 6"),
            ("test:fail", "return fail"),
            ("test:nested", "return run function test:five"),
            ("test:lost", "return run function test:none"),
            ("test:op", "op Alex"),
        ]);
        for (tag, ids) in [
            ("test:both", vec!["test:none", "test:five", "test:six"]),
            ("test:empty", vec![]),
        ] {
            functions
                .tags
                .insert(tag.to_owned(), ids.into_iter().map(str::to_owned).collect());
        }
        let tree = Arc::new(crate::game::commands::dispatcher());
        let (source, _received) = source(&tree, functions);
        let stored = |command: &str, kind: &str| {
            set_points(&source, 77);
            let line = format!("execute store {kind} score Alice points run {command}");
            let answer = tree.execute(&line, source.clone());
            let state = source.state.lock().unwrap();
            let score = state.scores.get(&("Alice".to_owned(), "points".to_owned()));
            (score.copied().unwrap(), answer.is_ok())
        };
        for (command, result, success) in [
            ("function test:none", 77, 77),
            ("function test:five", 5, 1),
            ("function test:fail", 0, 0),
            ("function test:nested", 5, 1),
            ("function test:lost", 0, 0),
            ("function #test:both", 11, 1),
            ("return 9", 9, 1),
            ("return fail", 0, 0),
        ] {
            assert_eq!(stored(command, "result"), (result, true), "{command}");
            assert_eq!(stored(command, "success"), (success, true), "{command}");
        }
        for command in ["function test:missing", "function #test:empty"] {
            assert_eq!(stored(command, "result"), (0, false), "{command}");
        }
        // `if function` sees the first value that is returned, and 0 when none is.
        for (condition, passes) in [
            ("if function #test:both", true),
            ("if function test:none", false),
            ("unless function test:none", true),
            ("unless function test:fail", true),
            ("if function #test:empty", false),
            ("unless function #test:empty", false),
        ] {
            let line = format!("{condition} run return 3");
            let ran = tree.execute(&format!("execute {line}"), source.clone());
            assert_eq!(ran.unwrap_or(0) != 0, passes, "{condition}");
        }
    }

    #[test]
    fn functions_with_a_line_that_does_not_parse_are_dropped() {
        let mut functions = store(&[
            ("test:good", "say a\n$say $(b)"),
            ("test:bad", "say a\nnosuchcommand"),
            ("test:op", "op Alex"),
        ]);
        let tree = Arc::new(crate::game::commands::dispatcher());
        let (mut source, _received) = source(&tree, FunctionStore::default());
        source.permission = 2;
        functions.verify(&tree, &source);
        assert_eq!(
            functions.function_names().collect::<Vec<_>>(),
            vec!["test:good"]
        );
    }

    #[test]
    fn a_function_can_call_itself_thousands_of_times() {
        let functions = store(&[(
            "test:loop",
            "scoreboard players add Alice points 1\nexecute unless score Alice points matches 5000.. run function test:loop",
        )]);
        let tree = Arc::new(crate::game::commands::dispatcher());
        let (source, _received) = source(&tree, functions);
        set_points(&source, 0);
        tree.execute("function test:loop", source.clone()).unwrap();
        let state = source.state.lock().unwrap();
        assert_eq!(
            state.scores[&("Alice".to_owned(), "points".to_owned())],
            5000
        );
    }

    #[test]
    fn debug_function_writes_each_command_and_its_result() {
        let functions = store(&[("test:two", "say a\nsay b\nnosuchcommand")]);
        let tree = Arc::new(crate::game::commands::dispatcher());
        let (source, _received) = source(&tree, functions);
        let dir = tempfile::tempdir().unwrap();
        let (count, file) = trace_into(&source, "test:two", dir.path()).unwrap();
        assert_eq!(count, 3);
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("# Tracing function test:two"), "{text}");
        assert!(text.contains("$ say a\n    = 1"), "{text}");
        assert!(text.contains("$ nosuchcommand\n    ! "), "{text}");
        assert!(trace_into(&source, "test:none", dir.path()).is_err());
    }

    #[test]
    fn function_with_entity_reads_non_player_entity_nbt() {
        let functions = store(&[("test:macro_mob", "$say $(CustomName)")]);
        let tree = Arc::new(crate::game::commands::dispatcher());
        let (source, mut received) = source(&tree, functions);
        let mob_uuid = uuid::Uuid::from_u128(0xBEEF);
        let cow_id = ferrite_data::entity_props::by_name("minecraft:cow")
            .unwrap()
            .id;
        {
            let state = source.state.lock().unwrap();
            let mut index = state.entities.lock().unwrap();
            index.insert(crate::game::entity_index::CommandEntity {
                called: Default::default(),
                uuid: mob_uuid,
                network_id: 22,
                kind: cow_id,
                pos: [0.0, 64.0, 0.0],
                yaw: 0.0,
                pitch: 0.0,
                dimension: crate::game::Dimension::Overworld,
                tags: Default::default(),
                custom_name: Some("Moo".to_owned()),
                health: Some(10.0),
                attacker: None,
                owner: None,
                leasher: None,
                target: None,
            });
        }
        tree.execute(
            &format!("function test:macro_mob with entity {mob_uuid}"),
            source,
        )
        .unwrap();
        let said = broadcasts(&mut received);
        assert_eq!(said.len(), 1);
        assert!(said[0].contains("Moo"), "{said:?}");
    }
}
