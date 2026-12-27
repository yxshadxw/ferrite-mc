//! Stage a ZIP in a private directory before exposing any resources to the loader.
use std::{
    fs::File,
    io::{self, Read},
    path::{Component, Path},
};

pub(super) fn is_pack(path: &Path) -> bool {
    path.is_dir() || (path.extension().is_some_and(|e| e == "zip") && path.is_file())
}

pub(super) fn stage(path: &Path) -> io::Result<tempfile::TempDir> {
    let mut zip = zip::ZipArchive::new(File::open(path)?)?;
    let root = tempfile::tempdir()?;
    let mut remaining = 256 * 1024 * 1024u64;
    if zip.len() > 65536 {
        return Err(io::Error::other("too many pack entries"));
    }
    for i in 0..zip.len() {
        let entry = zip.by_index(i)?;
        let raw = entry.name()?;
        let name = Path::new(raw.as_ref());
        if !name.components().all(|c| matches!(c, Component::Normal(_))) || entry.is_symlink() {
            return Err(io::Error::other("invalid pack entry"));
        }
        if entry.is_dir() {
            continue;
        }
        let dest = root.path().join(name);
        std::fs::create_dir_all(dest.parent().unwrap())?;
        let mut out = File::create_new(dest)?;
        let size = io::copy(&mut entry.take(remaining + 1), &mut out)?;
        remaining = remaining
            .checked_sub(size)
            .ok_or_else(|| io::Error::other("pack exceeds 256 MiB"))?;
    }
    Ok(root)
}

#[test]
fn zip_reload_and_disable() {
    use super::FunctionStore;
    use std::io::Write;
    let world = tempfile::tempdir().unwrap();
    let dir = world.path().join("datapacks");
    std::fs::create_dir(&dir).unwrap();
    let write = |name: &str| {
        let mut zip = zip::ZipWriter::new(File::create(dir.join("a.zip")).unwrap());
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"say hello").unwrap();
        zip.finish().unwrap();
    };
    let path = Some(world.path());
    write("data/test/function/a.mcfunction");
    assert!(FunctionStore::load(path).get("test:a").is_some());
    assert!(
        FunctionStore::load_with_disabled(path, &["a.zip".to_owned()].into())
            .get("test:a")
            .is_none()
    );
    write("data/../../escape");
    assert!(stage(&dir.join("a.zip")).is_err());
    assert!(FunctionStore::load(path).get("test:a").is_none());
}

#[derive(Default)]
pub(super) struct Metadata {
    pub layers: Vec<std::path::PathBuf>,
    pub filters: Vec<Filter>,
}

pub(super) struct Filter {
    namespace: Option<regex::Regex>,
    path: Option<regex::Regex>,
}

impl Filter {
    pub fn excludes(&self, namespace: &str, path: &str) -> bool {
        self.namespace
            .as_ref()
            .is_none_or(|r| r.is_match(namespace))
            && self.path.as_ref().is_none_or(|r| r.is_match(path))
    }
}

fn pattern(value: Option<&serde_json::Value>) -> io::Result<Option<regex::Regex>> {
    value
        .map(|value| {
            let pattern = value
                .as_str()
                .ok_or_else(|| io::Error::other("filter must be a string"))?;
            regex::Regex::new(&format!(r"\A(?:{pattern})\z")).map_err(io::Error::other)
        })
        .transpose()
}

/// Legacy loose function directories can lack metadata.
pub(super) fn metadata(root: &Path) -> io::Result<Metadata> {
    use serde_json::Value;
    fn bound(v: &Value, minor: u64) -> io::Result<(u64, u64)> {
        if let Some(n) = v.as_u64() {
            return Ok((n, minor));
        }
        if let Some([major, minor]) = v.as_array().map(Vec::as_slice)
            && let (Some(a), Some(b)) = (major.as_u64(), minor.as_u64())
        {
            return Ok((a, b));
        }
        Err(io::Error::other("invalid pack format"))
    }
    fn matches_version(v: &Value) -> io::Result<bool> {
        let min = bound(&v["min_format"], 0)?;
        let max = bound(&v["max_format"], u64::MAX)?;
        if max < min {
            return Err(io::Error::other("inverted format range"));
        }
        Ok((min..=max).contains(&(121, 0)))
    }
    let mut result = Metadata {
        layers: vec![root.to_owned()],
        ..Metadata::default()
    };
    let file = root.join("pack.mcmeta");
    if !file.try_exists()? {
        return Ok(result);
    }
    let meta: Value = serde_json::from_reader(File::open(file)?.take(1024 * 1024))?;
    let pack = &meta["pack"];
    if !pack.is_object() {
        return Err(io::Error::other("missing pack metadata"));
    }
    if pack.get("min_format").is_some() || pack.get("max_format").is_some() {
        if !matches_version(pack)? {
            tracing::warn!(path=%root.display(),"pack targets another data version");
        }
    } else {
        bound(&pack["pack_format"], 0)?;
    }
    if let Some(filter) = meta.get("filter") {
        for rule in filter["block"]
            .as_array()
            .ok_or_else(|| io::Error::other("invalid pack filter"))?
        {
            if !rule.is_object() {
                return Err(io::Error::other("invalid filter rule"));
            }
            result.filters.push(Filter {
                namespace: pattern(rule.get("namespace"))?,
                path: pattern(rule.get("path"))?,
            });
        }
    }
    if let Some(overlays) = meta.get("overlays") {
        for layer in overlays["entries"]
            .as_array()
            .ok_or_else(|| io::Error::other("invalid overlays"))?
        {
            let name = layer["directory"]
                .as_str()
                .ok_or_else(|| io::Error::other("missing directory"))?;
            if name.is_empty()
                || matches!(name, "." | "..")
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            {
                return Err(io::Error::other("invalid overlay directory"));
            }
            if matches_version(layer)? {
                result.layers.push(root.join(name))
            }
        }
    }
    Ok(result)
}

#[test]
fn select_overlay() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("pack.mcmeta");
    std::fs::write(
        &file,
        r#"{"pack":{"min_format":121,"max_format":121},"overlays":{"entries":[
    {"directory":"current","min_format":[121,0],"max_format":121},
    {"directory":"future","min_format":[121,1],"max_format":122}]}}"#,
    )
    .unwrap();
    assert_eq!(
        metadata(root.path()).unwrap().layers,
        [root.path().to_owned(), root.path().join("current")]
    );
    std::fs::write(file, "{").unwrap();
    assert!(metadata(root.path()).is_err());
}

#[test]
fn filter_applies_only_to_lower_priority_packs() {
    let world = tempfile::tempdir().unwrap();
    let lower = world.path().join("datapacks/a/data/test/function");
    let upper = world.path().join("datapacks/b");
    let upper_functions = upper.join("data/test/function");
    std::fs::create_dir_all(&lower).unwrap();
    std::fs::create_dir_all(&upper_functions).unwrap();
    std::fs::write(lower.join("a.mcfunction"), "say lower").unwrap();
    std::fs::write(lower.join("ab.mcfunction"), "say lower").unwrap();
    std::fs::write(lower.join("c.mcfunction"), "say lower").unwrap();
    std::fs::write(upper_functions.join("c.mcfunction"), "say upper").unwrap();
    std::fs::write(upper.join("pack.mcmeta"), r#"{"pack":{"min_format":121,"max_format":121},"filter":{"block":[{"namespace":"test","path":"function/[ac]\\.mcfunction"}]}}"#).unwrap();
    let store = super::FunctionStore::load(Some(world.path()));
    assert!(store.get("test:a").is_none());
    assert!(store.get("test:ab").is_some());
    assert_eq!(store.get("test:c").unwrap().lines, ["say upper"]);
}

#[test]
fn malformed_resource_preserves_live_generation() {
    use super::super::commands::{GameState, dispatcher};
    use std::sync::{Arc, Mutex};

    let world = tempfile::tempdir().unwrap();
    let data = world.path().join("datapacks/test/data/test");
    let functions = data.join("function");
    let predicates = data.join("predicate");
    std::fs::create_dir_all(&functions).unwrap();
    std::fs::create_dir_all(&predicates).unwrap();
    std::fs::write(functions.join("old.mcfunction"), "say old").unwrap();
    let state = Arc::new(Mutex::new(GameState::default()));
    let dispatcher = dispatcher();
    super::reload(Some(world.path()), &state, &dispatcher);
    let previous = Arc::clone(&state.lock().unwrap().functions);
    assert!(previous.get("test:old").is_some());

    std::fs::remove_file(functions.join("old.mcfunction")).unwrap();
    std::fs::write(functions.join("new.mcfunction"), "say new").unwrap();
    let invalid = predicates.join("bad.json");
    std::fs::write(&invalid, "{").unwrap();
    super::reload(Some(world.path()), &state, &dispatcher);
    assert!(Arc::ptr_eq(&state.lock().unwrap().functions, &previous));

    std::fs::remove_file(invalid).unwrap();
    super::reload(Some(world.path()), &state, &dispatcher);
    let current = Arc::clone(&state.lock().unwrap().functions);
    assert!(current.get("test:new").is_some());
    assert!(current.get("test:old").is_none());
}
