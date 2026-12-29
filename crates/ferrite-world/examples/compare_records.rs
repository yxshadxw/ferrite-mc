//! Compare converted records with the official converter's answers.
//!
//! `cargo run --example compare_records -- vanilla/rec.out ...`, where every line holds
//! `type<TAB>data version<TAB>input<TAB>official result` from `tools/world_upgrade/FixRecords.java`.
use ferrite_nbt::{List, Tag, snbt};
use std::collections::BTreeMap;

fn short(t: &Tag) -> String {
    let s = snbt::format(t).replace("minecraft:", "");
    s.chars().take(400).collect()
}
/// The official converter leaves many retired keys in place, so an old key that is missing here
/// only counts when its value was changed.
fn diff(
    path: &str,
    ours: &Tag,
    theirs: &Tag,
    input: Option<&Tag>,
    out: &mut Vec<(String, String)>,
) {
    match (ours, theirs) {
        (Tag::Compound(a), Tag::Compound(b)) => {
            let old = |k: &str| match input {
                Some(Tag::Compound(c)) => c.get(k),
                _ => None,
            };
            for (k, x) in a {
                match b.get(k) {
                    Some(y) => diff(&format!("{path}.{k}"), x, y, old(k), out),
                    None => out.push((format!("{path}.{k} extra"), short(x))),
                }
            }
            for (k, y) in b {
                if !a.contains_key(k) && old(k) != Some(y) {
                    out.push((format!("{path}.{k} missing"), short(y)));
                }
            }
        }
        (Tag::List(List::Compound(a)), Tag::List(List::Compound(b))) if a.len() == b.len() => {
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                let old = match input {
                    Some(Tag::List(List::Compound(c))) => c.get(i).cloned().map(Tag::Compound),
                    _ => None,
                };
                let (x, y) = (Tag::Compound(x.clone()), Tag::Compound(y.clone()));
                diff(&format!("{path}[]"), &x, &y, old.as_ref(), out);
            }
        }
        (Tag::List(List::String(a)), Tag::List(List::String(b)))
            if path.ends_with("hidden_components") =>
        {
            let (mut a, mut b) = (a.clone(), b.clone());
            a.sort();
            b.sort();
            if a != b {
                out.push((path.into(), format!("{a:?} != {b:?}")));
            }
        }
        (Tag::List(_), Tag::List(_)) if snbt::format(ours) == snbt::format(theirs) => {}
        _ if ours == theirs => {}
        (Tag::List(List::Float(a)), Tag::List(List::Double(b)))
            if a.iter().map(|n| f64::from(*n)).eq(b.iter().copied()) => {}
        _ => out.push((path.into(), format!("{} != {}", short(ours), short(theirs)))),
    }
}
/// Ids that a world of an earlier version cannot contain. Such inputs say nothing about real data.
const SINCE: &[(i32, &[&str])] = &[
    (
        1901,
        &[
            "cat",
            "fox",
            "panda",
            "wandering_trader",
            "trader_llama",
            "ravager",
            "campfire",
            "suspicious_stew",
            "barrel",
            "lectern",
            "bell",
            "crossbow",
            "jigsaw",
            "smoker",
            "blast_furnace",
            "oak_sign",
            "pillager",
        ],
    ),
    (2225, &["bee", "beehive", "bee_nest"]),
    (
        2566,
        &[
            "zombified_piglin",
            "strider",
            "hoglin",
            "piglin",
            "zoglin",
            "soul_campfire",
        ],
    ),
    (
        2724,
        &[
            "goat",
            "axolotl",
            "glow_squid",
            "glow_item_frame",
            "marker",
            "axolotl_bucket",
            "sculk_sensor",
            "bundle",
            "sculk_catalyst",
        ],
    ),
    (
        3105,
        &[
            "chest_boat",
            "allay",
            "frog",
            "tadpole",
            "warden",
            "goat_horn",
            "tadpole_bucket",
        ],
    ),
    (3218, &["camel", "chiseled_bookshelf"]),
    (
        3337,
        &[
            "sniffer",
            "text_display",
            "block_display",
            "item_display",
            "interaction",
            "decorated_pot",
            "suspicious_sand",
            "hanging_sign",
        ],
    ),
    (3463, &["suspicious_gravel", "brushable_block"]),
    (4080, &["creaking"]),
    (4435, &["happy_ghast", "copper_golem"]),
    (
        3837,
        &[
            "breeze",
            "vault",
            "trial_spawner",
            "armadillo",
            "wind_charge",
            "bogged",
        ],
    ),
];
/// Keys of each period, for inputs that mix two of them.
const FIELDS: &[(i32, i32, &[&str])] = &[
    (1952, 9999, &["VillagerData"]),
    (
        0,
        2566,
        &[
            "UUIDMost",
            "OwnerUUIDMost",
            "OwnerUUID",
            "TargetMost",
            "TrustedUUIDs",
        ],
    ),
    (3463, 9999, &["sherds"]),
    (3337, 3463, &["shards"]),
    (3105, 9999, &["filtered_pages", "variant"]),
    (3578, 9999, &["custom_potion_effects", "effects"]),
    (
        0,
        3578,
        &["CustomPotionEffects", "Effects", "ActiveEffects"],
    ),
];
fn dated(t: &Tag, v: i32) -> bool {
    match t {
        Tag::Compound(c) => c.iter().all(|(k, x)| {
            // Fields that moved together with their owner.
            let id = snbt::format(c.get("id").unwrap_or(&Tag::Byte(0)));
            if v < 3698 && k == "item" && id.contains("arrow")
                || v >= 3698 && k == "Trident"
                || v >= 2566 && k == "Potion" && matches!(x, Tag::Compound(_))
                || v >= 2566
                    && (k == "Owner" || k == "SkullOwner")
                    && matches!(x, Tag::Compound(o) if matches!(o.get("Id"), Some(Tag::String(_))))
                || k == "block_state" && id.contains("tnt") && v < 3698
            {
                return false;
            }
            let known = match x {
                Tag::String(s) if k == "id" => {
                    let id = s.strip_prefix("minecraft:").unwrap_or(s);
                    (id != "zombie_pigman" || v < 2566)
                        && SINCE.iter().all(|(at, ids)| v >= *at || !ids.contains(&id))
                }
                Tag::IntArray(_) if v < 2566 => !matches!(
                    k.as_str(),
                    "UUID" | "Owner" | "Target" | "AngryAt" | "ConversionPlayer"
                ),
                _ => true,
            };
            known
                && FIELDS
                    .iter()
                    .all(|(lo, hi, keys)| (*lo..*hi).contains(&v) || !keys.contains(&k.as_str()))
                && !old_spawn(k, x, v)
                && dated(x, v)
        }),
        Tag::List(List::Compound(l)) => l.iter().all(|c| dated(&Tag::Compound(c.clone()), v)),
        Tag::String(s) if v >= 2566 => !matches!(
            s.trim_start_matches("minecraft:"),
            "generic.attackDamage"
                | "horse.jumpStrength"
                | "generic.maxHealth"
                | "generic.followRange"
                | "generic.movementSpeed"
        ),
        _ => true,
    }
}
fn old_spawn(k: &str, x: &Tag, v: i32) -> bool {
    v >= 2860 && k == "SpawnData" && matches!(x, Tag::Compound(c) if !c.contains_key("entity"))
}
/// Differences that were checked by hand and kept.
fn accepted(path: &str) -> bool {
    [
        // The official converter leaves the steps in between behind.
        ".saddle missing",
        ".body_armor_item missing",
        ".body_armor_drop_chance missing",
        // It also keeps the JSON quotes in a container key, so the old key no longer opens it.
        "lock.components.minecraft:custom_name",
        ".HandItems missing",
        ".ArmorItems missing",
        // Items it forgets to convert would load with a count of one and no data.
        ".Item.count extra",
        ".SelectedItem.count extra",
        ".components missing {}",
        "chiseled_bookshelf\"",
        // It skips the riders of a few vehicles.
        ".Passengers[].drop_chances extra {saddle:2.0f}",
        ".Passengers[].equipment extra {saddle:{id:\"saddle\",count:1}}",
        // It writes these in a form that the game cannot read back.
        ".Trusted [[I;0,1,0,2]] != [{UUIDLeast:2L,UUIDMost:1L}]",
    ]
    .iter()
    .any(|s| path.ends_with(s))
}
type Group = (usize, Vec<String>, String);
fn main() {
    let mut groups: BTreeMap<(String, String), Group> = BTreeMap::new();
    let (mut total, mut wrong, mut skipped) = (0, 0, 0);
    let mut files: Vec<_> = std::env::args().skip(1).collect();
    // Print the agreeing records instead, to pick regression cases from.
    let cases = files.first().is_some_and(|f| f == "--cases");
    if cases {
        files.remove(0);
    }
    for file in files {
        for line in std::fs::read_to_string(&file).expect("record file").lines() {
            let cells: Vec<_> = line.split('\t').collect();
            let [kind, version, input, official] = cells[..] else {
                continue;
            };
            let (Ok(version), Ok(old), Ok(official)) =
                (version.parse(), snbt::parse(input), snbt::parse(official))
            else {
                skipped += 1;
                continue;
            };
            let Some(ours) = ferrite_world::upgrade::convert_record(kind, old.clone(), version)
            else {
                skipped += 1;
                continue;
            };
            if !dated(&old, version) {
                skipped += 1;
                continue;
            }
            total += 1;
            let mut found = vec![];
            diff("", &ours, &official, Some(&old), &mut found);
            found
                .retain(|(path, detail)| !accepted(path) && !accepted(&format!("{path} {detail}")));
            wrong += usize::from(!found.is_empty());
            if cases && found.is_empty() {
                println!("{kind}\t{version}\t{input}\t{}", snbt::format(&ours));
            }
            for (path, detail) in found {
                let g = groups
                    .entry((kind.into(), path))
                    .or_insert_with(|| (0, vec![], format!("{detail}\n      in {}", short(&old))));
                g.0 += 1;
                if g.1.last().map(String::as_str) != Some(&version.to_string()) {
                    g.1.push(version.to_string());
                }
            }
        }
    }
    if cases {
        return;
    }
    let mut groups: Vec<_> = groups.into_iter().collect();
    groups.sort_by_key(|(_, g)| std::cmp::Reverse(g.0));
    for ((kind, path), (n, versions, sample)) in groups.iter().take(60) {
        println!(
            "{n:6} {kind} {path} ({}..{})\n      {sample}",
            versions.first().map_or("", String::as_str),
            versions.iter().max().map_or("", String::as_str)
        );
    }
    println!(
        "{total} records, {wrong} differ in {} places, {skipped} skipped",
        groups.len()
    );
}
