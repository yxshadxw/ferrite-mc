//! Offline Anvil migration. No live region state is accessed here.
use std::{fs, io, path::Path};

use crate::DATA_VERSION;
use ferrite_nbt::{Compound, Tag, binary};
mod companions;
mod fixes;
mod job;
mod legacy;
mod metadata;
mod player;
mod records;
mod structures;
mod terrain;
pub(crate) use job::run;

/// Convert one record as the official converter would. Only for `examples/compare_records.rs`.
#[doc(hidden)]
pub fn convert_record(kind: &str, tag: Tag, version: i32) -> Option<Tag> {
    records::single(kind, tag, version)
}

const DAMAGE: &str = "FERRITE-INCOMPLETE.txt";

/// Run before any startup write (including configured difficulty).
pub fn check_world(world: &Path) -> io::Result<()> {
    if world.join(DAMAGE).try_exists()? {
        return Err(io::Error::other(format!(
            "Incomplete world upgrade at {}. Read {DAMAGE} and ferrite-upgrade.jsonl before allowing terrain regeneration.",
            world.display()
        )));
    }
    let level = world.join("level.dat");
    let invalid = |why: &str| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "{}: {why}. Stop the server and run ferrite-server convert upgrade \"{}\" <new-folder>",
                level.display(),
                world.display()
            ),
        )
    };
    if !level.try_exists()? {
        for folder in [
            "region",
            "DIM-1/region",
            "DIM1/region",
            "dimensions/minecraft/overworld/region",
        ] {
            let dir = world.join(folder);
            if dir.try_exists()? && fs::read_dir(dir)?.next().transpose()?.is_some() {
                return Err(invalid("missing level.dat beside existing terrain"));
            }
        }
        return Ok(());
    }
    let (_, Tag::Compound(root)) =
        binary::read_compressed(&fs::read(level.clone())?, binary::Compression::Gzip)
            .map_err(|_| invalid("unreadable NBT"))?
    else {
        return Err(invalid("invalid root"));
    };
    let Some(Tag::Compound(data)) = root.get("Data") else {
        return Err(invalid("missing Data"));
    };
    match data.get("DataVersion") {
        Some(Tag::Int(DATA_VERSION)) => Ok(()),
        Some(Tag::Int(v)) if *v > DATA_VERSION => Err(io::Error::other(format!(
            "{}: DataVersion {v} is newer than {DATA_VERSION}",
            level.display()
        ))),
        _ => Err(invalid("old or missing DataVersion")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn startup_refuses_old_terrain_without_writing() {
        let dir = tempfile::tempdir().unwrap();
        let world = dir.path();
        check_world(world).unwrap();
        fs::create_dir(world.join("region")).unwrap();
        fs::write(world.join("region/r.0.0.mca"), []).unwrap();
        assert!(check_world(world).is_err());
        for v in [2860, 5024, DATA_VERSION] {
            let mut data = ferrite_nbt::Compound::new();
            data.insert("DataVersion".into(), Tag::Int(v));
            let mut root = ferrite_nbt::Compound::new();
            root.insert("Data".into(), Tag::Compound(data));
            let bytes =
                binary::write_compressed("", &Tag::Compound(root), binary::Compression::Gzip)
                    .unwrap();
            let level = world.join("level.dat");
            fs::write(&level, &bytes).unwrap();
            let result = check_world(world);
            assert_eq!(result.is_ok(), v == DATA_VERSION);
            if v < DATA_VERSION {
                assert!(result.unwrap_err().to_string().contains("convert upgrade"));
            }
            assert_eq!(fs::read(level).unwrap(), bytes);
        }
    }
}
