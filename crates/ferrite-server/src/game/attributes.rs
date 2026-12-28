//! Entity attributes for `/attribute`: base values and modifiers kept per entity.
//!
//! Defaults and ranges are the generic vanilla ones (`Attributes`); players override a few.
//! Each region copies what a mob's stored values change onto the mob ([`tuned`]); the other
//! attributes are only kept and queried.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

/// Goes up with every change `/attribute` makes, so that players look their values up again.
pub static REVISION: AtomicU64 = AtomicU64::new(0);

/// Records a change of the stored attributes.
pub fn touch() {
    REVISION.fetch_add(1, Ordering::Release);
}

/// Default, minimum and maximum of an attribute.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub default: f64,
    pub min: f64,
    pub max: f64,
}

const fn range(default: f64, min: f64, max: f64) -> Range {
    Range { default, min, max }
}

/// The generic attribute table: path under `minecraft:` and its range.
pub fn range_of(path: &str) -> Option<Range> {
    Some(match path {
        "air_drag_modifier" => range(1.0, 0.0, 2048.0),
        "armor" => range(0.0, 0.0, 30.0),
        "armor_toughness" => range(0.0, 0.0, 20.0),
        "attack_damage" => range(2.0, 0.0, 2048.0),
        "attack_knockback" => range(0.0, 0.0, 5.0),
        "attack_speed" => range(4.0, 0.0, 1024.0),
        "below_name_distance" => range(10.0, 0.0, 512.0),
        "block_break_speed" => range(1.0, 0.0, 1024.0),
        "block_interaction_range" => range(4.5, 0.0, 64.0),
        "bounciness" => range(0.0, 0.0, 1.0),
        "burning_time" => range(1.0, 0.0, 1024.0),
        "camera_distance" => range(4.0, 0.0, 32.0),
        "explosion_knockback_resistance" => range(0.0, 0.0, 1.0),
        "entity_interaction_range" => range(3.0, 0.0, 64.0),
        "fall_damage_multiplier" => range(1.0, 0.0, 100.0),
        "flying_speed" => range(0.4, 0.0, 1024.0),
        "follow_range" => range(32.0, 0.0, 2048.0),
        "friction_modifier" => range(1.0, 0.0, 2048.0),
        "gravity" => range(0.08, -1.0, 1.0),
        "jump_strength" => range(0.419_999_986_886_978_15, 0.0, 32.0),
        "knockback_resistance" => range(0.0, -2.0, 1.0),
        "luck" => range(0.0, -1024.0, 1024.0),
        "max_absorption" => range(0.0, 0.0, 2048.0),
        "max_health" => range(20.0, 1.0, 1024.0),
        "mining_efficiency" => range(0.0, 0.0, 1024.0),
        "movement_efficiency" => range(0.0, 0.0, 1.0),
        "movement_speed" => range(0.7, 0.0, 1024.0),
        "name_tag_distance" => range(64.0, 0.0, 512.0),
        "oxygen_bonus" => range(0.0, 0.0, 1024.0),
        "safe_fall_distance" => range(3.0, -1024.0, 1024.0),
        "scale" => range(1.0, 0.0625, 16.0),
        "sneaking_speed" => range(0.3, 0.0, 1.0),
        "spawn_reinforcements" => range(0.0, 0.0, 1.0),
        "step_height" => range(0.6, 0.0, 10.0),
        "submerged_mining_speed" => range(0.2, 0.0, 20.0),
        "sweeping_damage_ratio" => range(0.0, 0.0, 1.0),
        "tempt_range" => range(10.0, 0.0, 2048.0),
        "water_movement_efficiency" => range(0.0, 0.0, 1.0),
        "waypoint_transmit_range" => range(0.0, 0.0, 60_000_000.0),
        "waypoint_receive_range" => range(0.0, 0.0, 60_000_000.0),
        _ => return None,
    })
}

/// The default of `path` for a player (`Player.createAttributes`).
pub fn default_for(path: &str, player: bool) -> Option<Range> {
    let mut found = range_of(path)?;
    if player {
        match path {
            "attack_damage" => found.default = 1.0,
            "movement_speed" => found.default = 0.1,
            "waypoint_transmit_range" | "waypoint_receive_range" => found.default = 60_000_000.0,
            _ => {}
        }
    }
    Some(found)
}

/// The default of `path` for a non-player entity of protocol type id `kind`: the type's own
/// default attribute (`DefaultAttributes`). `None` when the type does not carry the attribute
/// at all, which includes every non-living type: vanilla answers `failed.no_attribute` there.
pub fn default_for_kind(path: &str, kind: u16) -> Option<Range> {
    let mut found = range_of(path)?;
    found.default = ferrite_data::entity_props::default_attribute(kind, path)?;
    Some(found)
}

/// The range `/attribute` uses for an entity of type `kind`, `None` for a player: players use
/// the player table, other entities their own type's defaults.
pub fn limits_for(kind: Option<u16>, path: &str) -> Option<Range> {
    match kind {
        Some(kind) => default_for_kind(path, kind),
        None => default_for(path, true),
    }
}

/// How a modifier combines with the base value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[allow(clippy::enum_variant_names)] // vanilla names: add_value, add_multiplied_*
pub enum Operation {
    AddValue,
    AddMultipliedBase,
    AddMultipliedTotal,
}

/// One entity's state for one attribute.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stored {
    pub base: Option<f64>,
    pub modifiers: BTreeMap<String, (f64, Operation)>,
}

impl Stored {
    /// The value vanilla computes: base, plus flat additions, plus base-relative multipliers,
    /// then every total multiplier, clamped to the attribute's range.
    pub fn value(&self, limits: Range, default: f64) -> f64 {
        let base = self.base.unwrap_or(default);
        let mut flat = base;
        let mut relative = 0.0;
        for (amount, op) in self.modifiers.values() {
            match op {
                Operation::AddValue => flat += amount,
                Operation::AddMultipliedBase => relative += base * amount,
                Operation::AddMultipliedTotal => {}
            }
        }
        let mut total = flat + relative;
        for (amount, op) in self.modifiers.values() {
            if *op == Operation::AddMultipliedTotal {
                total *= 1.0 + amount;
            }
        }
        total.clamp(limits.min, limits.max)
    }
}

/// An entity's `attributes` tag (`[{id, base, modifiers: [{id, amount, operation}]}]`), by the
/// path of each attribute an entity of type `kind` has.
pub fn from_tag(tag: &ferrite_nbt::Compound, kind: u16) -> Vec<(String, Stored)> {
    use ferrite_nbt::Tag;
    let compounds = |tag: Option<&Tag>| match tag {
        Some(Tag::List(ferrite_nbt::List::Compound(list))) => list.clone(),
        _ => Vec::new(),
    };
    let text = |c: &ferrite_nbt::Compound, key: &str| match c.get(key) {
        Some(Tag::String(text)) => Some(text.clone()),
        _ => None,
    };
    let number = |c: &ferrite_nbt::Compound, key: &str| match c.get(key) {
        Some(Tag::Byte(v)) => Some(f64::from(*v)),
        Some(Tag::Short(v)) => Some(f64::from(*v)),
        Some(Tag::Int(v)) => Some(f64::from(*v)),
        Some(Tag::Long(v)) => Some(*v as f64),
        Some(Tag::Float(v)) => Some(f64::from(*v)),
        Some(Tag::Double(v)) => Some(*v),
        _ => None,
    };
    let namespaced = |id: String| {
        if id.contains(':') {
            id
        } else {
            format!("minecraft:{id}")
        }
    };
    compounds(tag.get("attributes"))
        .iter()
        .filter_map(|entry| {
            let id = namespaced(text(entry, "id")?);
            let path = id.strip_prefix("minecraft:")?.to_owned();
            default_for_kind(&path, kind)?;
            let mut stored = Stored {
                base: number(entry, "base"),
                ..Stored::default()
            };
            for modifier in compounds(entry.get("modifiers")) {
                let operation = match text(&modifier, "operation").as_deref() {
                    Some("add_value") => Operation::AddValue,
                    Some("add_multiplied_base") => Operation::AddMultipliedBase,
                    Some("add_multiplied_total") => Operation::AddMultipliedTotal,
                    _ => continue,
                };
                if let (Some(id), Some(amount)) =
                    (text(&modifier, "id"), number(&modifier, "amount"))
                {
                    stored.modifiers.insert(namespaced(id), (amount, operation));
                }
            }
            Some((path, stored))
        })
        .collect()
}

/// What the stored attributes change of the mob `uuid`.
pub fn tuned(
    stored: &BTreeMap<(uuid::Uuid, String), Stored>,
    uuid: uuid::Uuid,
    kind: u16,
) -> ferrite_entity::mob::Tuned {
    let mut tuned = ferrite_entity::mob::Tuned::default();
    let value = |path: &str| {
        let found = stored.get(&(uuid, path.to_owned()))?;
        let limits = default_for_kind(path, kind)?;
        Some((found.value(limits, limits.default), limits.default))
    };
    let set = |path: &str| value(path).map(|(value, _)| value);
    let bonus = |path: &str| value(path).map_or(0.0, |(value, base)| (value - base) as f32);
    tuned.max_health = set("max_health").map(|v| v as f32);
    tuned.movement_speed = set("movement_speed");
    tuned.attack_damage = set("attack_damage").map(|v| v as f32);
    tuned.follow_range = set("follow_range");
    tuned.knockback_resistance = set("knockback_resistance");
    tuned.armor_bonus = bonus("armor");
    tuned.toughness_bonus = bonus("armor_toughness");
    tuned.scale = set("scale").map(|v| v as f32);
    tuned
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_attributes_tag_tunes_the_mob_it_is_on() {
        let ferrite_nbt::Tag::Compound(tag) = ferrite_nbt::snbt::parse(
            "{attributes:[{id:\"max_health\",base:40.0d},{id:\"minecraft:armor\",base:12.0d},\
             {id:\"attack_damage\",modifiers:[{id:\"a\",amount:2.0d,operation:\"add_multiplied_base\"}]},\
             {id:\"minecraft:not_one\",base:1.0d}]}",
        )
        .expect("snbt") else {
            panic!("a compound");
        };
        let kind = ferrite_data::entity_props::by_name("minecraft:zombie")
            .expect("zombie")
            .id;
        let uuid = uuid::Uuid::from_u128(1);
        let stored: BTreeMap<_, _> = from_tag(&tag, kind)
            .into_iter()
            .map(|(path, stored)| ((uuid, path), stored))
            .collect();
        assert_eq!(stored.len(), 3);
        let tuned = tuned(&stored, uuid, kind);
        assert_eq!(tuned.max_health, Some(40.0));
        assert_eq!(tuned.attack_damage, Some(9.0));
        // A zombie has 2 armor of its own.
        assert_eq!(tuned.armor_bonus, 10.0);
        assert_eq!(tuned.movement_speed, None);
    }

    #[test]
    fn modifiers_apply_in_vanilla_order_and_clamp() {
        let limits = range_of("movement_speed").unwrap();
        let mut stored = Stored {
            base: Some(1.0),
            ..Stored::default()
        };
        stored
            .modifiers
            .insert("a".into(), (1.0, Operation::AddValue));
        stored
            .modifiers
            .insert("b".into(), (0.5, Operation::AddMultipliedBase));
        stored
            .modifiers
            .insert("c".into(), (1.0, Operation::AddMultipliedTotal));
        // (1 + 1 + 1 * 0.5) * (1 + 1)
        assert_eq!(stored.value(limits, 0.7), 5.0);
        stored
            .modifiers
            .insert("d".into(), (5000.0, Operation::AddValue));
        assert_eq!(stored.value(limits, 0.7), 1024.0);
    }

    #[test]
    fn unset_base_uses_the_entity_default() {
        let player = default_for("movement_speed", true).unwrap();
        assert_eq!(Stored::default().value(player, player.default), 0.1);
        assert_eq!(default_for("max_health", false).unwrap().default, 20.0);
        assert!(range_of("minecraft:nope").is_none());
    }

    fn kind(name: &str) -> u16 {
        ferrite_data::entity_props::by_name(name).unwrap().id
    }

    #[test]
    fn mobs_use_their_own_type_defaults() {
        let cow = default_for_kind("max_health", kind("cow")).unwrap();
        assert_eq!(cow.default, 10.0);
        assert_eq!((cow.min, cow.max), (1.0, 1024.0));
        let zombie = default_for_kind("movement_speed", kind("zombie")).unwrap();
        assert_ne!(zombie.default, 0.7);
        assert_eq!(
            default_for_kind("attack_damage", kind("zombie"))
                .unwrap()
                .default,
            3.0
        );
    }

    #[test]
    fn types_without_the_attribute_have_none() {
        // A cow does not attack; items and armor stands are not living at all.
        assert!(default_for_kind("attack_damage", kind("cow")).is_none());
        assert!(default_for_kind("max_health", kind("item")).is_none());
        assert!(default_for_kind("minecraft:nope", kind("cow")).is_none());
    }
}
