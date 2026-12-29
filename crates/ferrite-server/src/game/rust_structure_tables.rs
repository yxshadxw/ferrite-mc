//! Which structures there are and where they are placed: the game's own tables, or what data packs
//! make of them.

use super::custom_dimension::data_file;
use super::placement::{Member, Method, Set};
use super::*;
use ferrite_worldgen::beardifier::TerrainAdjustment;
use serde_json::Value;

/// The structures of one generator.
pub(super) struct Tables {
    pub specs: &'static [StructureSpec],
    pub sets: &'static [Set],
    pub fortress: Option<&'static StructureSpec>,
    /// Terrain adaptation by structure, where data packs decide about it.
    adaptations: Option<FxMap<&'static str, TerrainAdjustment>>,
    /// The biomes of structures that name them without a tag, as tags of the generator's own.
    pub biomes: Vec<(String, Vec<String>)>,
}

impl Tables {
    /// The structures of the game.
    pub(super) fn game() -> Self {
        Self::of(STRUCTURE_SPECS, placement::SETS)
    }

    fn of(specs: &'static [StructureSpec], sets: &'static [Set]) -> Self {
        Self {
            specs,
            sets,
            fortress: specs.iter().find(|spec| spec.id == "minecraft:fortress"),
            adaptations: None,
            biomes: Vec::new(),
        }
    }

    /// The set that contains the structure `id` (the `minecraft:` namespace is optional).
    pub(super) fn set_of(&self, id: &str) -> Option<&'static Set> {
        let id = id.strip_prefix("minecraft:").unwrap_or(id);
        (self.sets.iter()).find(|set| set.members.iter().any(|member| member.id == id))
    }

    pub(super) fn adaptation(&self, id: &str) -> TerrainAdjustment {
        match &self.adaptations {
            Some(known) => known.get(id).copied().unwrap_or(TerrainAdjustment::None),
            None => terrain_adaptation(id),
        }
    }

    /// The structures in the files below `data` (`data/minecraft`). `biomes` has the biomes of the
    /// three shapes of dimension; a structure exists where one of its biomes does.
    pub(super) fn read(data: &Path, biomes: &[Vec<String>; 3]) -> Self {
        let mut sets = Vec::new();
        let mut specs: Vec<StructureSpec> = Vec::new();
        let mut adaptations = FxMap::default();
        let mut own_tags = Vec::new();
        let tags = Names::load(&data.join("tags/worldgen/structure"));
        let biome_tags = Names::load(&data.join("tags/worldgen/biome"));
        for (set_id, _) in files_in(&data.join("worldgen/structure_set")) {
            let Some(set) = data_file(data, "worldgen/structure_set", &set_id) else {
                continue;
            };
            let placement = &set["placement"];
            let kind = ferrite_datapack::full_id(placement["type"].as_str().unwrap_or_default());
            let rings = kind == "minecraft:concentric_rings";
            if rings && set_id != "minecraft:strongholds" {
                tracing::warn!(%set_id, "structures in rings other than strongholds are left out");
                continue;
            }
            let number = |field: &str| placement[field].as_i64().unwrap_or(0) as i32;
            let (spacing, separation) = (number("spacing"), number("separation"));
            if !rings && (kind != "minecraft:random_spread" || spacing <= separation) {
                tracing::warn!(%set_id, "the placement of a structure set is not usable");
                continue;
            }
            let mut members = Vec::new();
            // Structures the game places in a way of its own, outside the sets.
            let mut apart = rings;
            for entry in set["structures"].as_array().into_iter().flatten() {
                let Some(id) = entry["structure"].as_str().map(ferrite_datapack::full_id) else {
                    continue;
                };
                let Some(file) = data_file(data, "worldgen/structure", &id) else {
                    tracing::warn!(%set_id, %id, "a structure set names a structure that is not there");
                    continue;
                };
                let known = STRUCTURE_SPECS.iter().find(|spec| spec.id == id);
                let jigsaw = file["type"].as_str().map(ferrite_datapack::full_id)
                    == Some("minecraft:jigsaw".to_owned());
                if known.is_none() && !(jigsaw && assembly::is_understood(&file)) {
                    tracing::warn!(%id, "a structure of this type or form is not supported");
                    continue;
                }
                let id: &'static str = known.map_or_else(|| leak(id.clone()), |spec| spec.id);
                let short = id.strip_prefix("minecraft:").unwrap_or(id);
                apart |= known.is_some()
                    && !(placement::SETS.iter())
                        .any(|set| set.members.iter().any(|member| member.id == short));
                let (tag, names) = match &file["biomes"] {
                    Value::String(tag) if tag.starts_with('#') => {
                        let tag = ferrite_datapack::full_id(&tag[1..]);
                        let names = biome_tags.members(&tag);
                        (tag, names)
                    }
                    Value::String(one) => (id.to_owned(), vec![ferrite_datapack::full_id(one)]),
                    Value::Array(all) => {
                        let all = all.iter().filter_map(Value::as_str);
                        (id.to_owned(), all.map(ferrite_datapack::full_id).collect())
                    }
                    _ => (id.to_owned(), Vec::new()),
                };
                if tag == id {
                    own_tags.push((tag.clone(), names.clone()));
                }
                members.push(Member {
                    id: short,
                    weight: entry["weight"].as_i64().unwrap_or(1) as i32,
                    biomes: leak(tag),
                });
                adaptations.insert(id, adaptation(&file));
                for dimension in Dimension::ALL {
                    let here = (biomes[dimension.index()].iter()).any(|name| names.contains(name));
                    // What is not a jigsaw structure is built for the dimension it is from.
                    if !here || known.is_some_and(|spec| !jigsaw && spec.dimension != dimension) {
                        continue;
                    }
                    let mut spec = known.copied().unwrap_or(StructureSpec {
                        id,
                        dimension,
                        spacing,
                        separation,
                        salt: 0,
                        half_xz: 24,
                        y_min: dimension.min_y(),
                        y_max: dimension.min_y() + dimension.height(),
                        tags: &[],
                    });
                    spec.dimension = dimension;
                    if !rings {
                        (spec.spacing, spec.separation) = (spacing, separation);
                        spec.salt = number("salt") as u64;
                    }
                    let within = tags.containing(id).into_iter().map(leak);
                    spec.tags = Vec::leak(within.collect());
                    specs.push(spec);
                }
            }
            if apart || members.is_empty() {
                continue;
            }
            let text = |field: &str| placement[field].as_str().map(short_id);
            let exclusion = &placement["exclusion_zone"];
            sets.push(Set {
                id: leak(short_id(&set_id)),
                spacing,
                separation,
                salt: number("salt"),
                triangular: text("spread_type").as_deref() == Some("triangular"),
                frequency: placement["frequency"].as_f64().unwrap_or(1.0) as f32,
                method: match text("frequency_reduction_method").as_deref() {
                    Some("legacy_type_1") => Method::Legacy1,
                    Some("legacy_type_2") => Method::Legacy2,
                    Some("legacy_type_3") => Method::Legacy3,
                    _ => Method::Default,
                },
                exclusion: exclusion["other_set"].as_str().map(|other| {
                    let range = exclusion["chunk_count"].as_i64().unwrap_or(0) as i32;
                    (leak(short_id(other)), range)
                }),
                members: Vec::leak(members),
            });
        }
        // The game's own structures first and in their order.
        let place = |id: &str| (STRUCTURE_SPECS.iter()).position(|spec| spec.id == id);
        specs.sort_by_key(|spec| (place(spec.id).unwrap_or(usize::MAX), spec.dimension));
        Self {
            adaptations: Some(adaptations),
            biomes: own_tags,
            ..Self::of(Vec::leak(specs), Vec::leak(sets))
        }
    }
}

/// The tables live as long as the generators, which is as long as the server.
fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

/// The id without the namespace of the game.
fn short_id(id: &str) -> String {
    id.strip_prefix("minecraft:").unwrap_or(id).to_owned()
}

fn adaptation(structure: &Value) -> TerrainAdjustment {
    match structure["terrain_adaptation"].as_str() {
        Some("beard_thin") => TerrainAdjustment::BeardThin,
        Some("beard_box") => TerrainAdjustment::BeardBox,
        Some("bury") => TerrainAdjustment::Bury,
        Some("encapsulate") => TerrainAdjustment::Encapsulate,
        _ => TerrainAdjustment::None,
    }
}

/// The ids and paths of the files in `dir`, a folder of the generator's data.
fn files_in(dir: &Path) -> Vec<(String, std::path::PathBuf)> {
    fn visit(root: &Path, dir: &Path, out: &mut Vec<(String, std::path::PathBuf)>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                visit(root, &path, out);
            } else if path.extension().is_some_and(|end| end == "json")
                && let Ok(name) = path.strip_prefix(root)
            {
                let name = name.with_extension("").to_string_lossy().replace('\\', "/");
                out.push((ferrite_worldgen::data_name::id_of(&name), path));
            }
        }
    }
    let mut out = Vec::new();
    visit(dir, dir, &mut out);
    out.sort();
    out
}

/// Tags with the names in them.
pub(super) struct Names(HashMap<String, Vec<String>>);

impl Names {
    pub(super) fn load(dir: &Path) -> Self {
        let read = |path: &Path| -> Option<Vec<String>> {
            let file: Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
            let entries = file["values"].as_array()?.iter();
            Some(
                entries
                    .filter_map(|entry| entry.as_str().or_else(|| entry["id"].as_str()))
                    .map(|entry| match entry.strip_prefix('#') {
                        Some(tag) => format!("#{}", ferrite_datapack::full_id(tag)),
                        None => ferrite_datapack::full_id(entry),
                    })
                    .collect(),
            )
        };
        let files = files_in(dir).into_iter();
        Self(
            files
                .filter_map(|(id, path)| Some((id, read(&path)?)))
                .collect(),
        )
    }

    /// Everything in `tag`, also through other tags.
    pub(super) fn members(&self, tag: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut open = vec![tag.to_owned()];
        while let Some(tag) = open.pop() {
            if !seen.insert(tag.clone()) {
                continue;
            }
            for entry in self.0.get(&tag).into_iter().flatten() {
                match entry.strip_prefix('#') {
                    Some(inner) => open.push(inner.to_owned()),
                    None => out.push(entry.clone()),
                }
            }
        }
        out
    }

    /// The tags `id` is in, sorted.
    fn containing(&self, id: &str) -> Vec<String> {
        let mut tags: Vec<String> = (self.0.keys())
            .filter(|tag| self.members(tag).iter().any(|name| name == id))
            .cloned()
            .collect();
        tags.sort();
        tags
    }
}

/// The names a list in a file of the registry `kind` stands for: one name, a tag, or an array of
/// names. `None` where an entry is written out in place.
pub(super) fn listed(data: &Path, kind: &str, list: &Value) -> Option<Vec<String>> {
    match list {
        Value::String(tag) if tag.starts_with('#') => {
            let tag = ferrite_datapack::full_id(&tag[1..]);
            Some(Names::load(&data.join(format!("tags/{kind}"))).members(&tag))
        }
        Value::String(one) => Some(vec![one.clone()]),
        Value::Array(all) => all.iter().map(|name| Some(name.as_str()?.into())).collect(),
        _ => None,
    }
}
