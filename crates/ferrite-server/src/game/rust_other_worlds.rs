//! The generators of the dimensions data packs add.

use super::*;
use crate::game::flat_world::{FlatGenerator, FlatSettings};
use serde_json::Value;

/// What is wrong with the `generator` of a dimension file, as far as can be told without making
/// it. `data` is the folder with the namespaces.
pub(in crate::game) fn check_generator(generator: &Value, data: &Path) -> Result<(), String> {
    if is_flat(generator) {
        let settings = FlatSettings::parse(&generator["settings"])?;
        let id = &settings.biome;
        let there = custom_dimension::data_file(&data.join("minecraft"), "worldgen/biome", id);
        return there.map(|_| ()).ok_or_else(|| format!("no biome `{id}`"));
    }
    let base = data.parent().ok_or("no folder of generated data")?;
    CustomDimension::parse(generator, base).map(|_| ())
}

fn is_flat(generator: &Value) -> bool {
    let kind = generator["type"].as_str().map(ferrite_datapack::full_id);
    kind.as_deref() == Some("minecraft:flat")
}

impl RustGenerator {
    /// The generator of the dimension a data pack adds.
    pub(super) fn custom_world(&self, dimension: Dimension) -> Option<Arc<dyn ChunkGenerator>> {
        let custom = dimension.custom()?;
        let registry = Arc::clone(&self.registry);
        if is_flat(&custom.generator) {
            let settings = &custom.generator["settings"];
            let left_out = FlatSettings::unsupported(settings);
            if !left_out.is_empty() {
                tracing::warn!(
                    dimension = custom.key,
                    ?left_out,
                    "flat worlds are only layers"
                );
            }
            let settings = FlatSettings::parse(settings);
            return Some(match settings {
                Ok(settings) => Arc::new(FlatGenerator::new(settings, registry, custom.shape)),
                Err(reason) => Arc::new(Broken(reason)),
            });
        }
        let made = Self::for_dimension(
            self.seed,
            registry,
            &self.vanilla_data,
            custom.shape,
            &custom.generator,
            &custom.key,
        );
        Some(match made {
            Ok(inner) => Arc::new(Shaped {
                inner,
                shape: custom.shape,
            }),
            Err(reason) => {
                tracing::error!(dimension = custom.key, %reason, "the dimension has no terrain");
                Arc::new(Broken(reason))
            }
        })
    }
}

/// A generator whose settings turned out wrong. It makes nothing: other terrain in its place would
/// be saved, and stay when the settings are right.
struct Broken(String);

impl ChunkGenerator for Broken {
    fn generate(&self, _: Dimension, _: i32, _: i32) -> anyhow::Result<Generated> {
        anyhow::bail!("{}", self.0)
    }

    fn spawn_height(&self, _: Dimension, _: i32, _: i32) -> anyhow::Result<i32> {
        anyhow::bail!("{}", self.0)
    }

    fn locate_biome(
        &self,
        _: Dimension,
        _: &str,
        _: [i32; 3],
        _: i32,
    ) -> anyhow::Result<Option<(i32, i32, i32)>> {
        anyhow::bail!("{}", self.0)
    }
}

/// A generator of its own for a dimension that has the shape of one of the game's.
struct Shaped {
    inner: RustGenerator,
    shape: Dimension,
}

impl ChunkGenerator for Shaped {
    fn generate(&self, _: Dimension, x: i32, z: i32) -> anyhow::Result<Generated> {
        self.inner.generate(self.shape, x, z)
    }

    fn take_structure_entities(&self, _: Dimension, x: i32, z: i32) -> Vec<Compound> {
        self.inner.take_structure_entities(self.shape, x, z)
    }

    fn spawn_height(&self, _: Dimension, x: i32, z: i32) -> anyhow::Result<i32> {
        self.inner.spawn_height(self.shape, x, z)
    }

    fn spawn_origin(&self, _: Dimension) -> (i32, i32) {
        self.inner.spawn_origin(self.shape)
    }

    fn locate_biome(
        &self,
        _: Dimension,
        target: &str,
        origin: [i32; 3],
        radius: i32,
    ) -> anyhow::Result<Option<(i32, i32, i32)>> {
        self.inner.locate_biome(self.shape, target, origin, radius)
    }

    fn blended_quart(&self, x: i32, y: i32, z: i32) -> (i32, i32, i32) {
        self.inner.blended_quart(x, y, z)
    }

    fn biome_at(&self, _: Dimension, x: i32, y: i32, z: i32) -> anyhow::Result<String> {
        self.inner.biome_at(self.shape, x, y, z)
    }

    fn worldgen_data(&self) -> Option<std::path::PathBuf> {
        self.inner.worldgen_data()
    }

    fn locate_structure(
        &self,
        _: Dimension,
        target: &str,
        x: i32,
        z: i32,
        radius: i32,
    ) -> anyhow::Result<Option<(i32, i32, i32)>> {
        (self.inner).locate_structure(self.shape, target, x, z, radius)
    }

    fn find_structure(
        &self,
        _: Dimension,
        ids: &[String],
        at: [i32; 2],
        radius: i32,
        taken: &dyn Fn(&str, (i32, i32)) -> bool,
    ) -> Option<FoundStructure> {
        (self.inner).find_structure(self.shape, ids, at, radius, taken)
    }

    fn place(&self, _: Dimension, argument: &str) -> anyhow::Result<Placed> {
        self.inner.place(self.shape, argument)
    }

    fn place_tree(
        &self,
        _: Dimension,
        feature: &str,
        pos: [i32; 3],
        context: Option<&TreeContext>,
    ) -> anyhow::Result<Placed> {
        self.inner.place_tree(self.shape, feature, pos, context)
    }

    fn structure_starts(
        &self,
        _: Dimension,
        x: i32,
        z: i32,
    ) -> anyhow::Result<Vec<StructureStart>> {
        self.inner.structure_starts(self.shape, x, z)
    }

    fn structure_pieces(
        &self,
        _: Dimension,
        id: &str,
        x: i32,
        z: i32,
    ) -> anyhow::Result<Vec<[i32; 6]>> {
        self.inner.structure_pieces(self.shape, id, x, z)
    }

    fn structure_at(&self, _: Dimension, id: &str, x: i32, y: i32, z: i32) -> anyhow::Result<bool> {
        self.inner.structure_at(self.shape, id, x, y, z)
    }
}
