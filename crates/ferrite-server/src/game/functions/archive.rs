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
        if entry.is_dir() || !name.starts_with("data") {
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
