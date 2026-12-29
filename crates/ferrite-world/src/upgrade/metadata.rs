use super::{
    fixes::{Issues, rename, text},
    *,
};
use ferrite_nbt::List;
use std::path::PathBuf;

pub(super) const OVERWORLD: &str = "dimensions/minecraft/overworld";
const END: &str = "dimensions/minecraft/the_end";
const NETHER: &str = "dimensions/minecraft/the_nether";

pub(super) fn known_saved_data(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let Some(dir) = path.parent() else {
        return false;
    };
    if dir == Path::new("data/minecraft/maps") {
        return name == "last_id.dat"
            || name
                .strip_suffix(".dat")
                .is_some_and(|s| s.parse::<i32>().is_ok());
    }
    if dir == Path::new("data/minecraft") {
        return matches!(
            name,
            "world_gen_settings.dat"
                | "scoreboard.dat"
                | "game_rules.dat"
                | "world_clocks.dat"
                | "custom_boss_events.dat"
                | "random_sequences.dat"
                | "scheduled_events.dat"
                | "stopwatches.dat"
                | "wandering_trader.dat"
                | "weather.dat"
        );
    }
    dir.starts_with("dimensions")
        && dir.ends_with("data/minecraft")
        && matches!(
            name,
            "raids.dat" | "world_border.dat" | "chunk_tickets.dat" | "ender_dragon_fight.dat"
        )
}

pub(super) fn destination(path: &Path) -> PathBuf {
    if path.starts_with("playerdata") && path.extension().is_some_and(|ext| ext == "json") {
        return path.into();
    }
    if path == Path::new("resources.zip") {
        return "resourcepacks/resources.zip".into();
    }
    if let Ok(rest) = path.strip_prefix("generated") {
        let mut parts = rest.components();
        if let Some(namespace) = parts.next()
            && let Ok(file) = parts.as_path().strip_prefix("structures")
        {
            return Path::new("generated")
                .join(namespace)
                .join("structure")
                .join(file);
        }
    }
    for (old, new) in [
        ("playerdata", "players/data"),
        ("stats", "players/stats"),
        ("advancements", "players/advancements"),
    ] {
        if let Ok(rest) = path.strip_prefix(old) {
            return Path::new(new).join(rest);
        }
    }
    let (base, rest) = if let Ok(rest) = path.strip_prefix("DIM-1") {
        (NETHER, rest)
    } else if let Ok(rest) = path.strip_prefix("DIM1") {
        (END, rest)
    } else {
        (OVERWORLD, path)
    };
    if ["region", "entities", "poi"]
        .iter()
        .any(|dir| rest.starts_with(dir))
    {
        return Path::new(base).join(rest);
    }
    if let Ok(data) = rest.strip_prefix("data")
        && data.components().count() == 1
        && let Some(name) = data.to_str()
    {
        let dim = Path::new(base).join("data/minecraft");
        let global = Path::new("data/minecraft");
        return match name {
            "raids.dat" | "raids_nether.dat" | "raids_end.dat" => dim.join("raids.dat"),
            "world_border.dat" => dim.join(name),
            "chunks.dat" => dim.join("chunk_tickets.dat"),
            "scoreboard.dat" | "random_sequences.dat" | "stopwatches.dat" => global.join(name),
            "idcounts.dat" => global.join("maps/last_id.dat"),
            _ if name.starts_with("map_") && name.ends_with(".dat") => {
                global.join("maps").join(&name[4..])
            }
            _ => path.into(),
        };
    }
    path.into()
}

fn fields(src: &mut Compound, pairs: &[(&str, &str)]) -> Compound {
    pairs
        .iter()
        .filter_map(|&(a, b)| src.shift_remove(a).map(|v| (b.into(), v)))
        .collect()
}
fn rule(key: &str, value: Tag) -> (String, Tag) {
    let mut value = match &value {
        Tag::String(s) if s == "true" || s == "false" => Tag::from(s == "true"),
        Tag::String(s) => s.parse::<i32>().map(Tag::Int).unwrap_or(value),
        _ => value,
    };
    let name = match key {
        "disableRaids" | "disableElytraMovementCheck" | "disablePlayerMovementCheck" => {
            if let Tag::Byte(b) = value {
                value = Tag::from(b == 0);
            }
            match key {
                "disableRaids" => "raids",
                "disableElytraMovementCheck" => "elytra_movement_check",
                _ => "player_movement_check",
            }
            .into()
        }
        "doFireTick" => {
            value = Tag::Int(if value == Tag::Byte(0) { 0 } else { 128 });
            "fire_spread_radius_around_player".into()
        }
        "maxCommandForkCount" => "max_command_forks".into(),
        "commandBlocksEnabled" => "command_blocks_work".into(),
        "spawnerBlocksEnabled" => "spawner_blocks_work".into(),
        "doTraderSpawning" => "spawn_wandering_traders".into(),
        "commandModificationBlockLimit" => "max_block_modifications".into(),
        "snowAccumulationHeight" => "max_snow_accumulation_height".into(),
        _ if key.contains(':') => return (key.into(), value),
        _ => ferrite_command::gamerule::canonical_name(key),
    };
    (format!("minecraft:{name}"), value)
}

// Older level.dat may carry structured layers or a semicolon-separated
// flattened block list. Never treat a custom block identifier as vanilla.
fn flat_options(raw: Option<&Tag>, issues: &mut Issues) -> Compound {
    let mut opt = Compound::new();
    for name in ["lakes", "features"] {
        opt.insert(name.into(), false.into());
    }
    opt.insert("biome".into(), "minecraft:plains".into());
    let standard = vec![
        layer("bedrock", 1),
        layer("dirt", 2),
        layer("grass_block", 1),
    ];
    opt.insert("layers".into(), Tag::List(List::Compound(standard)));
    let definition = match raw {
        Some(Tag::Compound(c)) if c.contains_key("layers") => {
            for key in ["layers", "biome", "lakes", "features"] {
                if let Some(v) = c.get(key) {
                    opt.insert(key.into(), v.clone());
                }
            }
            if let Some(Tag::Compound(structures)) = c.get("structures") {
                for (key, out) in [
                    ("decoration", "features"),
                    ("lake", "lakes"),
                    ("lava_lake", "lakes"),
                ] {
                    if structures.contains_key(key) {
                        opt.insert(out.into(), true.into());
                    }
                }
                if !structures.is_empty() {
                    issues.add("legacy flat structures retained", "generatorOptions");
                }
            }
            return opt;
        }
        Some(Tag::Compound(c)) => text(c, "flat_world_options"),
        Some(Tag::String(s)) => s.as_str(),
        None => return opt,
        _ => {
            issues.add("legacy flat options retained", "unrecognized format");
            return opt;
        }
    };
    if definition.is_empty() {
        return opt;
    }
    let mut fields = definition.split(';');
    let layers = fields
        .next()
        .unwrap_or_default()
        .split(',')
        .map(|entry| {
            let (height, id) = entry.split_once('*').unwrap_or(("1", entry));
            let height = height
                .parse::<i32>()
                .ok()
                .filter(|n| (1..=256).contains(n))?;
            if id.is_empty() || id.contains('[') || id.parse::<u32>().is_ok() {
                return None;
            }
            let mut l = layer(id, height);
            if id.contains(':') {
                l.insert("block".into(), id.into());
            }
            Some(l)
        })
        .collect::<Option<Vec<_>>>();
    if let Some(layers) = layers
        && layers
            .iter()
            .map(|l| match l["height"] {
                Tag::Int(i) => i as i64,
                _ => 0,
            })
            .sum::<i64>()
            <= 256
    {
        opt.insert("layers".into(), Tag::List(List::Compound(layers)));
    } else {
        issues.add("legacy flat options retained", "invalid layers");
    }
    if let Some(name) = fields.next()
        && !name.is_empty()
    {
        let id = if let Ok(id) = name.parse::<i32>() {
            format!("minecraft:{}", super::terrain::biome(id, issues))
        } else if name.contains(':') {
            name.to_string()
        } else {
            format!("minecraft:{name}")
        };
        opt.insert("biome".into(), id.into());
    }
    if let Some(options) = fields.next() {
        for setting in options.split(',') {
            match setting {
                "lake" | "lava_lake" => {
                    opt.insert("lakes".into(), true.into());
                }
                "decoration" => {
                    opt.insert("features".into(), true.into());
                }
                "" => {}
                other => issues.add("legacy flat structures retained", other),
            }
        }
    }
    opt
}

fn generator(d: &mut Compound, v: i32, issues: &mut Issues) -> Compound {
    let mut settings = if let Some(Tag::Compound(c)) = d.shift_remove("WorldGenSettings") {
        c
    } else {
        let mut c = fields(
            d,
            &[
                ("RandomSeed", "seed"),
                ("MapFeatures", "generate_structures"),
            ],
        );
        let flat = text(d, "generatorName") == "flat";
        if !matches!(text(d, "generatorName"), "default" | "flat" | "") {
            issues.add("legacy generator fallback", text(d, "generatorName"));
        }
        let mut dims = Compound::new();
        for (dim, preset) in [
            ("overworld", "overworld"),
            ("the_nether", "nether"),
            ("the_end", "end"),
        ] {
            let mut spec = Compound::new();
            let mut g = Compound::new();
            if flat && dim == "overworld" {
                g.insert("type".into(), "minecraft:flat".into());
                g.insert(
                    "settings".into(),
                    flat_options(d.get("generatorOptions"), issues).into(),
                );
            } else {
                g.insert("type".into(), "minecraft:noise".into());
                g.insert("settings".into(), format!("minecraft:{preset}").into());
                let mut source = Compound::new();
                if dim == "the_end" {
                    source.insert("type".into(), "minecraft:the_end".into());
                } else {
                    source.insert("type".into(), "minecraft:multi_noise".into());
                    source.insert("preset".into(), format!("minecraft:{preset}").into());
                }
                g.insert("biome_source".into(), source.into());
            }
            spec.insert("type".into(), format!("minecraft:{dim}").into());
            spec.insert("generator".into(), g.into());
            dims.insert(format!("minecraft:{dim}"), spec.into());
        }
        c.insert("dimensions".into(), dims.into());
        c
    };
    settings.entry("bonus_chest".into()).or_insert(false.into());
    rename(&mut settings, "generate_features", "generate_structures");
    let settings_seed = settings.get("seed").cloned();
    if let Some(Tag::Compound(dims)) = settings.get_mut("dimensions") {
        for (name, dim) in dims {
            let Tag::Compound(dim) = dim else { continue };
            let Some(Tag::Compound(g)) = dim.get_mut("generator") else {
                continue;
            };
            if !name.starts_with("minecraft:") {
                issues.add("custom dimension", name);
                continue;
            }
            if matches!(text(g, "type"), "minecraft:noise" | "minecraft:flat") {
                if g.get("seed") == settings_seed.as_ref() {
                    g.shift_remove("seed");
                }
                if let Some(Tag::Compound(source)) = g.get_mut("biome_source")
                    && text(source, "type").starts_with("minecraft:")
                    && source.get("seed") == settings_seed.as_ref()
                {
                    source.shift_remove("seed");
                }
            }
            if let Some(Tag::Compound(source)) = g.get_mut("biome_source")
                && text(source, "type") == "minecraft:vanilla_layered"
            {
                source.insert("type".into(), "minecraft:multi_noise".into());
                source.insert("preset".into(), "minecraft:overworld".into());
            }
            if v < 2860
                && name == "minecraft:overworld"
                && let Some(Tag::Compound(opt)) = g.get_mut("settings")
                && let Some(Tag::List(List::Compound(layers))) = opt.get_mut("layers")
            {
                layers.insert(0, layer("air", 64));
            }
        }
    }
    settings
}
fn layer(name: &str, height: i32) -> Compound {
    [
        ("block".into(), format!("minecraft:{name}").into()),
        ("height".into(), height.into()),
    ]
    .into_iter()
    .collect()
}

/// Return the files split from Data. Paths are relative to the new world.
pub(super) fn level(d: &mut Compound, v: i32, issues: &mut Issues) -> Vec<(PathBuf, Compound)> {
    let mut files = Vec::new();
    let mut save = |dir: &str, name: &str, data: Compound| {
        if !data.is_empty() {
            files.push((
                Path::new(dir).join(format!("data/minecraft/{name}.dat")),
                data,
            ));
        }
    };
    if v < 4772 {
        if !d.contains_key("spawn") {
            let pos = ["SpawnX", "SpawnY", "SpawnZ"].map(|k| match d.shift_remove(k) {
                Some(Tag::Int(n)) => n,
                _ => 0,
            });
            let mut spawn = fields(d, &[("SpawnAngle", "yaw")]);
            spawn.insert("dimension".into(), "minecraft:overworld".into());
            spawn.insert("pos".into(), Tag::IntArray(pos.to_vec()));
            spawn.insert("pitch".into(), 0f32.into());
            d.insert("spawn".into(), spawn.into());
        }
        if !d.contains_key("difficulty_settings") {
            let mut settings = fields(
                d,
                &[("hardcore", "hardcore"), ("DifficultyLocked", "locked")],
            );
            let difficulty = match d.shift_remove("Difficulty") {
                Some(Tag::Byte(0)) => "peaceful",
                Some(Tag::Byte(1)) => "easy",
                Some(Tag::Byte(3)) => "hard",
                _ => "normal",
            };
            settings.insert("difficulty".into(), difficulty.into());
            d.insert("difficulty_settings".into(), settings.into());
        }
        save("", "world_gen_settings", generator(d, v, issues));
        save(
            "",
            "weather",
            fields(
                d,
                &[
                    ("rainTime", "rain_time"),
                    ("thunderTime", "thunder_time"),
                    ("clearWeatherTime", "clear_weather_time"),
                    ("raining", "raining"),
                    ("thundering", "thundering"),
                ],
            ),
        );
        let ticks = fields(d, &[("DayTime", "total_ticks")]);
        if !ticks.is_empty() {
            save(
                "",
                "world_clocks",
                [("minecraft:overworld".into(), ticks.into())]
                    .into_iter()
                    .collect(),
            );
        }
        save(
            "",
            "scheduled_events",
            fields(d, &[("ScheduledEvents", "events")]),
        );
        save(
            "",
            "wandering_trader",
            fields(
                d,
                &[
                    ("WanderingTraderSpawnChance", "spawn_chance"),
                    ("WanderingTraderSpawnDelay", "spawn_delay"),
                    ("WanderingTraderId", "id"),
                ],
            ),
        );
        if let Some(Tag::Compound(boss)) = d.shift_remove("CustomBossEvents") {
            save("", "custom_boss_events", boss);
        }
        if let Some(Tag::Compound(mut rules)) = d
            .shift_remove("GameRules")
            .or_else(|| d.shift_remove("game_rules"))
        {
            use ferrite_command::gamerule::{RuleValue, specs};
            let mut converted: Compound = specs()
                .iter()
                .map(|spec| {
                    let value = match spec.default {
                        RuleValue::Boolean(b) => Tag::from(b),
                        RuleValue::Integer(n) => Tag::Int(n),
                    };
                    (format!("minecraft:{}", spec.name), value)
                })
                .collect();
            let away = rules
                .shift_remove("allowFireTicksAwayFromPlayer")
                .is_some_and(|v| matches!(v, Tag::Byte(1)) || v == Tag::from("true"));
            if away
                && !rules
                    .get("doFireTick")
                    .is_some_and(|v| v == &Tag::Byte(0) || v == &Tag::from("false"))
            {
                converted.insert(
                    "minecraft:fire_spread_radius_around_player".into(),
                    Tag::Int(-1),
                );
                rules.shift_remove("doFireTick");
            }
            // Vanilla rejects the whole saved data file on an unknown registry key.
            let mut retained = Compound::new();
            for (key, value) in rules {
                let original = value.clone();
                let (id, val) = rule(&key, value);
                if !converted.contains_key(&id) {
                    issues.add(
                        if key == "spawnChunkRadius" {
                            "retired game rule"
                        } else {
                            "unknown game rule"
                        },
                        &id,
                    );
                    retained.insert(key, original);
                    continue;
                }
                converted.insert(id, val);
            }
            if !retained.is_empty() {
                d.insert("ferrite:legacy_game_rules".into(), Tag::Compound(retained));
            }
            save("", "game_rules", converted);
        }
        let mut border = fields(
            d,
            &[
                ("BorderCenterX", "center_x"),
                ("BorderCenterZ", "center_z"),
                ("BorderSize", "size"),
                ("BorderSizeLerpTime", "lerp_time"),
                ("BorderSizeLerpTarget", "lerp_target"),
                ("BorderSafeZone", "safe_zone"),
                ("BorderDamagePerBlock", "damage_per_block"),
                ("BorderWarningBlocks", "warning_blocks"),
                ("BorderWarningTime", "warning_time"),
            ],
        );
        for key in ["warning_blocks", "warning_time"] {
            if let Some(Tag::Double(n)) = border.get(key) {
                border.insert(key.into(), (*n as i32).into());
            }
        }
        for dir in [OVERWORLD, NETHER, END] {
            save(dir, "world_border", border.clone());
        }
        let dragon = d.shift_remove("DragonFight").or_else(|| {
            let Tag::Compound(dims) = d.get_mut("DimensionData")? else {
                return None;
            };
            let Tag::Compound(end) = dims.get_mut("1")? else {
                return None;
            };
            end.shift_remove("DragonFight")
        });
        if let Some(Tag::Compound(mut dragon)) = dragon {
            for (a, b) in [
                ("Gateways", "gateways"),
                ("DragonKilled", "dragon_killed"),
                ("PreviouslyKilled", "previously_killed"),
                ("NeedsStateScanning", "needs_state_scanning"),
                ("ExitPortalLocation", "exit_portal_location"),
                ("Dragon", "dragon"),
            ] {
                rename(&mut dragon, a, b);
            }
            save(END, "ender_dragon_fight", dragon);
        }
    }
    let mut version = Compound::new();
    version.insert("Id".into(), DATA_VERSION.into());
    version.insert("Name".into(), "26.3".into());
    version.insert("Snapshot".into(), false.into());
    version.insert("Series".into(), "main".into());
    d.insert("Version".into(), version.into());
    if let Tag::List(List::Int(ids)) = d
        .entry("version_history".into())
        .or_insert(Tag::List(List::Int(vec![])))
        && ids.last() != Some(&DATA_VERSION)
    {
        ids.push(DATA_VERSION);
    }
    files
}

pub(super) fn saved(name: &str, data: &mut Compound) {
    match name {
        "raids.dat" => {
            for (a, b) in [
                ("Raids", "raids"),
                ("NextAvailableID", "next_id"),
                ("Tick", "tick"),
            ] {
                rename(data, a, b);
            }
        }
        "chunk_tickets.dat" => {
            if let Some(Tag::LongArray(ids)) = data.shift_remove("Forced") {
                let tickets = ids
                    .into_iter()
                    .map(|id| {
                        [
                            (
                                "chunk_pos".into(),
                                Tag::IntArray(vec![id as i32, (id >> 32) as i32]),
                            ),
                            ("level".into(), 31.into()),
                            ("type".into(), "minecraft:forced".into()),
                        ]
                        .into_iter()
                        .collect()
                    })
                    .collect();
                data.insert("tickets".into(), Tag::List(List::Compound(tickets)));
            }
        }
        "scoreboard.dat" => {
            if let Some(Tag::List(List::Compound(objs))) = data.get_mut("Objectives") {
                for obj in objs {
                    if let Some(Tag::String(s)) = obj.get_mut("DisplayName") {
                        *s = fixes::plain(s);
                    }
                }
            }
        }
        _ => {}
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn layout() {
        for (a, b) in [
            (
                "DIM1/data/raids_end.dat",
                "dimensions/minecraft/the_end/data/minecraft/raids.dat",
            ),
            ("playerdata/u.dat", "players/data/u.dat"),
            ("data/map_2.dat", "data/minecraft/maps/2.dat"),
            ("data/m.dat", "data/m.dat"),
            (
                "generated/test/structures/a.nbt",
                "generated/test/structure/a.nbt",
            ),
            ("resources.zip", "resourcepacks/resources.zip"),
            (
                "DIM-1/data/raids_nether.dat",
                "dimensions/minecraft/the_nether/data/minecraft/raids.dat",
            ),
            (
                "region/r.0.0.mca",
                "dimensions/minecraft/overworld/region/r.0.0.mca",
            ),
        ] {
            assert_eq!(destination(Path::new(a)), Path::new(b));
        }
    }
    #[test]
    fn flat_layers_are_preserved_above_the_height_extension() {
        let Tag::Compound(mut d)=ferrite_nbt::snbt::parse(r#"{RandomSeed:1L,generatorName:flat,generatorOptions:{flat_world_options:"minecraft:bedrock,4*minecraft:sand;2;decoration"}}"#).unwrap() else{panic!()};
        let c = generator(&mut d, 1519, &mut Issues::default());
        let mut parent = &c;
        for key in ["dimensions", "minecraft:overworld", "generator", "settings"] {
            let Tag::Compound(child) = &parent[key] else {
                panic!()
            };
            parent = child;
        }
        let Tag::List(List::Compound(layers)) = &parent["layers"] else {
            panic!()
        };
        assert_eq!(
            layers,
            [layer("air", 64), layer("bedrock", 1), layer("sand", 4)].as_slice()
        );
        assert_eq!(parent["biome"], Tag::from("minecraft:desert"));
        assert_eq!(parent["features"], Tag::Byte(1));
    }
    #[test]
    fn renamed_rules() {
        assert_eq!(
            rule("maxCommandForkCount", "42".into()),
            ("minecraft:max_command_forks".into(), Tag::Int(42))
        );
        assert_eq!(
            rule("commandBlocksEnabled", "false".into()),
            ("minecraft:command_blocks_work".into(), Tag::Byte(0))
        );
    }
    #[test]
    fn legacy_fire_and_removed_rules() {
        for (enabled, away, radius) in [(true, true, -1), (true, false, 128), (false, true, 0)] {
            let mut d = Compound::new();
            let old: Compound = [
                ("doFireTick".into(), Tag::from(enabled.to_string())),
                (
                    "allowFireTicksAwayFromPlayer".into(),
                    Tag::from(away.to_string()),
                ),
                ("spawnChunkRadius".into(), Tag::from("2")),
                ("example:custom".into(), Tag::from("001")),
            ]
            .into_iter()
            .collect();
            d.insert("GameRules".into(), old.into());
            let files = level(&mut d, 4440, &mut Issues::default());
            let rules = &files
                .iter()
                .find(|(p, _)| p.ends_with("game_rules.dat"))
                .unwrap()
                .1;
            assert_eq!(
                rules["minecraft:fire_spread_radius_around_player"],
                Tag::Int(radius)
            );
            assert!(!rules.contains_key("minecraft:allow_fire_ticks_away_from_player"));
            assert!(!rules.contains_key("minecraft:spawn_chunk_radius"));
            let Tag::Compound(saved) = &d["ferrite:legacy_game_rules"] else {
                panic!()
            };
            assert_eq!(saved["example:custom"], Tag::from("001"));
            assert_eq!(saved["spawnChunkRadius"], Tag::from("2"));
        }
    }
    #[test]
    fn split_level() {
        let Tag::Compound(mut d)=ferrite_nbt::snbt::parse(r#"{GameRules:{disableRaids:"true",doDaylightCycle:"false"},SpawnX:1,SpawnY:70,SpawnZ:2,RandomSeed:23L}"#).unwrap() else{panic!()};
        let files = level(&mut d, 1519, &mut Issues::default());
        let rules = &files
            .iter()
            .find(|(p, _)| p.ends_with("game_rules.dat"))
            .unwrap()
            .1;
        assert_eq!(rules["minecraft:raids"], Tag::Byte(0));
        assert_eq!(rules["minecraft:random_tick_speed"], Tag::Int(3));
        assert_eq!(rules["minecraft:advance_time"], Tag::Byte(0));
        let Tag::Compound(spawn) = &d["spawn"] else {
            panic!()
        };
        assert_eq!(spawn["pos"], Tag::IntArray(vec![1, 70, 2]));
    }
    #[test]
    fn forced_chunk_signed() {
        let mut data = Compound::new();
        data.insert("Forced".into(), Tag::LongArray(vec![-1]));
        saved("chunk_tickets.dat", &mut data);
        let Tag::List(List::Compound(tickets)) = &data["tickets"] else {
            panic!()
        };
        assert_eq!(tickets[0]["chunk_pos"], Tag::IntArray(vec![-1, -1]));
    }
}
