//! Resolve the overworld preset from the active data, preserving Ferrite's
//! standard generator path when level-type is absent or normal.
use super::{
    ChunkGenerator, Dimension, RustGenerator,
    flat_world::{FlatGenerator, FlatSettings},
};
use anyhow::{Context, Result};
use ferrite_world::{BlockStateRegistry, RuntimeRegistry};
use std::{path::Path, sync::Arc};

pub fn overworld(
    seed: u64,
    registry: Arc<RuntimeRegistry>,
    data: &Path,
    kind: &str,
    settings: &str,
) -> Result<Arc<dyn ChunkGenerator>> {
    let kind = kind.strip_prefix("minecraft:").unwrap_or(kind);
    let preset = match kind {
        "flat" | "amplified" | "large_biomes" => kind,
        _ => {
            return Ok(Arc::new(RustGenerator::with_vanilla_data(
                seed, registry, data,
            )));
        }
    };
    let path = data
        .join("data/minecraft/worldgen/world_preset")
        .join(format!("{preset}.json"));
    let file: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).with_context(|| path.display().to_string())?)?;
    let generator = &file["dimensions"]["minecraft:overworld"]["generator"];
    if preset == "flat" {
        let mut defaults = generator["settings"].clone();
        if !settings.trim().is_empty() {
            let options: serde_json::Value =
                serde_json::from_str(settings).context("generator-settings")?;
            defaults
                .as_object_mut()
                .context("flat preset settings")?
                .extend(
                    options
                        .as_object()
                        .context("generator-settings must be an object")?
                        .clone(),
                );
        }
        let layers = FlatSettings::parse(&defaults).map_err(anyhow::Error::msg)?;
        anyhow::ensure!(
            registry.biome_id(&layers.biome).is_some(),
            "unknown flat biome {}",
            layers.biome
        );
        return Ok(Arc::new(FlatGenerator::new(
            layers,
            registry,
            Dimension::Overworld,
        )));
    }
    Ok(Arc::new(
        RustGenerator::for_dimension(
            seed,
            registry,
            data,
            Dimension::Overworld,
            generator,
            preset,
        )
        .map_err(anyhow::Error::msg)?,
    ))
}

#[test]
fn presets_use_generated_settings() {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vanilla/26.3/generated");
    let reg = Arc::new(RuntimeRegistry::load(&data).unwrap());
    let dim = Dimension::Overworld;
    let flat = overworld(1, reg.clone(), &data, "minecraft:flat", "{}").unwrap();
    assert_eq!(flat.spawn_height(dim, 0, 0).unwrap(), -60);
    assert!(overworld(1, reg.clone(), &data, "flat", "[]").is_err());
    let mut samples = Vec::new();
    for kind in ["normal", "minecraft:large_biomes", "amplified"] {
        let genr = overworld(1, reg.clone(), &data, kind, "{}").unwrap();
        samples.push([0, 500, 1200, 4000].map(|x| genr.spawn_height(dim, x, 10).unwrap()));
    }
    assert_ne!(samples[0], samples[1]);
    assert_ne!(samples[0], samples[2]);
}
