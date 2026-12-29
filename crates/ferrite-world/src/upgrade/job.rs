//! Each input file owns a private output tree and a report. Rename commits a checkpoint.
//! Only a complete, collision-free assembly is exposed at the requested destination.
use super::{
    fixes::{Issues, Root},
    *,
};
use crate::{RegionCompression, RegionFile};
use ferrite_nbt::{List, binary::Compression};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Write},
    path::PathBuf,
    sync::mpsc,
    thread,
};

const REPORT: &str = "ferrite-upgrade.jsonl";
fn err(s: impl Into<String>) -> io::Error {
    io::Error::other(s.into())
}
fn walk(root: &Path, f: &mut impl FnMut(&Path) -> io::Result<()>) -> io::Result<()> {
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let path = entry.path();
        let ty = entry.file_type()?;
        if ty.is_dir() {
            walk(&path, f)?;
        } else if ty.is_file() {
            f(&path)?;
        } else {
            return Err(err(format!("symlink or special file: {}", path.display())));
        }
    }
    Ok(())
}
fn key(path: &Path) -> String {
    format!("{:x}", Sha256::digest(path.as_os_str().as_encoded_bytes()))
}
fn fingerprint(root: &Path) -> io::Result<String> {
    // Bind every file to its relative path. XOR avoids retaining a sorted list in memory.
    let mut total = [0u8; 32];
    let mut buf = vec![0; 65536];
    walk(root, &mut |path| {
        let mut hash = Sha256::new();
        hash.update(key(path.strip_prefix(root).unwrap()));
        let mut file = File::open(path)?;
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
        }
        for (dst, b) in total.iter_mut().zip(hash.finalize()) {
            *dst ^= b;
        }
        Ok(())
    })?;
    Ok(format!("{:x}", Sha256::digest(total)))
}
fn check_empty(output: &Path) -> io::Result<()> {
    if output.is_symlink()
        || output.try_exists()? && fs::read_dir(output)?.next().transpose()?.is_some()
    {
        return Err(err("destination must be empty"));
    }
    Ok(())
}
fn prepare(source: &Path, output: &Path) -> io::Result<PathBuf> {
    check_empty(output)?;
    let name = output
        .file_name()
        .ok_or_else(|| err("missing destination name"))?;
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    // Require an existing parent to resolve aliases before writing anything.
    let output = parent.canonicalize()?.join(name);
    if output.starts_with(source) || source.starts_with(&output) {
        return Err(err("source and destination overlap"));
    }
    Ok(output)
}

pub(crate) fn run(args: &[String]) -> io::Result<()> {
    if !(args.len() == 2 || args.len() == 3 && args[2] == "--resume") {
        return Err(err(
            "usage: ferrite-server convert upgrade <world> <new-folder> [--resume]",
        ));
    }
    let source = Path::new(&args[0]).canonicalize()?;
    let output = prepare(&source, Path::new(&args[1]))?;
    let stage = output.with_file_name(format!(".{}.upgrade", key(&output)));
    if source.starts_with(&stage) || stage.is_symlink() {
        return Err(err("unsafe staging path"));
    }
    let hash = fingerprint(&source)?;
    let (_, root) = read_dat(&source.join("level.dat"))?;
    let Some(Tag::Compound(d)) = root.get("Data") else {
        return Err(err("missing level Data"));
    };
    let Some(&Tag::Int(version @ 1519..=DATA_VERSION)) = d.get("DataVersion") else {
        return Err(err("expected Java 1.13 to 26.3 level.dat"));
    };
    let identity = format!("Ferrite-5023-v1 {} {hash}", key(&source));
    let marker = stage.join("source");
    if args.len() == 3 {
        walk(&stage, &mut |_| Ok(()))?;
        if fs::read_to_string(&marker)? != identity {
            return Err(err("resume source changed"));
        }
    } else {
        fs::create_dir(&stage).map_err(|e| {
            err(format!(
                "creating {}: {e}; use --resume for an interrupted conversion",
                stage.display()
            ))
        })?;
        fs::write(&marker, identity)?;
    }
    let lock = File::open(&marker)?;
    lock.try_lock()
        .map_err(|_| err("conversion already active"))?;
    let job = Job {
        source,
        stage,
        version,
    };
    job.process()?;
    let ready = job.assemble(&hash)?;
    let mut totals = std::collections::BTreeMap::<String, u64>::new();
    let reader = io::BufReader::new(File::open(ready.join(REPORT))?);
    for line in io::BufRead::lines(reader).skip(1) {
        let entry: serde_json::Value = serde_json::from_str(&line?)?;
        if let (Some(kind), Some(count)) = (entry["kind"].as_str(), entry["count"].as_u64()) {
            *totals.entry(kind.into()).or_default() += count;
        }
    }
    if fingerprint(&job.source)? != hash {
        return Err(err("source changed during conversion"));
    }
    let chunks = totals.get("corrupt chunk").copied().unwrap_or_default();
    let regions = totals.get("corrupt region").copied().unwrap_or_default();
    if chunks != 0 || regions != 0 {
        let warning = format!(
            "WARNING: INCOMPLETE WORLD. Skipped {chunks} corrupt chunks and {regions} corrupt regions.\n\
             Opening this world may permanently replace missing terrain. Java ignores this warning.\n\
             Review {REPORT}. Repair the source copy and convert again, or explicitly accept regeneration by removing {DAMAGE} before starting Ferrite.\n"
        );
        File::create_new(ready.join(DAMAGE))?.write_all(warning.as_bytes())?;
        eprintln!("{warning}");
    }
    check_empty(&output)?;
    if output.try_exists()? {
        fs::remove_dir(&output)?;
    }
    fs::rename(ready, &output)?;
    for (kind, count) in totals {
        eprintln!("upgrade: {kind}: {count}");
    }
    drop(lock);
    fs::remove_dir_all(&job.stage)?;
    println!(
        "Source fingerprint before and after: {hash}\nReport: {}",
        output.join(REPORT).display()
    );
    Ok(())
}

struct Job {
    source: PathBuf,
    stage: PathBuf,
    version: i32,
}
impl Job {
    fn process(&self) -> io::Result<()> {
        thread::scope(|scope| {
            let mut workers = Vec::new();
            let mut queues = Vec::new();
            for _ in 0..thread::available_parallelism()?.get().min(4) {
                let (tx, rx) = mpsc::sync_channel::<PathBuf>(2);
                queues.push(tx);
                workers.push(scope.spawn(move || -> io::Result<()> {
                    for path in rx {
                        self.file(&path)
                            .map_err(|e| err(format!("{}: {e}", path.display())))?;
                    }
                    Ok(())
                }));
            }
            let mut i = 0;
            let result = walk(&self.source, &mut |p| {
                let path = p.strip_prefix(&self.source).unwrap();
                queues[i]
                    .send(path.into())
                    .map_err(|_| err("conversion worker stopped"))?;
                i = (i + 1) % queues.len();
                Ok(())
            });
            drop(queues);
            for worker in workers {
                worker
                    .join()
                    .map_err(|_| err("conversion worker panicked"))??;
            }
            result
        })
    }
    fn file(&self, path: &Path) -> io::Result<()> {
        let id = key(path);
        let checkpoint = self.stage.join(&id);
        if checkpoint.is_dir() {
            return Ok(());
        }
        let tmp = self.stage.join(format!("{id}.tmp"));
        if tmp.try_exists()? {
            fs::remove_dir_all(&tmp)?;
        }
        fs::create_dir(&tmp)?;
        let dir = tmp.join("tree");
        let source = self.source.join(path);
        let rel = metadata::destination(path);
        let dest = dir.join(&rel);
        fs::create_dir_all(dest.parent().unwrap())?;
        let mut report = File::create_new(tmp.join("report"))?;
        let mut issues = Issues::default();
        let name = rel.file_name().and_then(|s| s.to_str()).unwrap_or_default();
        let folder = rel
            .parent()
            .and_then(Path::file_name)
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        if let Some((rx, rz)) = crate::convert::parse_mca_coords(name)
            && matches!(folder, "region" | "entities" | "poi")
            && rel.starts_with("dimensions")
        {
            self.region(&mut report, path, &dir, rx, rz)?;
        } else if path == Path::new("level.dat") {
            let (name, mut root) = read_dat(&source)?;
            let Some(Tag::Compound(d)) = root.get_mut("Data") else {
                return Err(err("invalid Data"));
            };
            fixes::record(d, Root::Data, self.version, &mut issues)?;
            for (out, data) in metadata::level(d, self.version, &mut issues) {
                let saved = [
                    ("DataVersion".into(), DATA_VERSION.into()),
                    ("data".into(), data.into()),
                ]
                .into_iter()
                .collect();
                write_dat(&dir.join(out), "", saved)?;
            }
            write_dat(&dest, &name, root)?;
        } else if name.ends_with(".dat")
            && (rel.starts_with("players/data") || metadata::known_saved_data(&rel))
        {
            let (root_name, mut root) = read_dat(&source)?;
            if path == Path::new("data/idcounts.dat") && !root.contains_key("data") {
                let mut ids = std::mem::take(&mut root);
                if let Some(Tag::Short(n)) = ids.get("map") {
                    ids.insert("map".into(), i32::from(*n).into());
                }
                root.insert("data".into(), ids.into());
            }
            let kind = if rel.starts_with("players/data") {
                Root::Player
            } else {
                Root::Data
            };
            let v = fixes::record(&mut root, kind, self.version, &mut issues)?;
            if v < DATA_VERSION
                && let Some(Tag::Compound(data)) = root.get_mut("data")
            {
                metadata::saved(&rel, data, v);
            }
            if rel.starts_with("players/data") {
                player::export(&dir, name, &root, &mut issues)?;
            }
            if rel == Path::new("data/minecraft/scoreboard.dat")
                && !self
                    .source
                    .join("data/ferrite/command_state.dat")
                    .try_exists()?
                && let Some(Tag::Compound(data)) = root.get("data")
            {
                write_dat(
                    &dir.join("data/ferrite/command_state.dat"),
                    "",
                    companions::command_state(data),
                )?;
            }
            write_dat(&dest, &root_name, root)?;
        } else if rel.starts_with("generated")
            && rel.extension().is_some_and(|ext| ext == "nbt")
            && rel
                .components()
                .nth(2)
                .is_some_and(|c| c.as_os_str() == "structure")
        {
            let (root_name, mut root) = read_dat(&source)?;
            fixes::record(&mut root, Root::Data, self.version, &mut issues)?;
            write_dat(&dest, &root_name, root)?;
        } else if name.ends_with(".json")
            && let Some(kind) = ["stats", "advancements"]
                .into_iter()
                .find(|k| rel.starts_with(Path::new("players").join(k)))
        {
            progress_file(&source, &dest, kind, self.version, &mut issues)?;
        } else if name.ends_with(".mcc")
            && matches!(folder, "region" | "entities" | "poi")
            && rel.starts_with("dimensions")
        {
            // RegionFile reads any referenced external payload and writes a new sidecar
            // only if recompression still exceeds the sector count limit.
            issues.add(
                "external payload handled by region; orphan not imported",
                name,
            );
        } else if path != Path::new("session.lock") {
            fs::copy(source, &dest)?;
            issues.add("copied opaque file", name);
        }
        log(&mut report, path, None, issues)?;
        drop(report);
        fs::rename(tmp, checkpoint)
    }
    fn region(
        &self,
        report: &mut File,
        path: &Path,
        tree: &Path,
        rx: i32,
        rz: i32,
    ) -> io::Result<()> {
        if rx.checked_mul(32).is_none() || rz.checked_mul(32).is_none() {
            return Err(err("region outside coordinate range"));
        }
        let src = self.source.join(path);
        let region = RegionFile::offline(&src, rx, rz);
        let destination = tree.join(metadata::destination(path));
        let dest = destination.as_path();
        let output = RegionFile::offline(dest, rx, rz);
        let parent = dest.parent().unwrap();
        let terrain = parent.ends_with("region");
        let overworld = parent.parent().unwrap().ends_with(metadata::OVERWORLD);
        let entity_path = parent
            .parent()
            .unwrap()
            .join("entities")
            .join(dest.file_name().unwrap());
        let entities = RegionFile::offline(&entity_path, rx, rz);
        let length = fs::metadata(&src)?.len();
        if length == 0 {
            return Ok(());
        }
        if length < 8192 {
            let mut issues = Issues::default();
            issues.add("corrupt region", "short header");
            return log(report, path, None, issues);
        }
        for (x, z) in region.present_chunks().map_err(io::Error::other)? {
            let mut issues = Issues::default();
            let mut decode = || -> io::Result<(String, Compound)> {
                let raw = region
                    .read_chunk(x, z)
                    .map_err(io::Error::other)?
                    .ok_or_else(|| err("missing payload"))?;
                let (name, Tag::Compound(mut c)) =
                    binary::read_named(&raw).map_err(io::Error::other)?
                else {
                    return Err(err("non-compound chunk"));
                };
                let v = fixes::record(&mut c, Root::Data, self.version, &mut issues)?;
                if parent.ends_with("poi") {
                    records::progress::points(&mut c, v);
                }
                if terrain {
                    terrain::upgrade(&mut c, v, overworld, &mut issues)?;
                    if c.get("xPos") != Some(&Tag::Int(x)) || c.get("zPos") != Some(&Tag::Int(z)) {
                        return Err(err("chunk coordinate mismatch"));
                    }
                }
                Ok((name, c))
            };
            match decode() {
                Ok((name, mut c)) => {
                    if parent.ends_with("entities")
                        && matches!(c.get("Entities"),Some(Tag::List(List::Compound(items))) if !items.is_empty())
                    {
                        companions::sidecar(tree, parent.parent().unwrap(), x, z, &c)?;
                    }
                    if terrain
                        && let Some(Tag::List(List::Compound(items))) = c.get("Entities")
                        && !items.is_empty()
                    {
                        fs::create_dir_all(entity_path.parent().unwrap())?;
                        let data = [
                            ("Entities".into(), c.shift_remove("Entities").unwrap()),
                            ("DataVersion".into(), DATA_VERSION.into()),
                            ("Position".into(), Tag::IntArray(vec![x, z])),
                        ]
                        .into_iter()
                        .collect();
                        companions::sidecar(tree, parent.parent().unwrap(), x, z, &data)?;
                        write_chunk(&entities, x, z, "", data)?;
                    }
                    write_chunk(&output, x, z, &name, c)?;
                }
                Err(e) => issues.add("corrupt chunk", &e.to_string()),
            }
            log(report, path, Some([x, z]), issues)?;
        }
        Ok(())
    }
    fn assemble(&self, hash: &str) -> io::Result<PathBuf> {
        let ready = self.stage.join("ready");
        if ready.try_exists()? {
            fs::remove_dir_all(&ready)?;
        }
        fs::create_dir(&ready)?;
        let mut report = File::create_new(ready.join(REPORT))?;
        writeln!(
            report,
            "{}",
            serde_json::json!({"source_fingerprint":hash,"from":self.version,"to":DATA_VERSION})
        )?;
        walk(&self.source, &mut |path| {
            let checkpoint = self
                .stage
                .join(key(path.strip_prefix(&self.source).unwrap()));
            io::copy(&mut File::open(checkpoint.join("report"))?, &mut report)?;
            let tree = checkpoint.join("tree");
            walk(&tree, &mut |p| {
                let out = ready.join(p.strip_prefix(&tree).unwrap());
                fs::create_dir_all(out.parent().unwrap())?;
                fs::hard_link(p, &out)
                    .map_err(|e| err(format!("assembling {}: {e}", out.display())))
            })
        })?;
        // Ferrite still opens Nether and End Anvil terrain from their old paths.
        // Never hard-link these to the vanilla copies. Later writes must be independent.
        for (dim, legacy) in [("the_nether", "DIM-1"), ("the_end", "DIM1")] {
            let source = ready.join("dimensions/minecraft").join(dim).join("region");
            if source.is_dir() {
                let target = ready.join(legacy).join("region");
                fs::create_dir_all(&target)?;
                for file in fs::read_dir(source)? {
                    let file = file?;
                    if file.file_type()?.is_file() {
                        let mut out = File::create_new(target.join(file.file_name()))?;
                        io::copy(&mut File::open(file.path())?, &mut out)?;
                    }
                }
            }
        }
        Ok(ready)
    }
}
fn log(out: &mut File, path: &Path, chunk: Option<[i32; 2]>, issues: Issues) -> io::Result<()> {
    // The same world gives the same report on every system.
    let name = path
        .iter()
        .map(|part| part.to_string_lossy())
        .collect::<Vec<_>>()
        .join("/");
    for ((kind, detail), count) in issues.0 {
        writeln!(
            out,
            "{}",
            serde_json::json!({"file":name,"chunk":chunk,"kind":kind,"detail":detail,"count":count})
        )?;
    }
    Ok(())
}
fn read_dat(path: &Path) -> io::Result<(String, Compound)> {
    if fs::metadata(path)?.len() > 64 << 20 {
        return Err(err("oversize .dat"));
    }
    let bytes = fs::read(path)?;
    let compression = if bytes.starts_with(&[31, 139]) {
        Compression::Gzip
    } else {
        Compression::None
    };
    let (name, Tag::Compound(root)) =
        binary::read_compressed(&bytes, compression).map_err(io::Error::other)?
    else {
        return Err(err("non-compound .dat"));
    };
    Ok((name, root))
}
pub(super) fn write_dat(path: &Path, name: &str, root: Compound) -> io::Result<()> {
    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(
        path,
        binary::write_compressed(name, &Tag::Compound(root), Compression::Gzip)
            .map_err(io::Error::other)?,
    )
}
fn write_chunk(file: &RegionFile, x: i32, z: i32, name: &str, c: Compound) -> io::Result<()> {
    let bytes = binary::write_named(name, &Tag::Compound(c)).map_err(io::Error::other)?;
    file.write_chunk(x, z, &bytes, RegionCompression::Zlib)
        .map_err(io::Error::other)
}

fn progress_file(
    source: &Path,
    dest: &Path,
    kind: &str,
    fallback: i32,
    issues: &mut Issues,
) -> io::Result<()> {
    let Ok(mut root) = serde_json::from_slice::<serde_json::Value>(&fs::read(source)?) else {
        issues.add("copied unreadable player progress", kind);
        fs::copy(source, dest)?;
        return Ok(());
    };
    let v = root
        .get("DataVersion")
        .and_then(serde_json::Value::as_i64)
        .map_or(fallback, |v| v as i32);
    if v < DATA_VERSION {
        root = records::progress::json(kind, root, v);
        root["DataVersion"] = DATA_VERSION.into();
    }
    fs::write(dest, serde_json::to_vec(&root)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::upgrade::check_world;
    fn setup() -> (tempfile::TempDir, Vec<String>) {
        let temp = tempfile::tempdir().unwrap();
        let src = temp.path().join("source");
        let out = temp.path().join("dest");
        let Tag::Compound(level) =
            ferrite_nbt::snbt::parse("{Data:{DataVersion:2860,SpawnX:1,SpawnY:2,SpawnZ:3}}")
                .unwrap()
        else {
            panic!()
        };
        write_dat(&src.join("level.dat"), "", level).unwrap();
        (
            temp,
            vec![src.display().to_string(), out.display().to_string()],
        )
    }
    #[test]
    fn preserve_unknown_saved_data_as_bytes() {
        let (_temp, args) = setup();
        let rel = "data/minecraft/plugin.dat";
        let src = Path::new(&args[0]).join(rel);
        fs::create_dir_all(src.parent().unwrap()).unwrap();
        fs::write(src, b"plugin data").unwrap();
        run(&args).unwrap();
        let out = Path::new(&args[1]);
        assert_eq!(fs::read(out.join(rel)).unwrap(), b"plugin data");
        assert!(fs::read_to_string(out.join(REPORT)).unwrap().contains(rel));
    }
    #[test]
    fn uncompressed_map_counter() {
        let (_temp, args) = setup();
        let src = Path::new(&args[0]);
        fs::create_dir(src.join("data")).unwrap();
        let root = ferrite_nbt::snbt::parse("{map:12s}").unwrap();
        fs::write(
            src.join("data/idcounts.dat"),
            binary::write_named("", &root).unwrap(),
        )
        .unwrap();
        run(&args).unwrap();
        let (_, root) =
            read_dat(&Path::new(&args[1]).join("data/minecraft/maps/last_id.dat")).unwrap();
        let Tag::Compound(data) = &root["data"] else {
            panic!()
        };
        assert_eq!(data["map"], Tag::Int(12));
    }
    #[test]
    fn source_safety() {
        let (_temp, mut args) = setup();
        let src = PathBuf::from(&args[0]);
        let hash = fingerprint(&src).unwrap();
        let dest = PathBuf::from(&args[1]);
        fs::create_dir(&dest).unwrap();
        fs::write(dest.join("keep"), "sentinel").unwrap();
        assert!(run(&args).is_err());
        assert_eq!(fs::read(dest.join("keep")).unwrap(), b"sentinel");
        args[1] = src.join("nested").display().to_string();
        assert!(run(&args).is_err());
        assert!(!src.join("nested").exists());
        assert_eq!(hash, fingerprint(&src).unwrap());
    }
    #[cfg(unix)]
    #[test]
    fn rejects_aliases() {
        let (temp, args) = setup();
        let link = temp.path().join("alias");
        std::os::unix::fs::symlink(&args[0], &link).unwrap();
        assert!(prepare(Path::new(&args[0]), &link.join("out")).is_err());
        std::os::unix::fs::symlink(&args[0], link.join("cycle")).unwrap();
        assert!(run(&args).is_err());
    }
    #[test]
    fn resume_verified_checkpoint() {
        let (_temp, mut args) = setup();
        // `run` names the checkpoint after the resolved paths, which differ from the
        // given ones on Windows and wherever the temporary folder is a link.
        let source = PathBuf::from(&args[0]).canonicalize().unwrap();
        let out = prepare(&source, Path::new(&args[1])).unwrap();
        let stage = out.with_file_name(format!(".{}.upgrade", key(&out)));
        fs::create_dir(&stage).unwrap();
        fs::write(
            stage.join("source"),
            format!(
                "Ferrite-5023-v1 {} {}",
                key(&source),
                fingerprint(&source).unwrap()
            ),
        )
        .unwrap();
        let job = Job {
            source,
            stage,
            version: 2860,
        };
        job.file(Path::new("level.dat")).unwrap();
        args.push("--resume".into());
        let extra = job.source.join("changed");
        fs::write(&extra, b"new").unwrap();
        let refused = run(&args).unwrap_err().to_string();
        assert!(refused.contains("resume source changed"), "{refused}");
        fs::remove_file(extra).unwrap();
        run(&args).unwrap();
        check_world(Path::new(&args[1])).unwrap();
    }
    #[test]
    fn damaged_region_also_blocks_startup() {
        let (_temp, args) = setup();
        let src = Path::new(&args[0]);
        fs::create_dir(src.join("region")).unwrap();
        fs::write(src.join("region/r.0.0.mca"), [1; 120]).unwrap();
        run(&args).unwrap();
        let dest = Path::new(&args[1]);
        assert!(check_world(dest).is_err());
        assert!(
            fs::read_to_string(dest.join(DAMAGE))
                .unwrap()
                .contains("1 corrupt regions")
        );
    }
    #[test]
    fn damaged_neighbor_and_modded_stack() {
        let (_temp, args) = setup();
        let src = Path::new(&args[0]);
        let dest = Path::new(&args[1]);
        fs::create_dir(src.join("region")).unwrap();
        fs::write(src.join("region/r.-1.0.mca"), []).unwrap();
        let region = RegionFile::offline(&src.join("region/r.0.0.mca"), 0, 0);
        region
            .write_chunk(0, 0, b"broken", RegionCompression::Zlib)
            .unwrap();
        let Tag::Compound(c)=ferrite_nbt::snbt::parse(r#"{DataVersion:2860,xPos:1,zPos:0,Status:full,sections:[],block_entities:[{id:"minecraft:chest",Items:[{id:"mod:wrench",Count:1b},{id:"mod:wrench",Count:2b}]}]}"#).unwrap() else {panic!()};
        write_chunk(&region, 1, 0, "", c).unwrap();
        let before = fingerprint(src).unwrap();
        run(&args).unwrap();
        assert_eq!(before, fingerprint(src).unwrap());
        let report = fs::read_to_string(dest.join(REPORT)).unwrap();
        assert!(check_world(dest).unwrap_err().to_string().contains(DAMAGE));
        assert!(
            fs::read_to_string(dest.join(DAMAGE))
                .unwrap()
                .contains("1 corrupt chunks")
        );
        fs::remove_file(dest.join(DAMAGE)).unwrap();
        check_world(dest).unwrap();
        assert!(!report.contains("short header"));
        assert!(
            report.contains("corrupt chunk")
                && report.contains("mod:wrench")
                && report.contains("\"count\":2")
        );
        let converted = RegionFile::offline(
            &dest.join(metadata::OVERWORLD).join("region/r.0.0.mca"),
            0,
            0,
        );
        let raw = converted.read_chunk(1, 0).unwrap().unwrap();
        let (_, Tag::Compound(root)) = binary::read_named(&raw).unwrap() else {
            panic!()
        };
        assert_eq!(root["DataVersion"], Tag::Int(DATA_VERSION));
        assert!(raw.windows(10).any(|s| s == b"mod:wrench"));
    }
}
