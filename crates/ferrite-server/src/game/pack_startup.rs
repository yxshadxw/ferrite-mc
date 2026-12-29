//! What data packs change that is read once, when the server starts: registries such as
//! enchantments, damage types and biomes, and world generation.
//!
//! As in the game, `/reload` leaves these alone. [`apply`] runs before anything reads the
//! generated data. It puts the enabled packs on top of a copy of it (see
//! [`ferrite_datapack::stage`]), points every reader at the copy, and tells the network layer
//! which entries clients cannot know.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ferrite_nbt::{Compound, List, Tag};
use serde_json::Value;

/// The registries read at startup (`RegistryDataLoader.WORLD_REGISTRIES` and `dimension`), with
/// the fields their files cannot do without.
const KINDS: &[(&str, &[&str])] = &[
    ("banner_pattern", &["asset_id", "translation_key"]),
    ("block_transformer", &[]),
    ("cat_sound_variant", &["adult_sounds", "baby_sounds"]),
    (
        "cat_variant",
        &["asset_id", "baby_asset_id", "spawn_conditions"],
    ),
    ("chat_type", &["chat", "narration"]),
    ("chicken_sound_variant", &["adult_sounds", "baby_sounds"]),
    (
        "chicken_variant",
        &["asset_id", "baby_asset_id", "spawn_conditions"],
    ),
    (
        "cow_sound_variant",
        &["ambient_sound", "death_sound", "hurt_sound", "step_sound"],
    ),
    (
        "cow_variant",
        &["asset_id", "baby_asset_id", "spawn_conditions"],
    ),
    ("damage_type", &["exhaustion", "message_id", "scaling"]),
    ("decorated_pot_pattern", &["asset_id"]),
    ("dialog", &["title", "type"]),
    ("dimension", &["generator", "type"]),
    (
        "dimension_type",
        &[
            "ambient_light",
            "coordinate_scale",
            "has_ceiling",
            "has_ender_dragon_fight",
            "has_skylight",
            "height",
            "infiniburn",
            "logical_height",
            "min_y",
            "monster_spawn_block_light_limit",
            "monster_spawn_light_level",
        ],
    ),
    (
        "enchantment",
        &[
            "anvil_cost",
            "description",
            "max_cost",
            "max_level",
            "min_cost",
            "slots",
            "supported_items",
            "weight",
        ],
    ),
    ("enchantment_provider", &["type"]),
    ("frog_variant", &["asset_id", "spawn_conditions"]),
    (
        "instrument",
        &["description", "range", "sound_event", "use_duration"],
    ),
    (
        "jukebox_song",
        &[
            "comparator_output",
            "description",
            "length_in_seconds",
            "sound_event",
        ],
    ),
    ("painting_variant", &["asset_id", "height", "width"]),
    ("pig_sound_variant", &["adult_sounds", "baby_sounds"]),
    (
        "pig_variant",
        &["asset_id", "baby_asset_id", "spawn_conditions"],
    ),
    (
        "sulfur_cube_archetype",
        &[
            "attribute_modifiers",
            "items",
            "knockback_modifiers",
            "sound_settings",
        ],
    ),
    ("test_environment", &["definitions", "type"]),
    (
        "test_instance",
        &["environment", "function", "max_ticks", "structure", "type"],
    ),
    ("timeline", &["clock"]),
    ("trade_set", &["amount", "trades"]),
    ("trial_spawner", &[]),
    ("trim_material", &["description", "palette_id"]),
    ("trim_pattern", &["asset_id", "description"]),
    ("villager_trade", &["gives", "wants"]),
    ("wolf_sound_variant", &["adult_sounds", "baby_sounds"]),
    (
        "wolf_variant",
        &["assets", "baby_assets", "spawn_conditions"],
    ),
    (
        "worldgen/biome",
        &[
            "carvers",
            "downfall",
            "effects",
            "features",
            "has_precipitation",
            "temperature",
        ],
    ),
    ("worldgen/block_state_provider", &["type"]),
    ("worldgen/carver", &["probability", "type", "y"]),
    ("worldgen/density_function", &[]),
    ("worldgen/feature", &["type"]),
    (
        "worldgen/flat_level_generator_preset",
        &["display", "settings"],
    ),
    ("worldgen/material_condition", &["type"]),
    ("worldgen/material_rule", &["type"]),
    (
        "worldgen/multi_noise_biome_source_parameter_list",
        &["preset"],
    ),
    ("worldgen/noise", &["base_octave"]),
    (
        "worldgen/noise_settings",
        &[
            "default_block",
            "default_fluid",
            "disable_mob_generation",
            "legacy_random_source",
            "material_rule",
            "noise",
            "noise_router",
            "sea_level",
            "spawn_target",
        ],
    ),
    ("worldgen/placed_feature", &["feature", "placement"]),
    ("worldgen/processor_list", &["processors"]),
    (
        "worldgen/structure",
        &["biomes", "spawn_overrides", "step", "type"],
    ),
    ("worldgen/structure_set", &["placement", "structures"]),
    ("worldgen/template_pool", &["elements", "fallback"]),
    ("worldgen/world_preset", &["dimensions"]),
    ("zombie_nautilus_variant", &["asset_id", "spawn_conditions"]),
];

/// Numbers a field must lie between, where a client would refuse the entry otherwise.
const RANGES: &[(&str, &str, f64, f64)] = &[
    ("damage_type", "exhaustion", f64::MIN, f64::MAX),
    ("enchantment", "anvil_cost", 0.0, i32::MAX as f64),
    ("enchantment", "max_level", 1.0, 255.0),
    ("enchantment", "weight", 1.0, 1024.0),
    ("instrument", "range", f64::MIN_POSITIVE, f64::MAX),
    ("instrument", "use_duration", f64::MIN_POSITIVE, f64::MAX),
    ("jukebox_song", "comparator_output", 0.0, 15.0),
    (
        "jukebox_song",
        "length_in_seconds",
        f64::MIN_POSITIVE,
        f64::MAX,
    ),
    ("painting_variant", "height", 1.0, 16.0),
    ("painting_variant", "width", 1.0, 16.0),
    ("dimension_type", "ambient_light", f64::MIN, f64::MAX),
    ("dimension_type", "coordinate_scale", 1e-5, 3e7),
    ("dimension_type", "height", 16.0, 4064.0),
    ("dimension_type", "logical_height", 0.0, 4064.0),
    ("dimension_type", "min_y", -2032.0, 2031.0),
    ("worldgen/biome", "downfall", f64::MIN, f64::MAX),
    ("worldgen/biome", "temperature", f64::MIN, f64::MAX),
];

/// What is wrong with a file of a registry, if anything can be told.
fn check(kind: &str, file: &Value) -> Result<(), String> {
    if kind.starts_with("tags/") {
        return Ok(());
    }
    let needs = KINDS.iter().find(|(name, _)| *name == kind);
    let needs = needs.map_or(&[][..], |(_, needs)| needs);
    for field in needs {
        if file.get(field).is_none_or(Value::is_null) {
            return Err(format!("no `{field}`"));
        }
    }
    for (_, field, low, high) in RANGES.iter().filter(|range| range.0 == kind) {
        let number = file[field]
            .as_f64()
            .ok_or_else(|| format!("`{field}` must be a number"))?;
        if !(*low..=*high).contains(&number) {
            return Err(format!("`{field}` is out of range: {number}"));
        }
    }
    match kind {
        "damage_type" => one_of(
            file,
            "scaling",
            &["never", "always", "when_caused_by_living_non_player"],
        ),
        "dimension_type" => {
            let [min, height, logical] =
                ["min_y", "height", "logical_height"].map(|name| file[name].as_i64().unwrap_or(1));
            if min % 16 != 0 || height % 16 != 0 {
                Err("`min_y` and `height` must be multiples of 16".into())
            } else if logical > height || min + height > 2032 {
                Err("the height does not fit".into())
            } else {
                Ok(())
            }
        }
        "worldgen/biome" => {
            let named = |list: &Value| match list {
                Value::Array(all) => all.iter().all(Value::is_string),
                other => other.is_string(),
            };
            let steps = file["features"].as_array();
            if !steps.is_some_and(|steps| steps.iter().all(named)) || !named(&file["carvers"]) {
                Err("features and carvers must be named, not written out in the biome".into())
            } else {
                Ok(())
            }
        }
        _ => Ok(()),
    }
}

fn one_of(file: &Value, field: &str, all: &[&str]) -> Result<(), String> {
    match file[field].as_str() {
        Some(value) if all.contains(&value) => Ok(()),
        _ => Err(format!("`{field}` must be one of {}", all.join(", "))),
    }
}

/// The file as clients read it. Biomes leave out what only the server uses.
fn network(kind: &str, file: &Value) -> Tag {
    let mut file = file.clone();
    if let (Some(biome), "worldgen/biome") = (file.as_object_mut(), kind) {
        biome.retain(|field, _| !["carvers", "features"].contains(&field.as_str()));
    }
    nbt(&file)
}

/// `JsonOps` to `NbtOps`. In a list of several kinds, each one is wrapped the way the game does.
pub(super) fn nbt(value: &Value) -> Tag {
    match value {
        // NBT has no null; the game writes the end tag, which cannot be in a compound.
        Value::Null => Tag::Compound(Compound::new()),
        Value::Bool(flag) => Tag::Byte(i8::from(*flag)),
        Value::Number(number) => match number.as_i64() {
            Some(int) => i32::try_from(int).map_or(Tag::Long(int), Tag::Int),
            None => Tag::Double(number.as_f64().unwrap_or_default()),
        },
        Value::String(text) => Tag::String(text.clone()),
        Value::Object(map) => {
            let mut out = Compound::new();
            for (key, value) in map.iter().filter(|(_, value)| !value.is_null()) {
                out.insert(key.clone(), nbt(value));
            }
            Tag::Compound(out)
        }
        Value::Array(values) => Tag::List(list(values.iter().map(nbt).collect())),
    }
}

fn list(tags: Vec<Tag>) -> List {
    let Some(first) = tags.first() else {
        return List::End;
    };
    let id = first.id();
    macro_rules! all {
        ($kind:ident) => {
            List::$kind(
                (tags.into_iter())
                    .filter_map(|tag| match tag {
                        Tag::$kind(value) => Some(value),
                        _ => None,
                    })
                    .collect(),
            )
        };
    }
    if tags.iter().all(|tag| tag.id() == id) {
        match first {
            Tag::Byte(_) => return all!(Byte),
            Tag::Int(_) => return all!(Int),
            Tag::Long(_) => return all!(Long),
            Tag::Double(_) => return all!(Double),
            Tag::String(_) => return all!(String),
            Tag::List(_) => return all!(List),
            Tag::Compound(_) => return all!(Compound),
            _ => {}
        }
    }
    let wrap = |tag| match tag {
        Tag::Compound(compound) => compound,
        other => {
            let mut out = Compound::new();
            out.insert(String::new(), other);
            out
        }
    };
    List::Compound(tags.into_iter().map(wrap).collect())
}

/// The entries clients are sent of each registry that packs changed.
fn synchronized(
    staged: &ferrite_datapack::Staged,
) -> BTreeMap<String, ferrite_net::registry::PackRegistry> {
    (ferrite_net::registry::synchronized().iter())
        .filter_map(|kind| {
            let changed = staged.changed.get(*kind)?;
            let entries = (staged.ids.get(*kind)?.iter())
                .map(|id| (id.clone(), changed.get(id).map(|file| network(kind, file))))
                .collect();
            Some(((*kind).to_owned(), entries))
        })
        .collect()
}

/// Reads the enabled data packs of `world` and makes the server start from the data they leave.
/// Files that cannot be used are logged and left out. The folder to read is returned.
pub fn apply(world: Option<&Path>, generated: &Path) -> std::io::Result<PathBuf> {
    let Some(world) = world else {
        return Ok(generated.to_path_buf());
    };
    let disabled = super::functions::read_disabled(world);
    let (packs, _) = super::functions::open_packs(Some(world), &disabled);
    let (staged, failures) = prepare(&packs, generated, &world.join(".ferrite-data"))?;
    for failure in failures {
        tracing::error!(%failure, "a data pack file cannot be used");
    }
    let Some(staged) = staged else {
        return Ok(generated.to_path_buf());
    };
    let entries: usize = staged.changed.values().map(BTreeMap::len).sum();
    tracing::info!(entries, "data packs change registries or world generation");
    ferrite_net::registry::install_pack_registries(synchronized(&staged));
    let list = |kind: &str| match staged.ids.get(kind) {
        Some(ids) => ids.clone(),
        None => (ferrite_data::registries::built_in(kind)
            .into_iter()
            .flatten())
        .map(|id| (*id).to_owned())
        .collect(),
    };
    let (dimensions, failures) = super::dimension::custom::read(
        &staged.generated.join("data"),
        &list("dimension"),
        &list("dimension_type"),
    );
    for failure in failures {
        tracing::error!(%failure, "a data pack file cannot be used");
    }
    if !dimensions.is_empty() {
        let keys: Vec<&str> = dimensions
            .iter()
            .map(|custom| custom.key.as_str())
            .collect();
        tracing::info!(?keys, "data packs add dimensions");
    }
    super::dimension::custom::install(dimensions);
    let registries = (staged.ids.into_iter())
        .filter(|(kind, _)| !kind.starts_with("tags/"))
        .collect();
    ferrite_data::registries::install(registries);
    ferrite_protocol::stage_generated_dir(staged.generated.clone());
    Ok(staged.generated)
}

type Prepared = (Option<ferrite_datapack::Staged>, Vec<String>);

fn prepare(
    packs: &[Arc<ferrite_datapack::Pack>],
    generated: &Path,
    target: &Path,
) -> std::io::Result<Prepared> {
    let tags: Vec<String> = KINDS
        .iter()
        .map(|(kind, _)| format!("tags/{kind}"))
        .collect();
    // The generator looks blocks up in tags of its own.
    let kinds: Vec<&str> = (KINDS.iter().map(|(kind, _)| *kind))
        .chain(tags.iter().map(String::as_str))
        .chain(["tags/block"])
        .collect();
    ferrite_datapack::stage(generated, packs, &kinds, &check, target)
}

/// Every file of a registry as the server started with it: `(id, json)`, in the order of the
/// registry.
pub(super) fn files(kind: &str) -> Vec<(String, Value)> {
    use ferrite_datapack::Source;
    let data = ferrite_protocol::vanilla_generated_dir(Some(Path::new(env!("CARGO_MANIFEST_DIR"))))
        .join("data");
    let mut files: BTreeMap<String, Arc<Value>> = ferrite_datapack::Folder(data)
        .entries(kind)
        .into_iter()
        .collect();
    let order = ferrite_data::registries::data_entries(kind).unwrap_or_default();
    let mut out: Vec<(String, Value)> = (order.iter())
        .filter_map(|id| Some(((*id).to_owned(), files.remove(*id)?)))
        .map(|(id, file)| (id, Arc::unwrap_or_clone(file)))
        .collect();
    out.extend(
        files
            .into_iter()
            .map(|(id, file)| (id, Arc::unwrap_or_clone(file))),
    );
    out
}

/// The members of the tag `reference` (`#id`) as the server started, or the one entry it names.
pub(super) fn members(registry: &str, reference: &str) -> Vec<String> {
    let Some(tag) = reference.strip_prefix('#') else {
        return vec![ferrite_datapack::full_id(reference)];
    };
    let id = ferrite_datapack::full_id(tag);
    let (namespace, name) = id.split_once(':').unwrap_or_default();
    let path = ferrite_protocol::vanilla_generated_dir(Some(Path::new(env!("CARGO_MANIFEST_DIR"))))
        .join("data")
        .join(namespace)
        .join("tags")
        .join(registry)
        .join(format!("{name}.json"));
    let file: Option<Value> = std::fs::read(path)
        .ok()
        .and_then(|text| serde_json::from_slice(&text).ok());
    (file.iter())
        .flat_map(|file| file["values"].as_array().into_iter().flatten())
        .filter_map(|value| value.as_str().or_else(|| value["id"].as_str()))
        .filter(|value| *value != reference)
        .flat_map(|value| members(registry, value))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrite_datapack::{Folder, Pack, Source};

    fn generated() -> PathBuf {
        ferrite_protocol::original_generated_dir(Some(Path::new(env!("CARGO_MANIFEST_DIR"))))
    }

    fn pack(files: &[(&str, &str)]) -> (tempfile::TempDir, [Arc<Pack>; 1]) {
        let root = tempfile::tempdir().unwrap();
        for (file, text) in files {
            let path = root.path().join("pack/data").join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let pack = Arc::new(Pack::open(&root.path().join("pack")).unwrap());
        (root, [pack])
    }

    #[test]
    fn every_file_of_the_game_passes_the_checks() {
        let data = Folder(generated().join("data"));
        for (kind, _) in KINDS {
            for (id, file) in data.entries(kind) {
                assert_eq!(check(kind, &file), Ok(()), "{kind} {id}");
            }
        }
    }

    const PAINTING: &str = r#"{"asset_id":"test:big","width":5,"height":3}"#;
    const DAMAGE: &str = r#"{"message_id":"zap","scaling":"never","exhaustion":0.5}"#;

    #[test]
    fn packs_add_change_and_break_registry_entries() {
        let generated = generated();
        if !generated.join("data/minecraft/painting_variant").is_dir() {
            return;
        }
        let (root, packs) = pack(&[
            ("test/painting_variant/big.json", PAINTING),
            ("minecraft/painting_variant/alban.json", PAINTING),
            (
                "test/painting_variant/huge.json",
                r#"{"asset_id":"test:huge","width":17,"height":3}"#,
            ),
            ("test/damage_type/zap.json", DAMAGE),
            (
                "test/damage_type/odd.json",
                r#"{"message_id":"zap","scaling":"sometimes","exhaustion":0}"#,
            ),
            ("test/enchantment/none.json", "{}"),
            (
                "minecraft/tags/painting_variant/placeable.json",
                r#"{"values":["test:big"]}"#,
            ),
        ]);
        let target = root.path().join("staged");
        let (staged, mut failures) = prepare(&packs, &generated, &target).unwrap();
        failures.sort();
        assert_eq!(
            failures,
            [
                "damage_type test:odd: `scaling` must be one of never, always, when_caused_by_living_non_player",
                "enchantment test:none: no `anvil_cost`",
                "painting_variant test:huge: `width` is out of range: 17",
            ]
        );
        let staged = staged.unwrap();
        let sent = synchronized(&staged);
        let kinds: Vec<&String> = sent.keys().collect();
        assert_eq!(kinds, ["damage_type", "enchantment", "painting_variant"]);

        // The game's own entries keep their numbers, and only what clients cannot know has data.
        let own = ferrite_data::registries::built_in("painting_variant").unwrap();
        let paintings = &sent["painting_variant"];
        let ids: Vec<&str> = paintings.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids[..own.len()], *own);
        assert_eq!(ids[own.len()..], ["test:big"]);
        let with_data: Vec<&str> = (paintings.iter())
            .filter(|(_, data)| data.is_some())
            .map(|(id, _)| id.as_str())
            .collect();
        assert_eq!(with_data, ["minecraft:alban", "test:big"]);
        assert_eq!(
            paintings.last().unwrap().1,
            Some(nbt(&serde_json::from_str(PAINTING).unwrap()))
        );

        // Tags add up in the folder that is read.
        let tag = target.join("data/minecraft/tags/painting_variant/placeable.json");
        let tag: Value = serde_json::from_slice(&std::fs::read(tag).unwrap()).unwrap();
        let tag = tag["values"].as_array().unwrap();
        assert!(tag.len() > 1 && tag.contains(&"test:big".into()));
    }

    #[test]
    fn lists_of_several_kinds_are_wrapped() {
        let value = serde_json::json!(["a", {"text": "b"}, 1.5]);
        let Tag::List(List::Compound(all)) = nbt(&value) else {
            panic!("a list of compounds");
        };
        assert_eq!(all[0].get(""), Some(&Tag::String("a".into())));
        assert_eq!(all[1].get("text"), Some(&Tag::String("b".into())));
        assert_eq!(all[2].get(""), Some(&Tag::Double(1.5)));
        assert_eq!(
            nbt(&serde_json::json!([1, 2])),
            Tag::List(List::Int(vec![1, 2]))
        );
    }

    #[test]
    fn tag_members_are_followed_through_tags() {
        if generated().join("data").is_dir() {
            let curses = members("enchantment", "#minecraft:curse");
            assert!(curses.contains(&"minecraft:binding_curse".to_owned()));
            let trades = members("enchantment", "#minecraft:on_random_loot");
            assert!(trades.len() > curses.len());
        }
        assert_eq!(members("enchantment", "sharpness"), ["minecraft:sharpness"]);
    }
}
