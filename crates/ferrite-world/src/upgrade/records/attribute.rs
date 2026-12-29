//! Attribute names, and modifiers keyed by UUID before 1.21.
use super::value::*;
use ferrite_nbt::{Compound, Tag};

pub fn name(id: &str, v: i32) -> String {
    let mut out = match id {
        "generic.maxHealth" => "generic.max_health",
        "Max Health" => "generic.max_health",
        "zombie.spawnReinforcements" => "zombie.spawn_reinforcements",
        "Spawn Reinforcements Chance" => "zombie.spawn_reinforcements",
        "horse.jumpStrength" => "horse.jump_strength",
        "Jump Strength" => "horse.jump_strength",
        "generic.followRange" => "generic.follow_range",
        "Follow Range" => "generic.follow_range",
        "generic.knockbackResistance" => "generic.knockback_resistance",
        "Knockback Resistance" => "generic.knockback_resistance",
        "generic.movementSpeed" => "generic.movement_speed",
        "Movement Speed" => "generic.movement_speed",
        "generic.flyingSpeed" => "generic.flying_speed",
        "Flying Speed" => "generic.flying_speed",
        "generic.attackDamage" => "generic.attack_damage",
        "generic.attackKnockback" => "generic.attack_knockback",
        "generic.attackSpeed" => "generic.attack_speed",
        "generic.armorToughness" => "generic.armor_toughness",
        _ => id,
    };
    if v >= 2566 {
        out = id;
    }
    let bare = path(out);
    if v < 4080 {
        for prefix in ["generic.", "player.", "zombie.", "horse."] {
            if let Some(rest) = bare.strip_prefix(prefix) {
                return minecraft(rest);
            }
        }
    }
    minecraft(out)
}
const KNOWN: &[(&str, &str)] = &[
    (
        "736565d2-e1a7-403d-a3f8-1aeb3e302542",
        "creative_mode_block_range",
    ),
    (
        "98491ef6-97b1-4584-ae82-71a8cc85cf73",
        "creative_mode_entity_range",
    ),
    ("91aeaa56-376b-4498-935b-2f7f68070635", "effect.speed"),
    ("7107de5e-7ce8-4030-940e-514c1f160890", "effect.slowness"),
    ("af8b6e3f-3328-4c0a-aa36-5ba2bb9dbef3", "effect.haste"),
    (
        "55fced67-e92a-486e-9800-b47f202c4386",
        "effect.mining_fatigue",
    ),
    ("648d7064-6a60-4f59-8abe-c2c23a6dd7a9", "effect.strength"),
    ("c0105bf3-aef8-46b0-9ebc-92943757ccbe", "effect.jump_boost"),
    ("22653b89-116e-49dc-9b6b-9971489b5be5", "effect.weakness"),
    (
        "5d6f0ba2-1186-46ac-b896-c61c5cee99cc",
        "effect.health_boost",
    ),
    ("eae29cf0-701e-4ed6-883a-96f798f3dab5", "effect.absorption"),
    ("03c3c89d-7037-4b42-869f-b146bcb64d2e", "effect.luck"),
    ("cc5af142-2bd2-4215-b636-2605aed11727", "effect.unluck"),
    ("6555be74-63b3-41f1-a245-77833b3c2562", "evil"),
    ("1eaf83ff-7207-4596-b37a-d7a07b3ec4ce", "powder_snow"),
    ("662a6b8d-da3e-4c1c-8813-96ea6097278d", "sprinting"),
    ("020e0dfb-87ae-4653-9556-831010e291a0", "attacking"),
    ("49455a49-7ec5-45ba-b886-3b90b23a1718", "attacking"),
    ("766bfa64-11f3-11ea-8d71-362b9e155667", "baby"),
    ("b9766b59-9566-4402-bc1f-2ee2a276d836", "baby"),
    ("7e0292f2-9434-48d5-a29f-9583af7df27f", "covered"),
    ("9e362924-01de-4ddd-a2b2-d0f7a405a174", "suffocating"),
    ("5cd17e52-a79a-43d3-a529-90fde04b181e", "drinking"),
    ("845db27c-c624-495f-8c9f-6020a9a58b6b", "armor.boots"),
    ("d8499b04-0e66-4726-ab29-64469d734e0d", "armor.leggings"),
    ("9f3d476d-c118-4544-8365-64846904b48e", "armor.chestplate"),
    ("2ad3f246-fee1-4e67-b886-69fd380bb150", "armor.helmet"),
    ("c1c72771-8b8e-ba4a-ace0-81a93c8928b2", "armor.body"),
    (
        "b572ecd2-ac0c-4071-abde-9594af072a37",
        "enchantment.fire_protection",
    ),
    (
        "40a9968f-5c66-4e2f-b7f4-2ec2f4b3e450",
        "enchantment.blast_protection",
    ),
    ("cb3f55d3-645c-4f38-a497-9c13a33db5cf", "base_attack_damage"),
    ("fa233e1c-4180-4865-b01b-bcce9785aca3", "base_attack_speed"),
    (
        "87f46a96-686f-4796-b035-22e16ee9e038",
        "enchantment.soul_speed",
    ),
    (
        "b9716dbd-50df-4080-850e-70347d24e687",
        "enchantment.soul_speed",
    ),
];
pub fn modifier_id(uuid: Option<&Tag>, name: &str) -> String {
    let id = uuid.and_then(uuid_string);
    if let Some(id) = &id
        && let Some((_, known)) = KNOWN.iter().find(|(k, _)| k == id)
    {
        return minecraft(known);
    }
    let named = match name {
        "Random spawn bonus" => "random_spawn_bonus",
        "Random zombie-spawn bonus" => "zombie_random_spawn_bonus",
        "Leader zombie bonus" => "leader_zombie_bonus",
        "Zombie reinforcement callee charge" => "reinforcement_callee_charge",
        "Zombie reinforcement caller charge" => "reinforcement_caller_charge",
        _ => return minecraft(id.as_deref().unwrap_or("unknown")),
    };
    minecraft(named)
}
pub fn operation(c: &Compound, k: &str) -> &'static str {
    match get_int(c, k) {
        Some(1) => "add_multiplied_base",
        Some(2) => "add_multiplied_total",
        _ => "add_value",
    }
}
pub fn entity(c: &mut Compound, v: i32) {
    if v < 3953 {
        for a in entries_mut(c, "Attributes") {
            renames(a, &[("Name", "id"), ("Base", "base")]);
            let Some(old) = take_entries(a, "Modifiers") else {
                continue;
            };
            let mut new: Vec<Compound> = vec![];
            for mut m in old {
                join_uuid(&mut m, "UUIDMost", "UUIDLeast", "UUID");
                let id = modifier_id(m.get("UUID"), text(&m, "Name"));
                let amount = get_float(&m, "Amount").unwrap_or(0.);
                if let Some(same) = new.iter_mut().find(|n| text(n, "id") == id) {
                    let sum = get_float(same, "amount").unwrap_or(0.) + amount;
                    same.insert("amount".into(), sum.into());
                    continue;
                }
                new.push(make([
                    ("id", id.into()),
                    ("amount", amount.into()),
                    ("operation", operation(&m, "Operation").into()),
                ]));
            }
            a.insert("modifiers".into(), compounds(new));
        }
        rename(c, "Attributes", "attributes");
    }
    if v < 4080 {
        for a in entries_mut(c, "attributes") {
            let id = name(text(a, "id"), v);
            a.insert("id".into(), id.into());
        }
    }
}
