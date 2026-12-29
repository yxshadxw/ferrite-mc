//! Java 1.13–1.17 section-relative tick positions and carving masks.
use super::{fixes::text, *};
use ferrite_nbt::List;

fn state_at(sections: &[Compound], y: i32, index: usize) -> io::Result<Option<&Compound>> {
    let Some(section) = sections.iter().find(|s| match s.get("Y") {
        Some(Tag::Byte(n)) => i32::from(*n) == y,
        Some(Tag::Int(n)) => *n == y,
        _ => false,
    }) else {
        return Ok(None);
    };
    let Some(Tag::Compound(states)) = section.get("block_states") else {
        return Ok(None);
    };
    let Some(Tag::List(List::Compound(palette))) = states.get("palette") else {
        return Ok(None);
    };
    let slot = if palette.len() > 1 {
        let bits = ((palette.len() - 1).ilog2() as usize + 1).max(4);
        let per = 64 / bits;
        let Some(Tag::LongArray(data)) = states.get("data") else {
            return Err(io::Error::other("missing tick state data"));
        };
        let word = *data
            .get(index / per)
            .ok_or_else(|| io::Error::other("short tick state data"))?;
        (word as usize >> (index % per * bits)) & ((1 << bits) - 1)
    } else {
        0
    };
    palette
        .get(slot)
        .map(Some)
        .ok_or_else(|| io::Error::other("invalid tick state"))
}
fn tick_id(state: Option<&Compound>, fluid: bool) -> &str {
    let Some(state) = state else {
        return if fluid {
            "minecraft:empty"
        } else {
            "minecraft:air"
        };
    };
    let name = text(state, "Name");
    if !fluid {
        return name;
    }
    let props = match state.get("Properties") {
        Some(Tag::Compound(p)) => Some(p),
        _ => None,
    };
    match name {
        "minecraft:water" | "minecraft:lava" => {
            if props.is_some_and(|p| !matches!(text(p, "level"), "" | "0")) {
                if name == "minecraft:water" {
                    "minecraft:flowing_water"
                } else {
                    "minecraft:flowing_lava"
                }
            } else {
                name
            }
        }
        "minecraft:bubble_column"
        | "minecraft:kelp"
        | "minecraft:kelp_plant"
        | "minecraft:seagrass"
        | "minecraft:tall_seagrass" => "minecraft:water",
        _ if props.is_some_and(|p| text(p, "waterlogged") == "true") => "minecraft:water",
        _ => "minecraft:empty",
    }
}
fn coord(c: &Compound, key: &str) -> io::Result<i32> {
    match c.get(key) {
        Some(Tag::Int(v)) => v
            .checked_mul(16)
            .ok_or_else(|| io::Error::other("tick outside world")),
        _ => Err(io::Error::other("tick missing chunk coordinate")),
    }
}
pub(super) fn scheduled(
    c: &mut Compound,
    sections: &[Compound],
    overworld: bool,
) -> io::Result<()> {
    for (old, new, fluid) in [
        ("ToBeTicked", "block_ticks", false),
        ("LiquidsToBeTicked", "fluid_ticks", true),
    ] {
        // Chunks with explicit scheduled ticks keep their original delays and priorities.
        if c.contains_key(new) {
            if overworld {
                let list = c
                    .entry(old.into())
                    .or_insert_with(|| Tag::List(List::List(vec![])));
                if let Tag::List(List::List(parts)) = list
                    && parts.len() <= 16
                {
                    parts.splice(0..0, vec![List::End; 4]);
                    parts.extend(vec![List::End; 4]);
                }
            }
            continue;
        }
        let mut ticks = Vec::new();
        let lists = match c.shift_remove(old) {
            Some(Tag::List(List::List(p))) => p,
            None | Some(Tag::List(List::End)) => Vec::new(),
            _ => return Err(io::Error::other("bad legacy tick list")),
        };
        for (sy, list) in lists.into_iter().enumerate() {
            let values = match list {
                List::Short(v) => v,
                List::End => continue,
                _ => return Err(io::Error::other("bad tick positions")),
            };
            for packed in values {
                let x = i32::from(packed & 15);
                let y = i32::from((packed >> 4) & 15);
                let z = i32::from((packed >> 8) & 15);
                let block = state_at(sections, sy as i32, (y * 256 + z * 16 + x) as usize)?;
                let tick: Compound = [
                    ("i".into(), Tag::from(tick_id(block, fluid))),
                    ("x".into(), Tag::Int(coord(c, "xPos")? + x)),
                    ("y".into(), Tag::Int(sy as i32 * 16 + y)),
                    ("z".into(), Tag::Int(coord(c, "zPos")? + z)),
                    ("t".into(), Tag::Int(0)),
                    ("p".into(), Tag::Int(0)),
                ]
                .into_iter()
                .collect();
                ticks.push(tick);
            }
        }
        c.insert(
            new.into(),
            Tag::List(if ticks.is_empty() {
                List::End
            } else {
                List::Compound(ticks)
            }),
        );
    }
    Ok(())
}

pub(super) fn masks(c: &mut Compound, overworld: bool) -> io::Result<()> {
    let Tag::Compound(masks) = c
        .entry("CarvingMasks".into())
        .or_insert_with(|| Compound::new().into())
    else {
        return Err(io::Error::other("invalid carving masks"));
    };
    for mask in masks.values_mut() {
        if let Tag::ByteArray(bytes) = mask {
            if bytes.len() > 16 * 512 {
                return Err(io::Error::other("oversize carving mask"));
            }
            let mut words = vec![0_i64; if overworld { 24 } else { 16 } * 64];
            for (i, b) in bytes.iter().enumerate() {
                words[if overworld { 256 } else { 0 } + i / 8] |=
                    i64::from(*b as u8) << (8 * (i % 8));
            }
            *mask = Tag::LongArray(words);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn packed_positions_and_waterlogged_tick() {
        let Tag::Compound(mut c) = ferrite_nbt::snbt::parse(
            r#"{xPos:-2,zPos:4,ToBeTicked:[[801s]],LiquidsToBeTicked:[[801s]]}"#,
        )
        .unwrap() else {
            panic!()
        };
        let Tag::Compound(s)=ferrite_nbt::snbt::parse(r#"{Y:0b,block_states:{palette:[{Name:"minecraft:oak_stairs",Properties:{waterlogged:"true"}}]}}"#).unwrap() else {panic!()};
        scheduled(&mut c, &[s], true).unwrap();
        for (k, id) in [
            ("block_ticks", "minecraft:oak_stairs"),
            ("fluid_ticks", "minecraft:water"),
        ] {
            let Tag::List(List::Compound(t)) = &c[k] else {
                panic!()
            };
            assert_eq!(t[0]["i"], Tag::from(id));
            assert_eq!(t[0]["x"], Tag::Int(-31));
            assert_eq!(t[0]["y"], Tag::Int(2));
            assert_eq!(t[0]["z"], Tag::Int(67));
        }
    }
    #[test]
    fn mask_offset_and_bit_order() {
        for (overworld, offset, size) in [(true, 256, 1536), (false, 0, 1024)] {
            let Tag::Compound(mut c) =
                ferrite_nbt::snbt::parse("{CarvingMasks:{AIR:[B;-1b,1b]}}").unwrap()
            else {
                panic!()
            };
            masks(&mut c, overworld).unwrap();
            let Tag::Compound(m) = &c["CarvingMasks"] else {
                panic!()
            };
            let Tag::LongArray(data) = &m["AIR"] else {
                panic!()
            };
            assert_eq!(data.len(), size);
            assert_eq!(data[offset], 511);
        }
    }
}
