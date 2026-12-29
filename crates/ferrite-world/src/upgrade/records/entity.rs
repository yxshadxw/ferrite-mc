//! Entities, including players and entities stored in items or spawners.
use super::{attribute, effect, item, message, state, value::*, visit_children};
use crate::upgrade::fixes::Issues;
use ferrite_nbt::{Compound, List, Tag};

const WOODS: [&str; 10] = [
    "oak", "spruce", "birch", "jungle", "acacia", "cherry", "dark_oak", "pale_oak", "mangrove",
    "bamboo",
];
const DYES: [&str; 11] = [
    "tabby",
    "black",
    "red",
    "siamese",
    "british_shorthair",
    "calico",
    "persian",
    "ragdoll",
    "white",
    "jellie",
    "all_black",
];

pub fn entity(c: &mut Compound, v: i32, issues: &mut Issues) {
    let full = text(c, "id").to_owned();
    if full.contains(':') && !full.starts_with("minecraft:") {
        issues.add("custom id", &full);
        return;
    }
    let id = path(&full).to_owned();
    ids(c, &id, v);
    // Legacy projectile and mount layouts have to be read before their items are converted.
    before(c, &id, v);
    visit_children(c, v, issues);
    after(c, &id, v);
    equipment(c, &id, v);
}
fn ids(c: &mut Compound, id: &str, v: i32) {
    if v >= 2566 {
        return;
    }
    join_uuid(c, "UUIDMost", "UUIDLeast", "UUID");
    join_uuid(c, "LoveCauseMost", "LoveCauseLeast", "LoveCause");
    join_uuid(
        c,
        "ConversionPlayerMost",
        "ConversionPlayerLeast",
        "ConversionPlayer",
    );
    if let Some(l) = compound_mut(c, "Leash") {
        join_uuid(l, "UUIDMost", "UUIDLeast", "UUID");
    }
    match id {
        "item" => {
            nested_uuid(c, "Owner", "Owner");
            nested_uuid(c, "Thrower", "Thrower");
        }
        "snowball" | "egg" | "ender_pearl" | "experience_bottle" | "potion" => {
            nested_uuid(c, "owner", "Owner");
        }
        "arrow" | "spectral_arrow" | "trident" | "area_effect_cloud" | "evoker_fangs" => {
            join_uuid(c, "OwnerUUIDMost", "OwnerUUIDLeast", "Owner");
        }
        "shulker_bullet" => {
            nested_uuid(c, "Owner", "Owner");
            nested_uuid(c, "Target", "Target");
        }
        "llama_spit" => {
            if let Some(mut o) = take_compound(c, "Owner") {
                join_uuid(&mut o, "OwnerUUIDMost", "OwnerUUIDLeast", "id");
                if let Some(id) = o.shift_remove("id") {
                    c.insert("Owner".into(), id);
                }
            }
        }
        "bee" | "zombified_piglin" | "zombie_pigman" => text_uuid(c, "HurtBy", "HurtBy"),
        "fox" => {
            if let Some(list) = take_entries(c, "TrustedUUIDs") {
                let ids: Vec<_> = list
                    .into_iter()
                    .filter_map(|mut u| {
                        join_uuid(&mut u, "UUIDMost", "UUIDLeast", "id");
                        match u.shift_remove("id") {
                            Some(Tag::IntArray(v)) => Some(v),
                            _ => None,
                        }
                    })
                    .collect();
                c.insert("Trusted".into(), Tag::List(List::IntArray(ids)));
            }
        }
        "wolf" | "cat" | "parrot" | "horse" | "donkey" | "mule" | "llama" | "trader_llama"
        | "skeleton_horse" | "zombie_horse" => text_uuid(c, "OwnerUUID", "Owner"),
        "ocelot" if v < 1952 => text_uuid(c, "OwnerUUID", "Owner"),
        "villager" | "zombie_villager" => {
            for g in entries_mut(c, "Gossips") {
                join_uuid(g, "TargetMost", "TargetLeast", "Target");
            }
        }
        _ => {}
    }
    if let Some(brain) = compound_mut(c, "Brain")
        && let Some(memories) = compound_mut(brain, "memories")
    {
        for (_, m) in memories.iter_mut() {
            let old = std::mem::replace(m, Tag::Byte(0));
            *m = make([("value", old)]).into();
        }
    }
    if id == "shulker"
        && let Some(Tag::List(List::Float(r))) = c.get_mut("Rotation")
        && let Some(yaw) = r.first_mut()
    {
        *yaw -= 180.;
    }
}
fn before(c: &mut Compound, id: &str, v: i32) {
    if v < 2566 && id == "potion" {
        rename(c, "Potion", "Item");
    }
    if v < 2724 && matches!(id, "arrow" | "spectral_arrow" | "trident") && !c.contains_key("pickup")
    {
        let player = !c.contains_key("player") || flag(c, "player");
        c.insert("pickup".into(), Tag::Byte(i8::from(player)));
    }
    if v < 3698 {
        let stack = |id: &str| make([("id", minecraft(id).into()), ("Count", Tag::Byte(1))]);
        match id {
            "arrow" => {
                let mut tag = Compound::new();
                let potion = path(text(c, "Potion")).to_owned();
                for (from, to) in [
                    ("Potion", "Potion"),
                    ("Color", "CustomPotionColor"),
                    ("CustomPotionEffects", "CustomPotionEffects"),
                    ("custom_potion_effects", "custom_potion_effects"),
                ] {
                    if let Some(v) = c.shift_remove(from) {
                        tag.insert(to.into(), v);
                    }
                }
                let plain = potion.is_empty() || potion == "empty";
                let mut item = stack(if plain { "arrow" } else { "tipped_arrow" });
                if !tag.is_empty() {
                    item.insert("tag".into(), tag.into());
                }
                c.entry("item".into()).or_insert(item.into());
            }
            "spectral_arrow" => {
                c.entry("item".into())
                    .or_insert(stack("spectral_arrow").into());
            }
            "trident" => {
                rename(c, "Trident", "item");
            }
            "tnt" => {
                rename(c, "Fuse", "fuse");
                c.entry("block_state".into())
                    .or_insert(make([("Name", "minecraft:tnt".into())]).into());
            }
            _ => {}
        }
    }
}
fn after(c: &mut Compound, id: &str, v: i32) {
    if v < 3578 {
        if let Some(list) = c.get("ActiveEffects")
            && matches!(list, Tag::List(_))
        {
            for e in entries_mut(c, "ActiveEffects") {
                effect::effect(e, v);
            }
            rename(c, "ActiveEffects", "active_effects");
        }
        if id == "mooshroom"
            && let Some(n) = get_int(c, "EffectId")
        {
            let time = get_int(c, "EffectDuration").unwrap_or(160);
            c.shift_remove("EffectId");
            c.shift_remove("EffectDuration");
            if let Some(name) = effect::name(n) {
                let e = make([("id", minecraft(name).into()), ("duration", time.into())]);
                c.insert("stew_effects".into(), compounds(vec![e]));
            }
        }
    }
    attribute::entity(c, v);
    if v < 3837 {
        position(c, "Leash", "leash");
        rename(c, "Leash", "leash");
        for (from, to) in [
            ("HivePos", "hive_pos"),
            ("FlowerPos", "flower_pos"),
            ("WanderTarget", "wander_target"),
            ("PatrolTarget", "patrol_target"),
            ("BeamTarget", "beam_target"),
        ] {
            position(c, from, to);
        }
    }
    if v < 4325 {
        if id != "player" {
            message::field(c, "CustomName");
        }
        if let Some(d) = get_float(c, "FallDistance") {
            c.shift_remove("FallDistance");
            c.insert("fall_distance".into(), d.into());
        }
    }
    match id {
        "zombie_pigman" if v < 2566 => {
            c.insert("id".into(), "minecraft:zombified_piglin".into());
        }
        "villager" | "zombie_villager" => villager(c, id, v),
        "cat" | "ocelot" if v < 3105 => cat(c, id, v),
        "wolf" if v < 3837 => wolf(c),
        "warden" if v < 4080 => follow_range(c, 16., 24.),
        "goat" if v < 3105 => {
            for k in ["HasLeftHorn", "HasRightHorn"] {
                c.entry(k.into()).or_insert(true.into());
            }
        }
        "salmon" if v < 4082 => {
            c.entry("type".into()).or_insert("medium".into());
        }
        "turtle" if v < 4325 => {
            flat_position(c, ["HomePosX", "HomePosY", "HomePosZ"], "home_pos");
            rename(c, "HasEgg", "has_egg");
            for k in ["TravelPosX", "TravelPosY", "TravelPosZ"] {
                c.shift_remove(k);
            }
        }
        "phantom" if v < 4325 => {
            flat_position(c, ["AX", "AY", "AZ"], "anchor_pos");
            rename(c, "Size", "size");
        }
        "vex" if v < 4325 => {
            flat_position(c, ["BoundX", "BoundY", "BoundZ"], "bound_pos");
            rename(c, "LifeTicks", "life_ticks");
        }
        "potion" if v < 4325 => {
            let lingering =
                compound_mut(c, "Item").is_some_and(|i| path(text(i, "id")) == "lingering_potion");
            let new = if lingering {
                "lingering_potion"
            } else {
                "splash_potion"
            };
            c.insert("id".into(), minecraft(new).into());
        }
        "area_effect_cloud" => cloud(c, v),
        "boat" | "chest_boat" if v < 4080 => boat(c, id),
        "tnt_minecart" if v < 4189 => rename(c, "TNTFuse", "fuse"),
        "command_block_minecart" if v < 4325 => message::field(c, "LastOutput"),
        "text_display" if v < 4325 => message::field(c, "text"),
        "painting" | "item_frame" | "glow_item_frame" | "leash_knot" => {
            if id == "painting" && v < 3105 {
                renames(c, &[("Motive", "variant"), ("Facing", "facing")]);
            }
            if v < 4325 {
                flat_position(c, ["TileX", "TileY", "TileZ"], "block_pos");
            }
        }
        "spawner_minecart" if v < 2860 => super::block_entity::spawner(c),
        "chest_minecart" | "hopper_minecart" if v < 1952 => super::block_entity::loot_table(c),
        _ => {}
    }
}
fn cloud(c: &mut Compound, v: i32) {
    if v < 3837 {
        if let Some(p) = item::potion_contents(c, "Color", "Effects", v) {
            c.insert("potion_contents".into(), p.into());
        }
        if let Some(Tag::String(s)) = c.get("Particle") {
            let p = particle(s, v);
            c.shift_remove("Particle");
            if let Some(p) = p {
                c.insert("custom_particle".into(), p.into());
            }
        }
    }
    if v < 4325 {
        c.entry("potion_duration_scale".into())
            .or_insert(Tag::Float(0.25));
    }
    if v < 4400 {
        rename(c, "Particle", "custom_particle");
    }
}
/// The command form of a particle, such as `dust 1.0 0.5 0.0 1.0`.
fn particle(s: &str, v: i32) -> Option<Compound> {
    let (id, args) = s.split_once(' ').unwrap_or((s, ""));
    let mut out = make([("type", minecraft(id).into())]);
    let numbers: Vec<f64> = args.split(' ').filter_map(|n| n.parse().ok()).collect();
    let list = |n: &[f64]| Tag::List(List::Float(n.iter().map(|n| *n as f32).collect()));
    match path(id) {
        "block" | "falling_dust" | "block_marker" | "dust_pillar" => {
            let (name, props) = args.split_once('[').unwrap_or((args, ""));
            let mut state = make([("Name", minecraft(name).into())]);
            let props: Compound = props
                .trim_end_matches(']')
                .split(',')
                .filter_map(|p| p.split_once('='))
                .map(|(k, v)| (k.into(), v.into()))
                .collect();
            if !props.is_empty() {
                state.insert("Properties".into(), props.into());
            }
            state::block_state(&mut state, v);
            out.insert("block_state".into(), state.into());
        }
        "item" => {
            let split = args.find('{').unwrap_or(args.len());
            let mut stack = make([
                ("id", minecraft(&args[..split]).into()),
                ("Count", Tag::Byte(1)),
            ]);
            if let Ok(tag @ Tag::Compound(_)) = ferrite_nbt::snbt::parse(&args[split..]) {
                stack.insert("tag".into(), tag);
            }
            item::stack(&mut stack, v, &mut Issues::default());
            out.insert("item".into(), stack.into());
        }
        "dust" if numbers.len() >= 4 => {
            out.insert("color".into(), list(&numbers[..3]));
            out.insert("scale".into(), Tag::Float(numbers[3] as f32));
        }
        "dust_color_transition" if numbers.len() >= 7 => {
            out.insert("from_color".into(), list(&numbers[..3]));
            out.insert("scale".into(), Tag::Float(numbers[3] as f32));
            out.insert("to_color".into(), list(&numbers[4..7]));
        }
        "sculk_charge" => {
            out.insert(
                "roll".into(),
                Tag::Float(numbers.first().copied().unwrap_or(0.) as f32),
            );
        }
        "shriek" => {
            out.insert(
                "delay".into(),
                Tag::Int(numbers.first().copied().unwrap_or(0.) as i32),
            );
        }
        "vibration" if numbers.len() >= 4 => {
            let pos = numbers[..3].iter().map(|n| n.floor() as i32).collect();
            out.insert(
                "destination".into(),
                make([
                    ("type", "minecraft:block".into()),
                    ("pos", Tag::IntArray(pos)),
                ])
                .into(),
            );
            out.insert("arrival_in_ticks".into(), Tag::Int(numbers[3] as i32));
        }
        _ => {}
    }
    Some(out)
}
fn boat(c: &mut Compound, id: &str) {
    let wood = c
        .shift_remove("Type")
        .and_then(|t| match t {
            Tag::String(s) => WOODS.into_iter().find(|w| *w == s),
            _ => None,
        })
        .unwrap_or("oak");
    let hull = if wood == "bamboo" { "raft" } else { "boat" };
    let chest = if id == "chest_boat" { "chest_" } else { "" };
    c.insert(
        "id".into(),
        format!("minecraft:{wood}_{chest}{hull}").into(),
    );
}
/// Saved base values follow the defaults that the game changed.
fn follow_range(c: &mut Compound, from: f64, to: f64) {
    for a in entries_mut(c, "attributes") {
        if path(text(a, "id")) == "follow_range" && get_float(a, "base") == Some(from) {
            a.insert("base".into(), Tag::Double(to));
        }
    }
}
fn wolf(c: &mut Compound) {
    let mut doubled = false;
    for a in entries_mut(c, "attributes") {
        if path(text(a, "id")) == "max_health" && get_float(a, "base") == Some(20.) {
            a.insert("base".into(), Tag::Double(40.));
            doubled = true;
        }
    }
    if doubled && let Some(h) = get_float(c, "Health") {
        c.insert("Health".into(), Tag::Float(h as f32 * 2.));
    }
}
fn cat(c: &mut Compound, id: &str, v: i32) {
    let kind = get_int(c, "CatType");
    if id == "ocelot" {
        let Some(kind @ 1..=3) = kind.filter(|_| v < 1952) else {
            return;
        };
        c.insert("id".into(), "minecraft:cat".into());
        c.insert("CatType".into(), kind.into());
    }
    let Some(kind) = kind else {
        return;
    };
    c.shift_remove("CatType");
    let name = DYES.get(kind as usize).copied().unwrap_or("tabby");
    c.insert("variant".into(), minecraft(name).into());
}
fn villager(c: &mut Compound, id: &str, v: i32) {
    if v < 1952 && !c.contains_key("VillagerData") {
        let job = get_int(c, "Profession").unwrap_or(0);
        let career = get_int(c, "Career").unwrap_or(0);
        let level = get_int(c, "CareerLevel").unwrap_or(1);
        for k in ["Profession", "Career", "CareerLevel"] {
            c.shift_remove(k);
        }
        let name = match (job, career) {
            (0, 2) => "fisherman",
            (0, 3) => "shepherd",
            (0, 4) => "fletcher",
            (0, _) => "farmer",
            (1, 2) => "cartographer",
            (1, _) => "librarian",
            (2, _) => "cleric",
            (3, 2) => "weaponsmith",
            (3, 3) => "toolsmith",
            (3, _) => "armorer",
            (4, 2) => "leatherworker",
            (4, _) => "butcher",
            (5, _) => "nitwit",
            _ => "none",
        };
        c.insert(
            "VillagerData".into(),
            make([
                ("type", "minecraft:plains".into()),
                ("profession", minecraft(name).into()),
                ("level", level.into()),
            ])
            .into(),
        );
    }
    if v < 1957 {
        let trades = compound_mut(c, "Offers").map_or(0, |o| entries(o, "Recipes").len());
        let mut level = 0;
        if let Some(d) = compound_mut(c, "VillagerData") {
            level = get_int(d, "level").unwrap_or(0);
            if matches!(level, 0 | 1) && trades > 0 {
                level = (trades as i32 / 2).clamp(1, 5);
                d.insert("level".into(), level.into());
            }
        }
        if !c.contains_key("Xp") {
            let xp = [0, 10, 50, 100, 150][(level.clamp(1, 5) - 1) as usize];
            c.insert("Xp".into(), xp.into());
        }
    }
    if v < 3837
        && let Some(o) = compound_mut(c, "Offers")
    {
        for r in entries_mut(o, "Recipes") {
            if compound_mut(r, "buyB").is_some_and(|b| {
                matches!(path(text(b, "id")), "air") || get_int(b, "count") == Some(0)
            }) {
                r.shift_remove("buyB");
            }
        }
    }
    if v < 4080 && id == "villager" {
        follow_range(c, 48., 16.);
    }
    if v < 4786 {
        c.insert("VillagerDataFinalized".into(), true.into());
    }
}
fn equipment(c: &mut Compound, id: &str, v: i32) {
    if v >= 4325 {
        return;
    }
    let horse = matches!(
        id,
        "horse" | "donkey" | "mule" | "llama" | "trader_llama" | "skeleton_horse" | "zombie_horse"
    );
    if v < 3837 && horse {
        let key = if id.ends_with("llama") {
            "DecorItem"
        } else {
            "ArmorItem"
        };
        if let Some(armor) = c.shift_remove(key) {
            c.insert("body_armor_item".into(), armor);
            c.insert("body_armor_drop_chance".into(), Tag::Float(2.));
        }
        if matches!(id, "donkey" | "mule" | "llama" | "trader_llama") {
            for i in entries_mut(c, "Items") {
                if let Some(Tag::Byte(slot)) = i.get("Slot") {
                    let slot = slot - 2;
                    i.insert("Slot".into(), Tag::Byte(slot));
                }
            }
        }
    }
    let mut slots = Compound::new();
    let mut chances = Compound::new();
    for (key, odds, names) in [
        (
            "ArmorItems",
            "ArmorDropChances",
            &["feet", "legs", "chest", "head"][..],
        ),
        ("HandItems", "HandDropChances", &["mainhand", "offhand"][..]),
    ] {
        if let Some(items) = take_entries(c, key) {
            for (name, item) in names.iter().zip(items) {
                if !item.is_empty() {
                    slots.insert((*name).into(), item.into());
                }
            }
        }
        if let Some(Tag::List(list)) = c.get(odds) {
            if let List::Float(odds) = list {
                for (name, chance) in names.iter().zip(odds) {
                    if *chance != 0.085 {
                        chances.insert((*name).into(), Tag::Float(*chance));
                    }
                }
            }
            c.shift_remove(odds);
        }
    }
    if let Some(armor) = take_compound(c, "body_armor_item")
        && !armor.is_empty()
    {
        slots.insert("body".into(), armor.into());
    }
    if let Some(chance) = c.shift_remove("body_armor_drop_chance") {
        chances.insert("body".into(), chance);
    }
    let saddle = if matches!(id, "pig" | "strider") {
        let on = flag(c, "Saddle");
        c.shift_remove("Saddle");
        on.then(|| make([("id", "minecraft:saddle".into()), ("count", 1.into())]))
    } else if horse {
        take_compound(c, "SaddleItem").filter(|i| !i.is_empty())
    } else {
        None
    };
    if let Some(saddle) = saddle {
        slots.insert("saddle".into(), saddle.into());
        chances.insert("saddle".into(), Tag::Float(2.));
    }
    if !slots.is_empty() {
        c.insert("equipment".into(), slots.into());
    }
    if !chances.is_empty() {
        c.insert("drop_chances".into(), chances.into());
    }
}

pub fn dimension(n: i32) -> Option<&'static str> {
    Some(match n {
        -1 => "minecraft:the_nether",
        0 => "minecraft:overworld",
        1 => "minecraft:the_end",
        _ => return None,
    })
}
pub fn player(c: &mut Compound, v: i32, issues: &mut Issues) {
    if v < 2566 {
        join_uuid(c, "UUIDMost", "UUIDLeast", "UUID");
        for k in ["Dimension", "SpawnDimension"] {
            if let Some(name) = get_int(c, k).and_then(dimension) {
                c.insert(k.into(), name.into());
            }
        }
        if let Some(vehicle) = compound_mut(c, "RootVehicle") {
            join_uuid(vehicle, "AttachMost", "AttachLeast", "Attach");
        }
        if let Some(brain) = compound_mut(c, "Brain")
            && let Some(memories) = compound_mut(brain, "memories")
        {
            for (_, m) in memories.iter_mut() {
                let old = std::mem::replace(m, Tag::Byte(0));
                *m = make([("value", old)]).into();
            }
        }
    }
    if let Some(vehicle) = compound_mut(c, "RootVehicle")
        && let Some(e) = compound_mut(vehicle, "Entity")
    {
        entity(e, v, issues);
    }
    let vehicle = c.shift_remove("RootVehicle");
    visit_children(c, v, issues);
    if let Some(vehicle) = vehicle {
        c.insert("RootVehicle".into(), vehicle);
    }
    after(c, "player", v);
    super::progress::recipe_book(c, v);
    if v < 4325 {
        if let Some(pos) = xyz(c, ["SpawnX", "SpawnY", "SpawnZ"]) {
            let dimension = match text(c, "SpawnDimension") {
                "" => "minecraft:overworld",
                s => s,
            };
            let mut spawn = make([
                ("pos", pos),
                ("dimension", dimension.into()),
                (
                    "yaw",
                    Tag::Float(get_float(c, "SpawnAngle").unwrap_or(0.) as f32),
                ),
                ("pitch", Tag::Float(0.)),
            ]);
            if let Some(forced) = c.shift_remove("SpawnForced") {
                spawn.insert("forced".into(), forced);
            }
            c.insert("respawn".into(), spawn.into());
            for k in ["SpawnX", "SpawnY", "SpawnZ", "SpawnAngle", "SpawnDimension"] {
                c.shift_remove(k);
            }
        }
        let mut slots = Compound::new();
        if let Some(items) = take_entries(c, "Inventory") {
            let mut rest = vec![];
            for mut i in items {
                let name = match get_int(&i, "Slot") {
                    Some(100) => "feet",
                    Some(101) => "legs",
                    Some(102) => "chest",
                    Some(103) => "head",
                    Some(-106) => "offhand",
                    _ => {
                        rest.push(i);
                        continue;
                    }
                };
                i.shift_remove("Slot");
                slots.insert(name.into(), i.into());
            }
            c.insert("Inventory".into(), compounds(rest));
        }
        c.insert("equipment".into(), slots.into());
        if let Some(p) = compound_mut(c, "enteredNetherPosition") {
            let pos = ["x", "y", "z"].map(|k| get_float(p, k).unwrap_or(0.));
            c.shift_remove("enteredNetherPosition");
            c.insert(
                "entered_nether_pos".into(),
                Tag::List(List::Double(pos.to_vec())),
            );
        }
    }
    if v < 4671
        && let Some(r) = compound_mut(c, "respawn")
        && let Some(angle) = r.shift_remove("angle")
    {
        r.insert("yaw".into(), angle);
        r.insert("pitch".into(), Tag::Float(0.));
    }
}
