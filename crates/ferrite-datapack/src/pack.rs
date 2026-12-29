//! One data pack on disk: a folder or a ZIP, its overlays and its filters.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

/// The data pack format of 26.3.
pub const DATA_VERSION: (u64, u64) = (121, 0);

/// An opened pack. A ZIP is unpacked into a private directory that lives as long as this.
#[derive(Debug)]
pub struct Pack {
    layers: Vec<PathBuf>,
    filters: Vec<Filter>,
    _unpacked: Option<tempfile::TempDir>,
}

impl Pack {
    /// Opens the folder or ZIP at `path` and reads its `pack.mcmeta`.
    pub fn open(path: &Path) -> io::Result<Self> {
        let unpacked = if path.is_dir() {
            None
        } else {
            Some(stage(path)?)
        };
        let root = unpacked.as_ref().map_or(path, |dir| dir.path());
        let Metadata { layers, filters } = metadata(root)?;
        Ok(Self {
            layers,
            filters,
            _unpacked: unpacked,
        })
    }

    /// The pack's root and the overlays that apply to this version, in the order they apply.
    pub fn layers(&self) -> &[PathBuf] {
        &self.layers
    }

    pub fn filters(&self) -> &[Filter] {
        &self.filters
    }

    /// Whether this pack hides the file `id` (`ns:path`) of `kind` in lower packs.
    pub fn hides(&self, kind: &str, id: &str, extension: &str) -> bool {
        let Some((namespace, path)) = id.split_once(':') else {
            return false;
        };
        if self.filters.is_empty() {
            return false;
        }
        let path = format!("{kind}/{path}.{extension}");
        self.filters
            .iter()
            .any(|rule| rule.excludes(namespace, &path))
    }
}

/// Whether `path` can be a pack: a folder or a ZIP file.
pub fn is_pack(path: &Path) -> bool {
    path.is_dir() || (path.extension().is_some_and(|e| e == "zip") && path.is_file())
}

/// Unpacks a ZIP into a private directory, refusing paths that leave it, links and huge packs.
fn stage(path: &Path) -> io::Result<tempfile::TempDir> {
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

#[derive(Default)]
struct Metadata {
    layers: Vec<PathBuf>,
    filters: Vec<Filter>,
}

/// One `filter.block` rule: files of lower packs it matches are hidden.
#[derive(Debug)]
pub struct Filter {
    namespace: Option<regex::Regex>,
    path: Option<regex::Regex>,
}

impl Filter {
    fn excludes(&self, namespace: &str, path: &str) -> bool {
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
fn metadata(root: &Path) -> io::Result<Metadata> {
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
        Ok((min..=max).contains(&DATA_VERSION))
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn zip(path: &Path, name: &str) {
        let mut zip = zip::ZipWriter::new(File::create(path).unwrap());
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"{}").unwrap();
        zip.finish().unwrap();
    }

    #[test]
    fn zip_unpacks_and_cannot_escape() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("a.zip");
        zip(&path, "data/test/loot_table/a.json");
        let pack = Pack::open(&path).unwrap();
        assert!(
            pack.layers()[0]
                .join("data/test/loot_table/a.json")
                .is_file()
        );
        zip(&path, "data/../../escape");
        assert!(Pack::open(&path).is_err());
        std::fs::write(&path, "not a zip").unwrap();
        assert!(Pack::open(&path).is_err());
    }

    #[test]
    fn overlays_apply_by_version() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("pack.mcmeta");
        std::fs::write(
            &file,
            r#"{"pack":{"min_format":121,"max_format":121},"overlays":{"entries":[
        {"directory":"current","min_format":[121,0],"max_format":121},
        {"directory":"future","min_format":[121,1],"max_format":122}]}}"#,
        )
        .unwrap();
        let pack = Pack::open(root.path()).unwrap();
        assert_eq!(
            pack.layers(),
            [root.path().to_owned(), root.path().join("current")]
        );
        std::fs::write(file, "{").unwrap();
        assert!(Pack::open(root.path()).is_err());
    }
}
