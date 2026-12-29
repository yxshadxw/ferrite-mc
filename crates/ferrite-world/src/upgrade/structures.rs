//! Rename pre-1.19 structure keys without rewriting world-space piece geometry.
use super::{
    fixes::{Issues, text},
    *,
};
use ferrite_nbt::List;
use std::collections::BTreeMap;

fn village_piece(start: &Compound) -> Option<&str> {
    let Tag::List(List::Compound(pieces)) = start.get("Children")? else {
        return None;
    };
    pieces.iter().find_map(|p| {
        let Tag::Compound(pool) = p.get("pool_element")? else {
            return None;
        };
        text(pool, "location")
            .strip_prefix("minecraft:village/")?
            .split('/')
            .next()
    })
}
fn variant(old: &str, biome: &str, start: Option<&Compound>) -> Option<String> {
    let key = old
        .strip_prefix("minecraft:")
        .unwrap_or(old)
        .to_ascii_lowercase();
    let snowy = biome.contains("snow") || biome.contains("frozen");
    let warm = biome.contains("warm");
    let name = match key.as_str() {
        "village" | "new_village" => {
            let theme = start.and_then(village_piece).unwrap_or(biome);
            match theme {
                "desert" => "village_desert",
                "savanna" | "savanna_plateau" => "village_savanna",
                "taiga" | "snowy_taiga" => "village_taiga",
                "snowy" | "snowy_plains" => "village_snowy",
                _ => "village_plains",
            }
        }
        "mineshaft" if biome.contains("badlands") => "mineshaft_mesa",
        "ocean_ruin" | "oceanruin" => {
            if warm {
                "ocean_ruin_warm"
            } else {
                "ocean_ruin_cold"
            }
        }
        "shipwreck" if biome.contains("beach") => "shipwreck_beached",
        "ruined_portal"
            if biome.contains("nether")
                || matches!(
                    biome,
                    "soul_sand_valley" | "crimson_forest" | "warped_forest" | "basalt_deltas"
                ) =>
        {
            "ruined_portal_nether"
        }
        "ruined_portal" if biome.contains("ocean") => "ruined_portal_ocean",
        "ruined_portal" if biome.contains("jungle") => "ruined_portal_jungle",
        "ruined_portal" if biome == "desert" => "ruined_portal_desert",
        "ruined_portal" if biome == "swamp" => "ruined_portal_swamp",
        "ruined_portal" if biome.contains("windswept") => "ruined_portal_mountain",
        "ruined_portal" if snowy && biome.contains("mountain") => "ruined_portal_mountain",
        "endcity" => "end_city",
        "nether_bridge" => "fortress",
        "oceanmonument" => "monument",
        "bastion_remnant" | "buried_treasure" | "desert_pyramid" | "end_city" | "fortress"
        | "igloo" | "jungle_pyramid" | "mansion" | "mineshaft" | "monument" | "nether_fossil"
        | "pillager_outpost" | "ruined_portal" | "shipwreck" | "stronghold" | "swamp_hut" => &key,
        _ => return None,
    };
    Some(format!("minecraft:{name}"))
}
pub(super) fn upgrade(c: &mut Compound, issues: &mut Issues) {
    let mut biomes = BTreeMap::<&str, usize>::new();
    if let Some(Tag::List(List::Compound(sections))) = c.get("sections") {
        for s in sections {
            if let Some(Tag::Compound(b)) = s.get("biomes")
                && let Some(Tag::List(List::String(palette))) = b.get("palette")
            {
                for name in palette {
                    *biomes
                        .entry(name.trim_start_matches("minecraft:"))
                        .or_default() += 1;
                }
            }
        }
    }
    let biome = biomes
        .into_iter()
        .max_by_key(|(_, n)| *n)
        .map(|(s, _)| s)
        .unwrap_or("plains")
        .to_owned();
    let Some(Tag::Compound(st)) = c.get_mut("structures") else {
        return;
    };
    let mut mappings = BTreeMap::new();
    for field in ["starts", "References"] {
        let Some(Tag::Compound(data)) = st.get_mut(field) else {
            continue;
        };
        for (key, mut v) in std::mem::take(data) {
            let start = match &v {
                Tag::Compound(s) => Some(s),
                _ => None,
            };
            let Some(id) = variant(&key, &biome, start) else {
                if !key.starts_with("minecraft:") {
                    issues.add("unmapped structure", &key);
                }
                data.insert(key, v);
                continue;
            };
            if start.is_some_and(|s| text(s, "id") == "INVALID" && s.len() == 1)
                || matches!(&v,Tag::LongArray(a) if a.is_empty())
            {
                continue;
            }
            let id = mappings.entry(key.clone()).or_insert(id).clone();
            if data.contains_key(&id) {
                issues.add("structure key collision", &key);
                data.insert(key, v);
                continue;
            }
            if let Tag::Compound(s) = &mut v
                && text(s, "id") != "INVALID"
            {
                s.insert("id".into(), id.clone().into());
            }
            data.insert(id, v);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn village_piece_selects_start_and_reference() {
        let Tag::Compound(mut c)=ferrite_nbt::snbt::parse(r#"{structures:{starts:{village:{id:"minecraft:village",Children:[{pool_element:{location:"minecraft:village/desert/streets"}}]},mineshaft:{id:INVALID}},References:{village:[L;12L],monument:[L;]}}}"#).unwrap() else{panic!()};
        upgrade(&mut c, &mut Issues::default());
        let Tag::Compound(st) = &c["structures"] else {
            panic!()
        };
        for field in ["starts", "References"] {
            let Tag::Compound(entries) = &st[field] else {
                panic!()
            };
            assert_eq!(entries.len(), 1);
            assert!(entries.contains_key("minecraft:village_desert"));
        }
    }
}
