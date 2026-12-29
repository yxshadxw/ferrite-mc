//! Upgrade section palettes without allocating a world or resolving modded states to air.
use super::{
    fixes::{Issues, rename, text},
    *,
};
use ferrite_nbt::List;

fn pack(values: impl Iterator<Item = u64>, bits: usize) -> Vec<i64> {
    let per = 64 / bits;
    let mut words = Vec::new();
    for (i, v) in values.enumerate() {
        if i % per == 0 {
            words.push(0);
        }
        words[i / per] |= (v << (i % per * bits)) as i64;
    }
    words
}
fn padded(old: &[i64], bits: usize, count: usize, offset: u64) -> io::Result<Vec<i64>> {
    let dense = old.len() == (count * bits).div_ceil(64);
    if !dense && old.len() != count.div_ceil(64 / bits) {
        return Err(io::Error::other("invalid packed length"));
    }
    let values = (0..count).map(|i| {
        let bit = if dense {
            i * bits
        } else {
            i / (64 / bits) * 64 + i % (64 / bits) * bits
        };
        let mut v = (old[bit / 64] as u64) >> (bit % 64);
        if bit % 64 + bits > 64 {
            v |= (old[bit / 64 + 1] as u64) << (64 - bit % 64);
        }
        v &= (1 << bits) - 1;
        if v == 0 { 0 } else { v + offset }
    });
    Ok(pack(values, bits))
}

pub(super) fn biome(id: i32, issues: &mut Issues) -> &'static str {
    match id {
        0 => "ocean",
        1 => "plains",
        129 => "sunflower_plains",
        2 | 17 | 130 => "desert",
        3 | 20 => "windswept_hills",
        131 => "windswept_gravelly_hills",
        4 | 18 => "forest",
        5 | 19 | 133 => "taiga",
        6 | 134 => "swamp",
        7 => "river",
        8 => "nether_wastes",
        9 => "the_end",
        10 => "frozen_ocean",
        11 => "frozen_river",
        12 | 13 => "snowy_plains",
        14 | 15 => "mushroom_fields",
        16 => "beach",
        21 | 22 | 149 => "jungle",
        23 | 151 => "sparse_jungle",
        24 => "deep_ocean",
        25 => "stony_shore",
        26 => "snowy_beach",
        27 | 28 => "birch_forest",
        29 | 157 => "dark_forest",
        30 | 31 | 158 => "snowy_taiga",
        32 | 33 => "old_growth_pine_taiga",
        34 => "windswept_forest",
        35 => "savanna",
        36 => "savanna_plateau",
        37 | 39 | 167 => "badlands",
        38 | 166 => "wooded_badlands",
        40 => "small_end_islands",
        41 => "end_midlands",
        42 => "end_highlands",
        43 => "end_barrens",
        44 => "warm_ocean",
        45 => "lukewarm_ocean",
        46 => "cold_ocean",
        47 | 48 => "deep_lukewarm_ocean",
        49 => "deep_cold_ocean",
        50 => "deep_frozen_ocean",
        127 => "the_void",
        132 => "flower_forest",
        140 => "ice_spikes",
        155 | 156 => "old_growth_birch_forest",
        160 | 161 => "old_growth_spruce_taiga",
        162 => "windswept_gravelly_hills",
        163 | 164 => "windswept_savanna",
        165 => "eroded_badlands",
        168 | 169 => "bamboo_jungle",
        170 => "soul_sand_valley",
        171 => "crimson_forest",
        172 => "warped_forest",
        173 => "basalt_deltas",
        174 => "dripstone_caves",
        175 => "lush_caves",
        _ => {
            issues.add("unknown biome (plains fallback)", &id.to_string());
            "plains"
        }
    }
}
fn biomes(ids: &[i32], y: i8, issues: &mut Issues) -> Tag {
    let mut palette = Vec::new();
    let mut indices = Vec::new();
    for i in 0..64 {
        let idx = if ids.len() == 256 {
            (i % 4) * 4 + (i / 4 % 4) * 64
        } else {
            (i as i32 / 16 + 4 * i32::from(y)).clamp(0, 63) as usize * 16 + i % 16
        };
        let name = biome(ids.get(idx).copied().unwrap_or(1), issues);
        let index = palette.iter().position(|v| *v == name).unwrap_or_else(|| {
            palette.push(name);
            palette.len() - 1
        });
        indices.push(index as u64);
    }
    let mut out = Compound::new();
    if palette.len() > 1 {
        out.insert(
            "data".into(),
            Tag::LongArray(pack(
                indices.into_iter(),
                (palette.len() - 1).ilog2() as usize + 1,
            )),
        );
    }
    out.insert(
        "palette".into(),
        Tag::List(List::String(
            palette.iter().map(|s| format!("minecraft:{s}")).collect(),
        )),
    );
    out.into()
}

fn legacy(c: &mut Compound, overworld: bool, issues: &mut Issues) -> io::Result<()> {
    let Some(Tag::Compound(level)) = c.shift_remove("Level") else {
        return Err(io::Error::other("missing Level"));
    };
    c.extend(level);
    for (a, b) in [
        ("TileEntities", "block_entities"),
        ("TileTicks", "block_ticks"),
        ("LiquidTicks", "fluid_ticks"),
        ("Structures", "structures"),
    ] {
        rename(c, a, b);
    }
    if let Some(Tag::Compound(s)) = c.get_mut("structures") {
        rename(s, "Starts", "starts");
    }
    let min = if overworld { -4 } else { 0 };
    legacy::masks(c, overworld)?;
    let ids = match c.shift_remove("Biomes") {
        Some(Tag::IntArray(ids)) => ids,
        Some(Tag::ByteArray(ids)) => ids.into_iter().map(|n| i32::from(n as u8)).collect(),
        _ => {
            issues.add("missing biome array", "plains fallback");
            Vec::new()
        }
    };
    let mut sections = match c.shift_remove("Sections") {
        Some(Tag::List(List::Compound(v))) => v,
        Some(Tag::List(List::End)) => vec![],
        _ => return Err(io::Error::other("invalid Sections")),
    };
    for y in min as i8..if overworld { 20 } else { 16 } {
        let index = sections
            .iter()
            .position(|s| s.get("Y") == Some(&Tag::Byte(y)))
            .unwrap_or_else(|| {
                let mut s = Compound::new();
                s.insert("Y".into(), Tag::Int(i32::from(y)));
                sections.push(s);
                sections.len() - 1
            });
        let s = &mut sections[index];
        let mut states = Compound::new();
        let palette = match s.shift_remove("Palette") {
            Some(Tag::List(List::Compound(p))) if !p.is_empty() && p.len() <= 4096 => p,
            None if !s.contains_key("BlockStates") => {
                let mut air = Compound::new();
                air.insert("Name".into(), "minecraft:air".into());
                vec![air]
            }
            _ => return Err(io::Error::other("invalid Palette")),
        };
        let data = s.shift_remove("BlockStates");
        if palette.len() > 1 {
            let bits = ((palette.len() - 1).ilog2() as usize + 1).max(4);
            let Some(Tag::LongArray(words)) = data else {
                return Err(io::Error::other("missing BlockStates"));
            };
            states.insert(
                "data".into(),
                Tag::LongArray(padded(&words, bits, 4096, 0)?),
            );
        }
        states.insert("palette".into(), Tag::List(List::Compound(palette)));
        s.insert("block_states".into(), states.into());
        s.insert("biomes".into(), biomes(&ids, y, issues));
    }
    legacy::scheduled(c, &sections, overworld)?;
    if matches!(c.get("Entities"), Some(Tag::List(List::End)))
        || matches!(c.get("Entities"), Some(Tag::List(List::Compound(e))) if e.is_empty())
        || !matches!(
            text(c, "Status"),
            "full" | "postprocessed" | "fullchunk" | "finalized"
        )
    {
        rename(c, "Entities", "entities");
    }
    c.insert("sections".into(), Tag::List(List::Compound(sections)));
    if let Some(Tag::Compound(maps)) = c.get_mut("Heightmaps") {
        for (key, tag) in maps {
            // LIGHT_BLOCKING was retired before the world height change.
            // Java repacks it but only rebases the six active map types.
            let active = matches!(
                key.as_str(),
                "WORLD_SURFACE"
                    | "WORLD_SURFACE_WG"
                    | "OCEAN_FLOOR"
                    | "OCEAN_FLOOR_WG"
                    | "MOTION_BLOCKING"
                    | "MOTION_BLOCKING_NO_LEAVES"
            );
            if !active && key != "LIGHT_BLOCKING" {
                issues.add("unknown heightmap retained", key);
                continue;
            }
            if let Tag::LongArray(words) = tag {
                *words = padded(words, 9, 256, if overworld && active { 64 } else { 0 })?;
            }
        }
    }
    if overworld
        && let Some(Tag::List(List::List(post))) = c.get_mut("PostProcessing")
        && post.len() == 16
    {
        post.splice(0..0, vec![List::End; 4]);
        post.extend(vec![List::End; 4]);
    }
    Ok(())
}

pub(super) fn upgrade(
    c: &mut Compound,
    v: i32,
    overworld: bool,
    issues: &mut Issues,
) -> io::Result<()> {
    if v < 2860 {
        legacy(c, overworld, issues)?;
    }
    if v < 3105 {
        structures::upgrade(c, issues);
    }
    if !matches!(
        c.get("sections"),
        Some(Tag::List(List::Compound(_) | List::End))
    ) {
        return Err(io::Error::other("invalid sections"));
    }
    if let Some(Tag::List(List::Compound(sections))) = c.get_mut("sections") {
        for section in sections.iter_mut() {
            if v < 3463 {
                section.shift_remove("SkyLight");
                section.shift_remove("BlockLight");
            }
            let Some(Tag::Compound(states)) = section.get_mut("block_states") else {
                continue;
            };
            match states.get_mut("palette") {
                Some(Tag::List(List::Compound(entries))) => {
                    for entry in entries {
                        rename(entry, "Name", "id");
                        rename(entry, "Properties", "properties");
                        let id = if entry.contains_key("") {
                            text(entry, "")
                        } else {
                            text(entry, "id")
                        };
                        if ferrite_data::blocks::default_state(id).is_none() {
                            issues.add("unknown block", id);
                        } else if let Some(Tag::Compound(properties)) = entry.get("properties") {
                            let pairs: Vec<_> = properties
                                .keys()
                                .map(|k| (k.as_str(), text(properties, k)))
                                .collect();
                            if ferrite_data::blocks::state_id(id, &pairs).is_none() {
                                issues.add("unknown block properties", id);
                            }
                        }
                    }
                }
                Some(Tag::List(List::String(names))) => {
                    for name in names {
                        if ferrite_data::blocks::default_state(name).is_none() {
                            issues.add("unknown block", name);
                        }
                    }
                }
                _ => return Err(io::Error::other("invalid block palette")),
            }
        }
        if v < 2860 && !overworld {
            // Light-only sentinels at -1 and 16 carry no cells after invalidation.
            sections.retain(|s| !(s.len() == 1 && matches!(s.get("Y"), Some(Tag::Byte(-1 | 16)))));
        }
    }
    if v < DATA_VERSION
        && let Some(Tag::List(List::Compound(entries))) = c.get_mut("block_entities")
    {
        entries.retain(|e| {
            if text(e, "id") != "minecraft:bed" {
                return true;
            }
            // Beds no longer have a block entity. Preserve unknown extension data.
            let empty = e
                .keys()
                .all(|k| matches!(k.as_str(), "id" | "x" | "y" | "z" | "keepPacked"));
            issues.add(
                if empty {
                    "retired bed record"
                } else {
                    "custom bed record retained"
                },
                "minecraft:bed",
            );
            !empty
        });
        if entries.is_empty() {
            c.insert("block_entities".into(), Tag::List(List::End));
        }
    }
    if v < 3463 {
        c.shift_remove("isLightOn");
    }
    if v < DATA_VERSION {
        let original = text(c, "Status").to_owned();
        let status = match original.trim_start_matches("minecraft:") {
            "fullchunk" | "postprocessed" | "finalized" => "full",
            "heightmaps" => "spawn",
            "carved" | "liquid_carved" | "liquid_carvers" | "carvers" | "noise" | "surface"
            | "base" => "terrain",
            "decorated" => "features",
            "lighted" => "light",
            "mobs_spawned" => "spawn",
            "" => "empty",
            s => s,
        };
        if overworld
            && matches!(
                status,
                "full" | "spawn" | "light" | "features" | "initialize_light" | "terrain"
            )
        {
            let mut blend = Compound::new();
            blend.insert("min_section".into(), (-4).into());
            blend.insert("max_section".into(), 20.into());
            c.entry("blending_data".into()).or_insert(blend.into());
        }
        let status = text(c, "Status")
            .split_once(':')
            .filter(|(ns, _)| *ns != "minecraft")
            .map_or_else(
                || format!("minecraft:{status}"),
                |_| text(c, "Status").to_owned(),
            );
        if ferrite_data::registries::id("chunk_status", &status).is_none() {
            issues.add("unknown chunk status", &status);
        }
        c.insert("Status".into(), status.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn partially_generated_chunks_use_registered_status() {
        for (old, expected) in [
            ("carved", "minecraft:terrain"),
            ("liquid_carved", "minecraft:terrain"),
            ("decorated", "minecraft:features"),
            ("minecraft:carvers", "minecraft:terrain"),
        ] {
            let mut c = Compound::new();
            c.insert("Status".into(), old.into());
            c.insert("sections".into(), Tag::List(List::End));
            let mut issues = Issues::default();
            upgrade(&mut c, 2860, true, &mut issues).unwrap();
            assert_eq!(text(&c, "Status"), expected);
            assert!(issues.0.is_empty());
        }
    }
    #[test]
    fn modern_block_state_fields_and_unknown_ids() {
        let Tag::Compound(mut c)=ferrite_nbt::snbt::parse(r#"{Status:full,sections:[{Y:0b,block_states:{palette:[{Name:"mod:block",Properties:{lit:"true"}}]}}]}"#).unwrap() else {panic!()};
        let mut issues = Issues::default();
        upgrade(&mut c, 4903, true, &mut issues).unwrap();
        let Tag::List(List::Compound(sections)) = &c["sections"] else {
            panic!()
        };
        let Tag::Compound(states) = &sections[0]["block_states"] else {
            panic!()
        };
        let Tag::List(List::Compound(p)) = &states["palette"] else {
            panic!()
        };
        assert_eq!(text(&p[0], "id"), "mod:block");
        assert!(p[0].contains_key("properties"));
        assert_eq!(issues.0[&("unknown block".into(), "mod:block".into())], 1);
    }
    #[test]
    fn spanning_words() {
        let mut words = vec![0; 320];
        words[0] = 0xf000000000000000u64 as i64;
        words[1] = 1;
        assert_eq!(padded(&words, 5, 4096, 0).unwrap()[1], 31);
        assert!(padded(&[], 5, 4096, 0).is_err());
    }
    #[test]
    fn legacy_biomes_extend_vertical_edge_without_smearing_columns() {
        let mut old = vec![1; 1024];
        old[1] = 2;
        old[1022] = 2;
        for (y, x) in [(-4, 1), (17, 14)] {
            let Tag::Compound(p) = biomes(&old, y, &mut Issues::default()) else {
                panic!()
            };
            let Tag::LongArray(bits) = &p["data"] else {
                panic!()
            };
            assert_eq!(bits[0] as u64, 0x0001000100010001_u64 << x);
        }
    }
    #[test]
    fn light_sentinels_do_not_become_empty_terrain() {
        let Tag::Compound(mut c) = ferrite_nbt::snbt::parse(
            "{Level:{Status:full,Sections:[{Y:-1b,SkyLight:[B;1b]},{Y:16b,extra:1}]}}",
        )
        .unwrap() else {
            panic!()
        };
        upgrade(&mut c, 2730, false, &mut Issues::default()).unwrap();
        let Tag::List(List::Compound(s)) = &c["sections"] else {
            panic!()
        };
        assert_eq!(s.len(), 17);
        assert!(s[0].contains_key("extra"));
    }
    #[test]
    fn retired_beds_do_not_discard_mod_data() {
        let Tag::Compound(mut c)=ferrite_nbt::snbt::parse(r#"{sections:[],block_entities:[{id:"minecraft:bed",x:0},{id:"minecraft:bed",x:1,mod:1}]}"#).unwrap() else {panic!()};
        upgrade(&mut c, 2860, true, &mut Issues::default()).unwrap();
        let Tag::List(List::Compound(records)) = &c["block_entities"] else {
            panic!()
        };
        assert_eq!(records.len(), 1);
        assert!(records[0].contains_key("mod"));
    }
    #[test]
    fn only_active_heightmaps_shift_with_min_y() {
        let mut level = Compound::new();
        level.insert("Sections".into(), Tag::List(List::End));
        let mut maps = Compound::new();
        for key in ["WORLD_SURFACE", "LIGHT_BLOCKING"] {
            let mut words = vec![0; 36];
            words[0] = 4;
            maps.insert(key.into(), Tag::LongArray(words));
        }
        maps.insert("mod:custom".into(), Tag::LongArray(vec![1]));
        level.insert("Heightmaps".into(), maps.into());
        let mut c = Compound::new();
        c.insert("Level".into(), level.into());
        legacy(&mut c, true, &mut Issues::default()).unwrap();
        let Tag::Compound(maps) = &c["Heightmaps"] else {
            panic!()
        };
        for (key, height) in [("WORLD_SURFACE", 68), ("LIGHT_BLOCKING", 4)] {
            let Tag::LongArray(words) = &maps[key] else {
                panic!()
            };
            assert_eq!(words.len(), 37);
            assert_eq!(words[0], height);
        }
        assert_eq!(maps["mod:custom"], Tag::LongArray(vec![1]));
    }
    #[test]
    fn legacy_height_and_biomes() {
        let Tag::Compound(mut c) =
            ferrite_nbt::snbt::parse("{Level:{Status:fullchunk,Sections:[],Biomes:[I;2]}}")
                .unwrap()
        else {
            panic!()
        };
        upgrade(&mut c, 1519, true, &mut Issues::default()).unwrap();
        assert_eq!(text(&c, "Status"), "minecraft:full");
        let Tag::List(List::Compound(s)) = &c["sections"] else {
            panic!()
        };
        assert_eq!(s.len(), 24);
        assert_eq!(s[0]["Y"], Tag::Int(-4));
        assert!(!c.contains_key("yPos"));
    }
}
