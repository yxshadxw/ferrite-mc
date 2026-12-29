//! Read the test fixture using Ferrite's runtime chunk decoder, not just an NBT parser.
use ferrite_nbt::{List, Tag, binary};
use ferrite_world::{BlockStateRegistry, RegionFile, RuntimeRegistry, chunk_from_nbt_bytes};
use std::{error::Error, path::PathBuf};

fn main() -> Result<(), Box<dyn Error>> {
    let registry = RuntimeRegistry::load("vanilla/26.3/generated")?;
    for arg in std::env::args_os().skip(1) {
        let world = PathBuf::from(arg);
        ferrite_world::upgrade::check_world(&world)?;
        let dim = world.join("dimensions/minecraft/overworld");
        let bytes = RegionFile::open(dim.join("region/r.0.0.mca"), 0, 0)?
            .read_chunk(0, 0)?
            .ok_or("missing spawn chunk")?;
        let chunk = chunk_from_nbt_bytes(&bytes, -64, 384, &registry)?;
        let state = registry
            .block_state(chunk.block(1, 70, 1).ok_or("missing block")?)
            .ok_or("unmapped state")?;
        if state.name != "minecraft:chest" {
            return Err(format!("wrong block: {}", state.name).into());
        }
        let chest = chunk
            .block_entities
            .get(&(1, 70, 1))
            .ok_or("missing chest entity")?;
        let Some(Tag::List(List::Compound(items))) = chest.data.get("Items") else {
            return Err("missing chest contents".into());
        };
        if !items.iter().any(|e| {
            e.get("id") == Some(&Tag::from("minecraft:apple"))
                && e.get("count") == Some(&Tag::Int(3))
        }) {
            return Err("expected three apples".into());
        }
        let bytes = RegionFile::open(dim.join("entities/r.0.0.mca"), 0, 0)?
            .read_chunk(0, 0)?
            .ok_or("missing entities")?;
        let (_, Tag::Compound(root)) = binary::read_named(&bytes)? else {
            return Err("bad entity root".into());
        };
        let Some(Tag::List(List::Compound(entities))) = root.get("Entities") else {
            return Err("missing Entities".into());
        };
        if !entities
            .iter()
            .any(|e| e.get("id") == Some(&Tag::from("minecraft:armor_stand")))
        {
            return Err("missing armor stand".into());
        }
        let (_, sidecar) = binary::read_compressed(
            &std::fs::read(world.join("entities/c.0.0.nbt"))?,
            binary::Compression::Gzip,
        )?;
        if sidecar != Tag::Compound(root) {
            return Err("different entity sidecar".into());
        }
        println!(
            "{}: chunk, chest, three apples and armor stand OK",
            world.display()
        );
    }
    Ok(())
}
