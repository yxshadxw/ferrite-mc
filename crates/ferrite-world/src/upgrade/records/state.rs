//! Block states and ids that changed name or meaning.
use super::value::*;
use ferrite_nbt::{Compound, Tag};

pub fn block_id(id: &str, v: i32) -> Option<&'static str> {
    let mut name = path(id);
    let mut new = None;
    for (at, from, to) in [
        (1952, "stone_slab", "smooth_stone_slab"),
        (1952, "sign", "oak_sign"),
        (1952, "wall_sign", "oak_wall_sign"),
        (2724, "grass_path", "dirt_path"),
        (3698, "grass", "short_grass"),
        (4554, "chain", "iron_chain"),
    ] {
        if v < at && name == from {
            name = to;
            new = Some(to);
        }
    }
    new
}
const SIDES: [(&str, &str); 4] = [
    ("north", "south"),
    ("south", "north"),
    ("east", "west"),
    ("west", "east"),
];
pub fn block_state(c: &mut Compound, v: i32) {
    let (name, props) = if c.contains_key("Name") {
        ("Name", "Properties")
    } else {
        ("id", "properties")
    };
    let id = text(c, name).to_owned();
    if let Some(new) = block_id(&id, v) {
        c.insert(name.into(), minecraft(new).into());
    }
    let block = path(&id);
    if v < 2566
        && let Some(p) = compound_mut(c, props)
    {
        if block.ends_with("_wall") {
            for (side, _) in SIDES {
                if let Some(Tag::String(s)) = p.get_mut(side) {
                    match s.as_str() {
                        "true" => *s = "low".into(),
                        "false" => *s = "none".into(),
                        _ => {}
                    }
                }
            }
        } else if block == "redstone_wire" {
            wire(p);
        } else if block == "jigsaw"
            && let Some(Tag::String(f)) = p.shift_remove("facing")
        {
            let side = match f.as_str() {
                "down" => "down_south",
                "up" => "up_north",
                "north" => "north_up",
                "south" => "south_up",
                "west" => "west_up",
                "east" => "east_up",
                other => other,
            };
            p.insert("orientation".into(), side.into());
        }
    }
    if v < 2724 && block == "cauldron" {
        let level = compound_mut(c, props).map(|p| text(p, "level").to_owned());
        match level.as_deref() {
            None | Some("" | "0") => {
                c.shift_remove(props);
            }
            Some(_) => {
                c.insert(name.into(), "minecraft:water_cauldron".into());
            }
        }
    }
    renames(c, &[("Name", "id"), ("Properties", "properties")]);
}
/// Before 1.16 an unconnected wire was drawn as a cross and a single connection as a line.
fn wire(p: &mut Compound) {
    let on = SIDES.map(|(s, _)| !matches!(text(p, s), "" | "none"));
    for (i, (side, other)) in SIDES.into_iter().enumerate() {
        let opposite = SIDES.iter().position(|(s, _)| *s == other).unwrap_or(i);
        let across = if i < 2 {
            on[2] || on[3]
        } else {
            on[0] || on[1]
        };
        if !on[i] && !across && (on[opposite] || on.iter().all(|b| !b)) {
            p.insert(side.into(), "side".into());
        } else if !p.contains_key(side) {
            p.insert(side.into(), "none".into());
        }
    }
}
