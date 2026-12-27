//! The sounds of blocks that open, click and press, by the block's own set (`BlockSetType` and
//! `WoodType`): copper, iron, cherry, bamboo and nether wood each have their own.

fn short(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

/// The wood family in a sound name, `None` for the ordinary woods.
fn wood(name: &str) -> Option<&'static str> {
    if name.starts_with("cherry_") {
        Some("cherry_wood")
    } else if name.starts_with("bamboo_") {
        Some("bamboo_wood")
    } else if name.starts_with("crimson_") || name.starts_with("warped_") {
        Some("nether_wood")
    } else {
        None
    }
}

fn is_stone(name: &str) -> bool {
    name.starts_with("stone_") || name.starts_with("polished_blackstone_")
}

/// The sound of a door, trapdoor or fence gate that opens or closes.
pub fn openable(name: &str, open: bool) -> String {
    let name = short(name);
    let action = if open { "open" } else { "close" };
    if name.ends_with("_fence_gate") {
        return match wood(name) {
            Some(wood) => format!("minecraft:block.{wood}_fence_gate.{action}"),
            None => format!("minecraft:block.fence_gate.{action}"),
        };
    }
    let part = if name.ends_with("_trapdoor") {
        "trapdoor"
    } else {
        "door"
    };
    let set = if name.starts_with("iron_") {
        "iron"
    } else if name.contains("copper") {
        "copper"
    } else {
        wood(name).unwrap_or("wooden")
    };
    format!("minecraft:block.{set}_{part}.{action}")
}

/// The click of a button or a pressure plate that goes down (`on`) or up.
pub fn click(name: &str, on: bool) -> String {
    let name = short(name);
    let action = if on { "click_on" } else { "click_off" };
    let set = if is_stone(name) {
        "stone"
    } else if name.contains("weighted") {
        "metal"
    } else {
        wood(name).unwrap_or("wooden")
    };
    let part = if name.ends_with("_button") {
        "button"
    } else {
        "pressure_plate"
    };
    format!("minecraft:block.{set}_{part}.{action}")
}

/// The sound of an item used on a block, and whether the player who used it is told as well:
/// most of these play in that player's own client already.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UseSound {
    pub name: &'static str,
    pub to_self: bool,
}

/// The sound of using `item`, which turned the block `before` into `after`.
pub fn use_on(item: &str, before: &str, after: &str) -> Option<UseSound> {
    let (item, before, after) = (short(item), short(before), short(after));
    let others = |name| {
        Some(UseSound {
            name,
            to_self: false,
        })
    };
    let everyone = |name| {
        Some(UseSound {
            name,
            to_self: true,
        })
    };
    // Lit TNT hisses by itself.
    if before == "tnt" {
        return None;
    }
    if after.ends_with("candle_cake") {
        return everyone("minecraft:block.cake.add_candle");
    }
    // Opening a door or tuning a note block uses no tool.
    let transforms = item == "honeycomb" || item.ends_with("_axe");
    if transforms && before == after {
        return None;
    }
    let cauldron = before.ends_with("cauldron") && after.ends_with("cauldron");
    match item {
        "water_bucket" if cauldron => everyone("minecraft:item.bucket.empty"),
        "lava_bucket" if cauldron => everyone("minecraft:item.bucket.empty_lava"),
        "powder_snow_bucket" if cauldron => everyone("minecraft:item.bucket.empty_powder_snow"),
        "bucket" if cauldron => everyone(match before {
            "lava_cauldron" => "minecraft:item.bucket.fill_lava",
            "powder_snow_cauldron" => "minecraft:item.bucket.fill_powder_snow",
            _ => "minecraft:item.bucket.fill",
        }),
        "glass_bottle" if cauldron => everyone("minecraft:item.bottle.fill"),
        "potion" if cauldron || after == "mud" => everyone("minecraft:item.bottle.empty"),
        "water_bucket" => others("minecraft:item.bucket.empty"),
        "lava_bucket" => others("minecraft:item.bucket.empty_lava"),
        "axolotl_bucket" => others("minecraft:item.bucket.empty_axolotl"),
        "tadpole_bucket" => others("minecraft:item.bucket.empty_tadpole"),
        "cod_bucket" | "salmon_bucket" | "tropical_fish_bucket" | "pufferfish_bucket" => {
            others("minecraft:item.bucket.empty_fish")
        }
        "bucket" => others(match before {
            "lava" => "minecraft:item.bucket.fill_lava",
            "powder_snow" => "minecraft:item.bucket.fill_powder_snow",
            _ => "minecraft:item.bucket.fill",
        }),
        "flint_and_steel" => others("minecraft:item.flintandsteel.use"),
        "fire_charge" => everyone("minecraft:item.firecharge.use"),
        "honeycomb" => others("minecraft:item.honeycomb.wax_on"),
        _ if item.ends_with("_hoe") => others("minecraft:item.hoe.till"),
        _ if item.ends_with("_shovel") && after == "dirt_path" => {
            others("minecraft:item.shovel.flatten")
        }
        _ if item.ends_with("_axe") => others(if before.starts_with("waxed_") {
            "minecraft:item.axe.wax_off"
        } else if ["exposed_", "weathered_", "oxidized_"]
            .iter()
            .any(|age| before.contains(age))
        {
            "minecraft:item.axe.scrape"
        } else {
            "minecraft:item.axe.strip"
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_used_on_blocks_have_registered_sounds() {
        let heard = |item, before, after| use_on(item, before, after).map(|s| (s.name, s.to_self));
        for (item, before, after, expected) in [
            (
                "minecraft:iron_hoe",
                "minecraft:dirt",
                "minecraft:farmland",
                ("item.hoe.till", false),
            ),
            (
                "minecraft:iron_axe",
                "minecraft:oak_log",
                "minecraft:stripped_oak_log",
                ("item.axe.strip", false),
            ),
            (
                "minecraft:iron_axe",
                "minecraft:waxed_exposed_copper",
                "minecraft:exposed_copper",
                ("item.axe.wax_off", false),
            ),
            (
                "minecraft:iron_axe",
                "minecraft:exposed_copper",
                "minecraft:copper_block",
                ("item.axe.scrape", false),
            ),
            (
                "minecraft:bucket",
                "minecraft:lava",
                "minecraft:air",
                ("item.bucket.fill_lava", false),
            ),
            (
                "minecraft:bucket",
                "minecraft:water_cauldron",
                "minecraft:cauldron",
                ("item.bucket.fill", true),
            ),
            (
                "minecraft:cod_bucket",
                "minecraft:air",
                "minecraft:water",
                ("item.bucket.empty_fish", false),
            ),
            (
                "minecraft:fire_charge",
                "minecraft:air",
                "minecraft:fire",
                ("item.firecharge.use", true),
            ),
        ] {
            let (name, to_self) = heard(item, before, after).unwrap();
            assert_eq!((name.trim_start_matches("minecraft:"), to_self), expected);
            assert!(ferrite_data::registries::id("minecraft:sound_event", name).is_some());
        }
        assert_eq!(
            heard("minecraft:stone", "minecraft:air", "minecraft:stone"),
            None
        );
    }

    #[test]
    fn every_opening_and_clicking_block_has_a_registered_sound() {
        let mut seen = 0;
        for name in ferrite_data::registries::entries("minecraft:block").unwrap() {
            let sounds = if name.ends_with("door") || name.ends_with("_fence_gate") {
                [openable(name, true), openable(name, false)]
            } else if name.ends_with("_button") || name.ends_with("_pressure_plate") {
                [click(name, true), click(name, false)]
            } else {
                continue;
            };
            seen += 1;
            for sound in sounds {
                assert!(
                    ferrite_data::registries::id("minecraft:sound_event", &sound).is_some(),
                    "{name}: {sound}"
                );
            }
        }
        assert!(seen > 60);
        assert_eq!(
            openable("minecraft:waxed_copper_door", true),
            "minecraft:block.copper_door.open"
        );
        assert_eq!(
            openable("minecraft:cherry_fence_gate", false),
            "minecraft:block.cherry_wood_fence_gate.close"
        );
        assert_eq!(
            click("minecraft:heavy_weighted_pressure_plate", true),
            "minecraft:block.metal_pressure_plate.click_on"
        );
    }
}
