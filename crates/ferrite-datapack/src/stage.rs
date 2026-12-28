//! What is read once when the server starts: registries and world generation.
//!
//! Their readers take plain files below `generated/data`. [`stage`] gives them a folder that looks
//! the same with the enabled packs applied. Everything no pack touches is a link into the game's
//! own files, which are never written to.

use crate::{Pack, Resources, Source, files_in, namespaces};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Marks a folder [`stage`] made, which it may delete.
pub const MARKER: &str = ".ferrite-staged-data";

/// Stands for the `:` in the names of the files the world generator reads: it only knows the folder
/// `data/minecraft`, so what other namespaces hold is there as well, as `<namespace>%<path>`.
pub(crate) const NAMESPACE_MARK: char = '%';

/// Whether the world generator reads files of `kind`.
fn by_generator(kind: &str) -> bool {
    kind == "structure"
        || kind == "tags/block"
        || kind.starts_with("worldgen/")
        || kind.starts_with("tags/worldgen/")
}

/// What packs change in the files read at startup.
#[derive(Debug, Default)]
pub struct Staged {
    /// The folder to read in place of `generated`.
    pub generated: PathBuf,
    /// Files packs add or change, per kind.
    pub changed: BTreeMap<String, BTreeMap<String, Arc<Value>>>,
    /// Every id that is there, for each kind a pack touches: first the game's own.
    pub ids: BTreeMap<String, Vec<String>>,
}

/// Puts `generated` with `packs` (lowest priority first) on top into `target`. `check` says what is
/// wrong with a file a pack brings; such files are left out, and come back as the second value.
/// `None` when no pack touches `kinds` or structure files.
pub fn stage(
    generated: &Path,
    packs: &[Arc<Pack>],
    kinds: &[&str],
    check: &dyn Fn(&str, &Value) -> Result<(), String>,
    target: &Path,
) -> io::Result<(Option<Staged>, Vec<String>)> {
    let clear = || match std::fs::symlink_metadata(target) {
        Err(_) => Ok(()),
        Ok(_) if target.join(MARKER).is_file() => std::fs::remove_dir_all(target),
        Ok(_) => Err(io::Error::other(format!(
            "{} is in the way",
            target.display()
        ))),
    };
    let templates = templates(packs);
    let touched: Vec<&str> = (kinds.iter().copied())
        .filter(|kind| touches(packs, kind))
        .collect();
    if touched.is_empty() && templates.is_empty() {
        clear()?;
        return Ok((None, Vec::new()));
    }
    let data = generated.join("data");
    let resources = Resources::load(&data, packs, &touched);
    let own = Resources::load::<Pack>(&data, &[], &touched);
    let mut failures: Vec<String> = (resources.failures().iter())
        .map(ToString::to_string)
        .collect();

    clear()?;
    std::fs::create_dir_all(target)?;
    std::fs::write(target.join(MARKER), "")?;
    let mut tree = Tree {
        source: generated.to_path_buf(),
        target: target.to_path_buf(),
        open: BTreeSet::new(),
    };
    tree.open(Path::new(""))?;
    tree.open(Path::new("data"))?;
    let mut staged = Staged {
        generated: target.to_path_buf(),
        ..Staged::default()
    };
    for kind in &touched {
        let mut there: BTreeSet<String> = (resources.entries(kind).into_iter())
            .map(|entry| entry.0)
            .collect();
        let mut changed = BTreeMap::new();
        for id in resources.changed(kind) {
            let file = resources.get(kind, id).expect("a file that is there");
            if let Err(reason) = check(kind, file) {
                failures.push(format!("{kind} {id}: {reason}"));
                if own.get(kind, id).is_none() {
                    there.remove(id);
                }
                continue;
            }
            tree.write(kind, id, "json", &serde_json::to_vec(&**file)?)?;
            changed.insert(id.to_owned(), Arc::clone(file));
        }
        let own: Vec<String> = own.entries(kind).into_iter().map(|e| e.0).collect();
        for id in own.iter().filter(|id| !there.contains(*id)) {
            tree.remove(kind, id, "json")?;
        }
        let mut ids: Vec<String> = (own.into_iter()).filter(|id| there.remove(id)).collect();
        ids.extend(there);
        staged.ids.insert((*kind).to_owned(), ids);
        staged.changed.insert((*kind).to_owned(), changed);
    }
    for (id, path) in templates {
        tree.write("structure", &id, "nbt", &std::fs::read(path)?)?;
    }
    Ok((Some(staged), failures))
}

/// Whether a pack brings or hides files of `kind`.
fn touches(packs: &[Arc<Pack>], kind: &str) -> bool {
    packs.iter().any(|pack| {
        !pack.filters().is_empty()
            || pack.layers().iter().any(|layer| {
                (namespaces(&layer.join("data")).iter())
                    .any(|(_, dir)| !files_in(&dir.join(kind), "json").is_empty())
            })
    })
}

/// The structure files of `packs`, by id.
fn templates(packs: &[Arc<Pack>]) -> BTreeMap<String, PathBuf> {
    let mut found = BTreeMap::new();
    for layer in packs.iter().flat_map(|pack| pack.layers()) {
        for (namespace, dir) in namespaces(&layer.join("data")) {
            for (name, path) in files_in(&dir.join("structure"), "nbt") {
                found.insert(format!("{namespace}:{name}"), path);
            }
        }
    }
    found
}

/// A folder that mirrors another one with links until a file in it has to change.
struct Tree {
    source: PathBuf,
    target: PathBuf,
    /// Folders that are real, with a link for each thing in them.
    open: BTreeSet<PathBuf>,
}

impl Tree {
    /// Makes the folder `at` a real one. Its parent must be.
    fn open(&mut self, at: &Path) -> io::Result<()> {
        if !self.open.insert(at.to_path_buf()) {
            return Ok(());
        }
        let (source, target) = (self.source.join(at), self.target.join(at));
        if std::fs::symlink_metadata(&target).is_ok_and(|found| found.is_symlink()) {
            std::fs::remove_file(&target).or_else(|_| std::fs::remove_dir(&target))?;
        }
        std::fs::create_dir_all(&target)?;
        for entry in std::fs::read_dir(source).into_iter().flatten() {
            let entry = entry?;
            let place = target.join(entry.file_name());
            if std::fs::symlink_metadata(&place).is_err() {
                link(&entry.path(), &place)?;
            }
        }
        Ok(())
    }

    /// Where the file is to be, which is nothing or a link that may be removed.
    fn place(&mut self, kind: &str, id: &str, extension: &str) -> io::Result<PathBuf> {
        let (namespace, name) = id
            .split_once(':')
            .ok_or_else(|| io::Error::other("an id without a namespace"))?;
        let file = Path::new("data")
            .join(namespace)
            .join(kind)
            .join(format!("{name}.{extension}"));
        let mut folders: Vec<PathBuf> = (file.ancestors().skip(1)).map(Path::to_path_buf).collect();
        folders.reverse();
        for folder in folders {
            self.open(&folder)?;
        }
        Ok(self.target.join(file))
    }

    fn remove(&mut self, kind: &str, id: &str, extension: &str) -> io::Result<()> {
        let place = self.place(kind, id, extension)?;
        match std::fs::symlink_metadata(&place) {
            Ok(_) => std::fs::remove_file(place),
            Err(_) => Ok(()),
        }
    }

    fn write(&mut self, kind: &str, id: &str, extension: &str, bytes: &[u8]) -> io::Result<()> {
        // Writing through a link would change the game's own file.
        self.remove(kind, id, extension)?;
        std::fs::write(self.place(kind, id, extension)?, bytes)?;
        match id.split_once(':') {
            Some((namespace, path)) if namespace != "minecraft" && by_generator(kind) => {
                let id = format!("minecraft:{namespace}{NAMESPACE_MARK}{path}");
                std::fs::write(self.place(kind, &id, extension)?, bytes)
            }
            _ => Ok(()),
        }
    }
}

/// Puts a link to `source` at `target`, or a copy where the system allows no links.
fn link(source: &Path, target: &Path) -> io::Result<()> {
    let source = std::path::absolute(source)?;
    #[cfg(unix)]
    let linked = std::os::unix::fs::symlink(&source, target);
    #[cfg(windows)]
    let linked = if source.is_dir() {
        std::os::windows::fs::symlink_dir(&source, target)
    } else {
        std::os::windows::fs::symlink_file(&source, target)
    };
    if linked.is_ok() {
        return Ok(());
    }
    if !source.is_dir() {
        return std::fs::hard_link(&source, target)
            .or_else(|_| std::fs::copy(&source, target).map(drop));
    }
    std::fs::create_dir_all(target)?;
    for entry in std::fs::read_dir(&source)? {
        let entry = entry?;
        link(&entry.path(), &target.join(entry.file_name()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, file: &str, text: &str) {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn ok(_: &str, file: &Value) -> Result<(), String> {
        if file["bad"] == true {
            return Err("bad".into());
        }
        Ok(())
    }

    #[test]
    fn packs_change_a_copy_and_never_the_original() {
        let root = tempfile::tempdir().unwrap();
        let generated = root.path().join("generated");
        write(&generated, "reports/registries.json", "{}");
        for name in ["a", "b", "c"] {
            let file = format!("data/minecraft/worldgen/biome/{name}.json");
            write(&generated, &file, r#"{"from":"vanilla"}"#);
        }
        write(&generated, "data/minecraft/worldgen/noise/n.json", "{}");
        write(&generated, "data/minecraft/structure/hut.nbt", "vanilla");
        let pack = root.path().join("pack");
        write(
            &pack,
            "pack.mcmeta",
            r#"{"pack":{"min_format":121,"max_format":121},"filter":{"block":[{"namespace":"minecraft","path":"worldgen/biome/c\\.json"}]}}"#,
        );
        write(
            &pack,
            "data/minecraft/worldgen/biome/a.json",
            r#"{"from":"pack"}"#,
        );
        write(
            &pack,
            "data/minecraft/worldgen/biome/b.json",
            r#"{"bad":true}"#,
        );
        write(
            &pack,
            "data/aa/worldgen/biome/x/own.json",
            r#"{"from":"pack"}"#,
        );
        write(&pack, "data/aa/worldgen/biome/bad.json", r#"{"bad":true}"#);
        write(&pack, "data/minecraft/structure/hut.nbt", "pack");
        let packs = [Arc::new(Pack::open(&pack).unwrap())];
        let target = root.path().join("staged");
        let kinds = ["worldgen/biome", "worldgen/noise"];
        // The second time replaces the first.
        for _ in 0..2 {
            let (staged, failures) = stage(&generated, &packs, &kinds, &ok, &target).unwrap();
            let staged = staged.unwrap();
            assert_eq!(
                failures,
                [
                    "worldgen/biome aa:bad: bad",
                    "worldgen/biome minecraft:b: bad"
                ]
            );
            assert_eq!(
                staged.ids["worldgen/biome"],
                ["minecraft:a", "minecraft:b", "aa:x/own"]
            );
            let changed: Vec<&String> = staged.changed["worldgen/biome"].keys().collect();
            assert_eq!(changed, ["aa:x/own", "minecraft:a"]);
        }
        let read = |root: &Path, file: &str| std::fs::read_to_string(root.join(file)).ok();
        let biome = |root: &Path, name: &str| {
            read(root, &format!("data/minecraft/worldgen/biome/{name}.json"))
        };
        assert_eq!(biome(&target, "a").unwrap(), r#"{"from":"pack"}"#);
        assert_eq!(biome(&target, "b").unwrap(), r#"{"from":"vanilla"}"#);
        assert_eq!(biome(&target, "c"), None);
        assert!(read(&target, "data/aa/worldgen/biome/x/own.json").is_some());
        assert!(read(&target, "data/minecraft/worldgen/noise/n.json").is_some());
        assert!(read(&target, "reports/registries.json").is_some());
        let hut = "data/minecraft/structure/hut.nbt";
        assert_eq!(read(&target, hut).unwrap(), "pack");
        assert_eq!(read(&generated, hut).unwrap(), "vanilla");
        for name in ["a", "b", "c"] {
            assert_eq!(biome(&generated, name).unwrap(), r#"{"from":"vanilla"}"#);
        }

        // Without the pack the copy goes away, and the original stays.
        let (staged, _) = stage(&generated, &[], &kinds, &ok, &target).unwrap();
        assert!(staged.is_none() && !target.exists());
        assert!(biome(&generated, "a").is_some());
    }

    #[test]
    fn a_folder_of_someone_else_is_not_deleted() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("staged");
        write(&target, "mine.txt", "keep");
        assert!(stage(root.path(), &[], &["a"], &ok, &target).is_err());
        assert!(target.join("mine.txt").is_file());
    }
}
