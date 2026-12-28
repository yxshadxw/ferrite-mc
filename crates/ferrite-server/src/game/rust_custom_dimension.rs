//! Dimensions as data packs describe them: `dimension/*.json` with a noise generator.
//!
//! The generator itself only knows three shapes of world (height, light, rules). A pack picks one
//! of them through its dimension type, and fills it with its own noise settings and biomes.

use super::*;
use ferrite_worldgen::chunk_gen::DimensionKind;
use serde_json::Value;

/// What data packs make of one dimension.
pub(super) struct CustomDimension {
    /// The noise settings, by id.
    settings: String,
    biomes: Biomes,
}

enum Biomes {
    /// Climate points in the form of the game's own parameter lists.
    Points(Value),
    /// The islands of the End, which have no climate.
    End,
}

/// The file `id` of `kind` below `data`, the folder `data/minecraft`.
pub(super) fn data_file(data: &Path, kind: &str, id: &str) -> Option<Value> {
    let name = ferrite_worldgen::data_name::file_name(id);
    let text = std::fs::read_to_string(data.join(format!("{kind}/{name}.json"))).ok()?;
    serde_json::from_str(&text).ok()
}

/// `minecraft:` in front of ids without a namespace.
fn full(id: &str) -> String {
    ferrite_datapack::full_id(id)
}

impl CustomDimension {
    /// Reads a `generator`. `vanilla_data` is the folder with `data` and `reports`.
    pub(super) fn parse(generator: &Value, vanilla_data: &Path) -> Result<Self, String> {
        let data = vanilla_data.join("data/minecraft");
        let kind = generator["type"].as_str().map(full).unwrap_or_default();
        if kind != "minecraft:noise" {
            return Err(format!("the generator `{kind}` is not supported"));
        }
        let settings = generator["settings"]
            .as_str()
            .map(full)
            .ok_or("`settings` must name a file of noise settings")?;
        if data_file(&data, "worldgen/noise_settings", &settings).is_none() {
            return Err(format!("no noise settings `{settings}`"));
        }
        let source = &generator["biome_source"];
        let kind = source["type"].as_str().map(full).unwrap_or_default();
        let biomes = match kind.as_str() {
            "minecraft:fixed" => {
                let biome = (source["biome"].as_str()).ok_or("`biome` must name a biome")?;
                let anywhere = serde_json::json!([-2.0, 2.0]);
                Biomes::Points(serde_json::json!({ "biomes": [{
                    "biome": full(biome),
                    "parameters": {
                        "temperature": anywhere, "humidity": anywhere, "erosion": anywhere,
                        "continentalness": anywhere, "depth": anywhere, "weirdness": anywhere,
                        "offset": 0.0,
                    },
                }]}))
            }
            "minecraft:the_end" => Biomes::End,
            "minecraft:multi_noise" => match source["preset"].as_str() {
                Some(preset) => Biomes::Points(preset_points(vanilla_data, preset)?),
                None => Biomes::Points(serde_json::json!({ "biomes": source["biomes"] })),
            },
            _ => return Err(format!("the biome source `{kind}` is not supported")),
        };
        let made = Self { settings, biomes };
        let names = made.biome_names();
        if names.is_empty() {
            return Err("the biome source has no biomes".to_owned());
        }
        for name in names {
            if data_file(&data, "worldgen/biome", &name).is_none() {
                return Err(format!("no biome `{name}`"));
            }
        }
        Ok(made)
    }

    /// The game's own dimension with the files of `vanilla_data`.
    pub(super) fn own(dimension: Dimension, vanilla_data: &Path) -> Result<Self, String> {
        let source = match dimension.biome_preset() {
            Some(preset) => {
                serde_json::json!({ "type": "minecraft:multi_noise", "preset": preset })
            }
            None => serde_json::json!({ "type": "minecraft:the_end" }),
        };
        let generator = serde_json::json!({
            "type": "minecraft:noise",
            "settings": dimension.noise_settings(),
            "biome_source": source,
        });
        Self::parse(&generator, vanilla_data)
    }

    /// The biomes there can be, in the order the features of the biomes are sorted by.
    pub(super) fn biome_names(&self) -> Vec<String> {
        match &self.biomes {
            Biomes::Points(list) => {
                let mut names: Vec<String> = Vec::new();
                for point in list["biomes"].as_array().into_iter().flatten() {
                    let Some(name) = point["biome"].as_str().map(full) else {
                        continue;
                    };
                    if !names.contains(&name) {
                        names.push(name);
                    }
                }
                names
            }
            Biomes::End => END_BIOMES.map(str::to_owned).to_vec(),
        }
    }

    /// The generator of the terrain in a world of the shape of `dimension`.
    pub(super) fn generator(
        &self,
        dimension: Dimension,
        seed: u64,
        mut palette: TerrainPalette,
        vanilla_data: &Path,
        biome: &dyn Fn(&str) -> u32,
    ) -> Result<NoiseChunkGenerator, String> {
        use ferrite_worldgen::vanilla_loader::{BiomeConfig, load_dimension_generator};
        let data = vanilla_data.join("data/minecraft");
        let worldgen = data.join("worldgen");
        let settings = data_file(&data, "worldgen/noise_settings", &self.settings)
            .ok_or_else(|| format!("no noise settings `{}`", self.settings))?;
        let state = |field: &str| {
            let name = settings[field].as_str().unwrap_or("minecraft:air");
            crate::game::structure_template::parse_state(name)
                .ok_or_else(|| format!("`{field}` has an unknown block: {name}"))
        };
        let (block, fluid) = (state("default_block")?, state("default_fluid")?);
        let (water, lava) = (palette.water, palette.lava);
        // With aquifers the terrain is filled as in the Overworld, without them as in the Nether:
        // everything open below the sea level is fluid.
        let aquifers = settings["aquifers"].is_object();
        let kind = if aquifers {
            (palette.stone, palette.deepslate) = (block, block);
            palette.water = fluid;
            DimensionKind::Overworld
        } else {
            (palette.netherrack, palette.lava) = (block, fluid);
            DimensionKind::Nether
        };
        let points = match &self.biomes {
            Biomes::Points(list) => BiomeConfig::MultiNoise(
                ferrite_worldgen::vanilla_loader::multi_noise_biomes(list, |name| biome(name)),
            ),
            Biomes::End => BiomeConfig::End(end_biomes(biome)),
        };
        let mut made = load_dimension_generator(
            &worldgen,
            seed,
            &self.settings,
            kind,
            dimension.height(),
            palette,
            points,
        )
        .map_err(|error| error.to_string())?;
        let (low, high) = (
            made.settings.min_y,
            made.settings.min_y + made.settings.gen_height,
        );
        let (floor, top) = (dimension.min_y(), dimension.min_y() + dimension.height());
        if low != floor || high > top {
            return Err(format!(
                "the noise of `{}` reaches from {low} to {high}, and the dimension from {floor} to {top}",
                self.settings
            ));
        }
        made.settings.deep_lava = lava;
        made.settings.carvers = self.carvers(&data);
        let veins: Vec<String> = (made.settings.ore_veins.iter())
            .map(|vein| vein.name.clone())
            .collect();
        made.settings.material = ferrite_worldgen::material::load_for_generator(
            &worldgen,
            &self.settings,
            &made.noises,
            &veins,
            seed,
            made.settings.sea_level,
            biome,
            &|name| ferrite_data::blocks::default_state(name).unwrap_or(0),
            ferrite_worldgen::material::SurfaceStates {
                air: palette.air,
                water,
                lava,
                default_block: block,
            },
        )
        .map(Arc::new);
        if made.settings.material.is_none() {
            return Err(format!(
                "`material_rule` of `{}` is not understood",
                self.settings
            ));
        }
        Ok(made)
    }

    /// The carvers of the biomes. All biomes of a dimension share them here.
    fn carvers(&self, data: &Path) -> Vec<ferrite_worldgen::carver::Carver> {
        let mut names: Vec<String> = Vec::new();
        for biome in self.biome_names() {
            let file = data_file(data, "worldgen/biome", &biome).unwrap_or_default();
            let list = structure_tables::listed(data, "worldgen/carver", &file["carvers"]);
            for name in list.unwrap_or_default() {
                let name = full(&name);
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        let worldgen = data.join("worldgen");
        (names.iter())
            .filter_map(|name| ferrite_worldgen::carver::load_carver(&worldgen, name))
            .collect()
    }
}

/// The climate points of a `multi_noise_biome_source_parameter_list`.
fn preset_points(vanilla_data: &Path, list: &str) -> Result<Value, String> {
    let list = full(list);
    let data = vanilla_data.join("data/minecraft");
    let file = data_file(
        &data,
        "worldgen/multi_noise_biome_source_parameter_list",
        &list,
    )
    .ok_or_else(|| format!("no biome parameter list `{list}`"))?;
    let preset = file["preset"].as_str().map(full).unwrap_or_default();
    let name = preset.strip_prefix("minecraft:").unwrap_or(&preset);
    let report = vanilla_data.join(format!("reports/biome_parameters/minecraft/{name}.json"));
    let text = std::fs::read_to_string(&report).map_err(|_| format!("no preset `{preset}`"))?;
    serde_json::from_str(&text).map_err(|error| error.to_string())
}

/// The biomes of the End, in the order of its biome source.
pub(super) const END_BIOMES: [&str; 5] = [
    "minecraft:the_end",
    "minecraft:end_highlands",
    "minecraft:end_midlands",
    "minecraft:small_end_islands",
    "minecraft:end_barrens",
];

pub(super) fn end_biomes(biome: &dyn Fn(&str) -> u32) -> EndBiomeSource {
    let [the_end, highlands, midlands, islands, barrens] = END_BIOMES.map(biome);
    EndBiomeSource {
        the_end,
        highlands,
        midlands,
        islands,
        barrens,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game_data() -> (std::path::PathBuf, Arc<RuntimeRegistry>) {
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vanilla/26.3/generated");
        let registry = Arc::new(RuntimeRegistry::load(&base).unwrap());
        (base, registry)
    }

    /// What was measured from the game by hand must be what its files say, or data packs would
    /// change more than they hold.
    #[test]
    fn the_files_of_the_game_lead_to_its_own_tables() {
        let (base, _) = game_data();
        let biomes = Dimension::ALL.map(|dimension| {
            let own = CustomDimension::own(dimension, &base).unwrap();
            own.biome_names()
        });
        let read = structure_tables::Tables::read(&base.join("data/minecraft"), &biomes);
        let game = structure_tables::Tables::game();
        let ids = |specs: &[StructureSpec]| -> Vec<&str> { specs.iter().map(|s| s.id).collect() };
        assert_eq!(ids(read.specs), ids(game.specs));
        for (read, game) in read.specs.iter().zip(game.specs) {
            assert_eq!(read.tags, game.tags, "{}", game.id);
            if !["minecraft:stronghold", "minecraft:end_city"].contains(&game.id) {
                assert_eq!(read, game);
            }
        }
        for spec in game.specs {
            assert_eq!(
                read.adaptation(spec.id),
                game.adaptation(spec.id),
                "{}",
                spec.id
            );
        }
        let sorted = |sets: &[placement::Set]| {
            let mut sets = sets.to_vec();
            sets.sort_by_key(|set| set.id);
            for set in &mut sets {
                let mut members = set.members.to_vec();
                members.sort_by_key(|member| member.id);
                set.members = Vec::leak(members);
            }
            sets
        };
        assert_eq!(sorted(read.sets), sorted(game.sets));
    }

    /// A pack that changes one thing goes through the general code for everything else, which has
    /// to make the same blocks.
    #[test]
    fn the_own_dimensions_of_the_game_stay_the_same_through_custom_settings() {
        let (base, registry) = game_data();
        let check = |dimension: Dimension| {
            let at = dimension.index();
            let seed = 777 + at as u64;
            let own = CustomDimension::own(dimension, &base).unwrap();
            let mut custom = [None, None, None];
            custom[at] = Some(own);
            let custom =
                RustGenerator::build(seed, Arc::clone(&registry), &base, custom, Some("test"));
            let game = RustGenerator::with_vanilla_data(seed, Arc::clone(&registry), &base);
            for (x, z) in [(0, 0), (70, -40)] {
                let made = custom.generate(dimension, x, z).unwrap().chunk;
                let want = game.generate(dimension, x, z).unwrap().chunk;
                let differ = (made.sections().iter().zip(want.sections()).enumerate())
                    .filter(|(_, (a, b))| a.encode_network() != b.encode_network())
                    .map(|(section, _)| section)
                    .collect::<Vec<_>>();
                assert!(differ.is_empty(), "{dimension:?} {x} {z}: {differ:?}");
            }
        };
        std::thread::scope(|scope| {
            for dimension in Dimension::ALL {
                scope.spawn({
                    let check = &check;
                    move || check(dimension)
                });
            }
        });
    }
}
