//! Compare disposable oracle and converted worlds. Count changed NBT fields by path,
//! independently of region compression, sector order and compound insertion order.
use ferrite_nbt::{Compound, List, Tag, binary};
use ferrite_world::RegionFile;
use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    fs,
    path::{Path, PathBuf},
};

#[path = "compare_upgrade/semantic.rs"]
mod semantic;

type Result<T> = std::result::Result<T, Box<dyn Error>>;
#[derive(Default, serde::Serialize)]
struct Report {
    semantic: semantic::Semantic,
    paired: usize,
    equal: usize,
    differences: BTreeMap<String, usize>,
}
impl Report {
    fn add(&mut self, key: String) {
        *self.differences.entry(key).or_default() += 1;
    }
    fn compound(&mut self, key: &str, a: &Compound, b: &Compound) {
        for (name, v) in a {
            let field = format!("{key}.{name}");
            match b.get(name) {
                None => self.add(format!("missing {field}")),
                Some(other) if other != v => self.compare(&field, v, other),
                _ => {}
            }
        }
        for name in b.keys().filter(|k| !a.contains_key(*k)) {
            self.add(format!("extra {key}.{name}"));
        }
    }
    fn compare(&mut self, key: &str, a: &Tag, b: &Tag) {
        match (a, b) {
            (Tag::Compound(x), Tag::Compound(y)) => self.compound(key, x, y),
            (Tag::List(List::Compound(x)), Tag::List(List::Compound(y))) => {
                if x.len() != y.len() {
                    self.add(format!("length {key}"));
                }
                for (left, right) in x.iter().zip(y) {
                    if left != right {
                        self.compound(&format!("{key}[]"), left, right);
                    }
                }
            }
            _ => self.add(format!(
                "{} {key}",
                if a.id() == b.id() { "value" } else { "type" }
            )),
        }
    }
    fn pair(&mut self, key: &str, a: Tag, b: Tag) {
        self.paired += 1;
        if a == b {
            self.equal += 1;
        } else {
            self.compare(key, &a, &b);
        }
    }
    fn region(&mut self, path: &Path, a: &Path, b: &Path) -> Result<()> {
        let parts: Vec<_> = a
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .split('.')
            .collect();
        let (rx, rz) = (parts[1].parse()?, parts[2].parse()?);
        let name = a.parent().unwrap().file_name().unwrap().to_string_lossy();
        let left = RegionFile::open(a, rx, rz)?;
        let right = RegionFile::open(b, rx, rz)?;
        let mut coords = BTreeSet::from_iter(left.present_chunks()?);
        coords.extend(right.present_chunks()?);
        for (x, z) in coords {
            let pos = format!("{} ({x},{z})", path.display());
            match (left.read_chunk(x, z)?, right.read_chunk(x, z)?) {
                (Some(l), Some(r)) => {
                    let (a, b) = (binary::read_named(&l)?.1, binary::read_named(&r)?.1);
                    self.semantic
                        .chunk(&name, &pos, &a, &b)
                        .map_err(|e| format!("{pos}: {e}"))?;
                    self.pair(&name, a, b)
                }
                (None, Some(_)) => {
                    self.semantic
                        .difference(&format!("extra {name} chunk"), &pos, 1);
                    self.add(format!("extra {name} chunk"));
                }
                _ => {
                    self.semantic
                        .difference(&format!("missing {name} chunk"), &pos, 1);
                    self.add(format!("missing {name} chunk"));
                }
            }
        }
        Ok(())
    }
}
fn list(root: &Path, rel: &Path, out: &mut BTreeSet<PathBuf>) -> Result<()> {
    for entry in fs::read_dir(root.join(rel))? {
        let entry = entry?;
        let p = rel.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            list(root, &p, out)?;
        } else if matches!(
            p.extension().and_then(|s| s.to_str()),
            Some("mca" | "dat" | "nbt")
        ) {
            out.insert(p);
        }
    }
    Ok(())
}
fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let oracle = args.next().ok_or("expected oracle world")?;
    let result = args.next().ok_or("expected converted world")?;
    let mut paths = BTreeSet::new();
    let mut report = Report::default();
    for root in [&oracle, &result] {
        list(root, Path::new(""), &mut paths)?;
    }
    for path in paths {
        let (a, b) = (oracle.join(&path), result.join(&path));
        if !a.exists() {
            report.add(format!("extra file {}", path.display()));
            continue;
        }
        if !b.exists() {
            report.add(format!("missing file {}", path.display()));
            continue;
        }
        if path.extension().is_some_and(|s| s == "mca") {
            report.region(&path, &a, &b)?;
        } else {
            let load = |p| -> Result<Tag> {
                let bytes = fs::read(p)?;
                let compression = if bytes.starts_with(&[31, 139]) {
                    binary::Compression::Gzip
                } else {
                    binary::Compression::None
                };
                Ok(binary::read_compressed(&bytes, compression)?.1)
            };
            let (l, r) = (load(a)?, load(b)?);
            if let (Tag::Compound(x), Tag::Compound(y)) = (&l, &r) {
                report.semantic.items(&path.to_string_lossy(), x, y);
            }
            report.pair(&path.to_string_lossy(), l, r);
        }
    }
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
