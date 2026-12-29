//! `FlatLevelSource`: worlds that are the same layers of blocks everywhere (`minecraft:flat`).

use super::Dimension;
use super::generator::{ChunkGenerator, Generated};
use ferrite_world::{BlockStateRegistry, Chunk, RuntimeRegistry};
use serde_json::Value;
use std::sync::{Arc, OnceLock};

/// The `settings` of a flat generator.
#[derive(Debug, Clone, PartialEq)]
pub struct FlatSettings {
    pub biome: String,
    /// Block states and how many layers of each, from the bottom up.
    pub layers: Vec<(u16, u32)>,
}

impl FlatSettings {
    pub fn parse(settings: &Value) -> Result<Self, String> {
        let biome = settings["biome"].as_str().unwrap_or("minecraft:plains");
        let layers = settings["layers"].as_array().ok_or("no `layers`")?;
        let layers = layers.iter().map(|layer| {
            let block = layer["block"].as_str().unwrap_or_default();
            let block = ferrite_data::blocks::default_state(&ferrite_datapack::full_id(block))
                .ok_or_else(|| format!("no block `{block}`"))?;
            let height = layer["height"].as_u64().unwrap_or(0);
            let height = u32::try_from(height).ok().filter(|height| *height <= 4064);
            Ok((block, height.ok_or("a layer is too high")?))
        });
        Ok(Self {
            biome: ferrite_datapack::full_id(biome),
            layers: layers.collect::<Result<_, String>>()?,
        })
    }

    /// Parts of the settings this server leaves out of the world.
    pub fn unsupported(settings: &Value) -> Vec<&'static str> {
        let mut out = Vec::new();
        for flag in ["features", "lakes"] {
            if settings[flag].as_bool() == Some(true) {
                out.push(flag);
            }
        }
        let structures = &settings["structure_overrides"];
        if structures.as_array().is_none_or(|all| !all.is_empty()) {
            out.push("structure_overrides");
        }
        out
    }
}

/// Makes the chunks of a flat world. Every chunk is a copy of the first.
pub struct FlatGenerator {
    settings: FlatSettings,
    registry: Arc<RuntimeRegistry>,
    shape: Dimension,
    chunk: OnceLock<Result<(Chunk, ferrite_world::LightData), String>>,
}

impl FlatGenerator {
    /// `shape` is the dimension of the game with the height and light of this one.
    pub fn new(settings: FlatSettings, registry: Arc<RuntimeRegistry>, shape: Dimension) -> Self {
        Self {
            settings,
            registry,
            shape,
            chunk: OnceLock::new(),
        }
    }

    /// One above the highest layer that is not air.
    fn top(&self) -> i32 {
        let (mut y, mut top) = (self.shape.min_y(), self.shape.min_y());
        for &(state, height) in &self.settings.layers {
            y += height as i32;
            if !ferrite_data::block_props::get(state).is_air {
                top = y;
            }
        }
        top.min(self.shape.min_y() + self.shape.height())
    }

    fn build(&self) -> anyhow::Result<(Chunk, ferrite_world::LightData)> {
        let registry = &*self.registry;
        let biome = registry
            .biome_id(&self.settings.biome)
            .ok_or_else(|| anyhow::anyhow!("no biome {}", self.settings.biome))?;
        let air = ferrite_data::blocks::default_state("minecraft:air").unwrap_or(0);
        let height = self.shape.height() as usize;
        let mut chunk = Chunk::new(
            self.shape.min_y(),
            height as u32,
            u32::from(air),
            biome,
            registry.block_bits(),
            registry.biome_bits(),
        )?;
        let states = (self.settings.layers.iter())
            .flat_map(|&(state, count)| std::iter::repeat_n(state, count as usize));
        for (layer, state) in states.take(height).enumerate() {
            let start = (layer % 16) * 256;
            for index in start..start + 256 {
                chunk.sections_mut()[layer / 16].set_block(index, u32::from(state), registry)?;
            }
        }
        chunk.recompute_heightmaps(registry);
        let light = super::anvil::flat_light(self.shape, &chunk);
        Ok((chunk, light))
    }
}

impl ChunkGenerator for FlatGenerator {
    fn is_flat_preset(&self) -> bool {
        true
    }
    fn generate(&self, _: Dimension, _: i32, _: i32) -> anyhow::Result<Generated> {
        let made = (self.chunk).get_or_init(|| self.build().map_err(|error| format!("{error:#}")));
        let (chunk, light) = made.clone().map_err(anyhow::Error::msg)?;
        Ok(Generated { chunk, light })
    }

    fn spawn_height(&self, _: Dimension, _: i32, _: i32) -> anyhow::Result<i32> {
        Ok(self.top())
    }

    fn locate_biome(
        &self,
        _: Dimension,
        target: &str,
        [x, y, z]: [i32; 3],
        _: i32,
    ) -> anyhow::Result<Option<(i32, i32, i32)>> {
        let here = match target.strip_prefix('#') {
            Some(_) => super::pack_startup::members("worldgen/biome", target)
                .contains(&self.settings.biome),
            None => ferrite_datapack::full_id(target) == self.settings.biome,
        };
        Ok(here.then_some((x, y, z)))
    }

    fn biome_at(&self, _: Dimension, _: i32, _: i32, _: i32) -> anyhow::Result<String> {
        Ok(self.settings.biome.clone())
    }

    fn locate_structure(
        &self,
        _: Dimension,
        _: &str,
        _: i32,
        _: i32,
        _: i32,
    ) -> anyhow::Result<Option<(i32, i32, i32)>> {
        Ok(None)
    }

    fn structure_starts(
        &self,
        _: Dimension,
        _: i32,
        _: i32,
    ) -> anyhow::Result<Vec<super::generator::StructureStart>> {
        Ok(Vec::new())
    }

    fn structure_at(&self, _: Dimension, _: &str, _: i32, _: i32, _: i32) -> anyhow::Result<bool> {
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_lie_on_the_bottom_of_the_world() {
        let base =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vanilla/26.3/generated");
        if !base.join("reports/blocks.json").is_file() {
            return;
        }
        let registry = Arc::new(RuntimeRegistry::load(&base).unwrap());
        let settings = serde_json::json!({
            "biome": "desert",
            "layers": [
                { "block": "bedrock", "height": 1 },
                { "block": "minecraft:sandstone", "height": 20 },
                { "block": "air", "height": 4 },
            ],
        });
        assert_eq!(
            FlatSettings::unsupported(&settings),
            ["structure_overrides"]
        );
        let settings = FlatSettings::parse(&settings).unwrap();
        for shape in Dimension::ALL {
            let world = FlatGenerator::new(settings.clone(), Arc::clone(&registry), shape);
            let floor = shape.min_y();
            assert_eq!(world.spawn_height(shape, 5, 5).unwrap(), floor + 21);
            let chunk = world.generate(shape, 3, -8).unwrap().chunk;
            let is = |up: i32, name: &str| {
                let state = ferrite_data::blocks::default_state(name).unwrap();
                assert_eq!(
                    chunk.block(4, floor + up, 9),
                    Some(u32::from(state)),
                    "{up}"
                );
            };
            is(0, "minecraft:bedrock");
            is(1, "minecraft:sandstone");
            is(20, "minecraft:sandstone");
            is(21, "minecraft:air");
        }
        let wrong = serde_json::json!({ "layers": [{ "block": "test:none", "height": 1 }] });
        assert!(
            FlatSettings::parse(&wrong)
                .unwrap_err()
                .contains("test:none")
        );
    }
}
