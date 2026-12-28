//! The options of a `particle` argument, as in `dust{color:[1.0,0.0,0.0],scale:2.0}`: the codecs
//! of `net.minecraft.core.particles`, with their complaints.

use ferrite_command::CommandError;
use ferrite_nbt::{Compound, List, Tag};
use ferrite_protocol::particle::{ParticleData, VibrationTarget};
use ferrite_protocol::types::{BlockPos, ParticleOptions};
use ferrite_protocol::{Encode, VarInt};

use super::commands::failure;
use super::nbt_path::elements;

/// What a codec makes of a value, or all it has to say against it.
type Read<T> = Result<T, String>;

/// `id` with a namespace.
fn full_id(id: &str) -> String {
    match id.contains(':') {
        true => id.to_owned(),
        false => format!("minecraft:{id}"),
    }
}

/// A value the way vanilla prints it: with the keys in order.
fn shown(tag: &Tag) -> String {
    fn sorted(tag: &Tag) -> Tag {
        match tag {
            Tag::Compound(compound) => Tag::Compound(sorted_map(compound)),
            Tag::List(List::Compound(list)) => {
                Tag::List(List::Compound(list.iter().map(sorted_map).collect()))
            }
            other => other.clone(),
        }
    }
    fn sorted_map(compound: &Compound) -> Compound {
        let mut out: Compound = (compound.iter())
            .map(|(key, value)| (key.clone(), sorted(value)))
            .collect();
        out.sort_keys();
        out
    }
    ferrite_nbt::snbt::format(&sorted(tag))
}

fn either<T>(first: Read<T>, second: impl FnOnce() -> Read<T>) -> Read<T> {
    first.or_else(|first| {
        second()
            .map_err(|second| format!("Failed to parse either. First: {first}; Second: {second}"))
    })
}

fn number(tag: &Tag) -> Read<f64> {
    Ok(match tag {
        Tag::Byte(v) => f64::from(*v),
        Tag::Short(v) => f64::from(*v),
        Tag::Int(v) => f64::from(*v),
        Tag::Long(v) => *v as f64,
        Tag::Float(v) => f64::from(*v),
        Tag::Double(v) => *v,
        _ => return Err("Not a number".to_owned()),
    })
}

fn float(tag: &Tag) -> Read<f32> {
    number(tag).map(|value| value as f32)
}

fn int(tag: &Tag) -> Read<i32> {
    number(tag).map(|value| value as i64 as i32)
}

fn positive(tag: &Tag) -> Read<i32> {
    match int(tag)? {
        value if value > 0 => Ok(value),
        value => Err(format!("Value must be positive: {value}")),
    }
}

fn scale(tag: &Tag) -> Read<f32> {
    match float(tag)? {
        value if (0.01..=4.0).contains(&value) => Ok(value),
        value => Err(format!(
            "Value must be within range [0.01;4.0]: {}",
            ferrite_command::error::java_float(value)
        )),
    }
}

/// A list of `N` numbers.
fn numbers<const N: usize>(tag: &Tag) -> Read<[f64; N]> {
    let Tag::List(list) = tag else {
        return Err(format!("Not a list: {}", shown(tag)));
    };
    let mut errors = Vec::new();
    let mut read = Vec::new();
    for element in elements(list) {
        match number(&element) {
            Ok(value) => read.push(value),
            Err(error) => errors.push(error),
        }
    }
    match <[f64; N]>::try_from(read) {
        Ok(read) if errors.is_empty() => Ok(read),
        Ok(_) => Err(errors.join("; ")),
        Err(_) => {
            errors.push(format!("Input is not a list of {N} elements"));
            Err(errors.join("; "))
        }
    }
}

fn argb(alpha: f64, [red, green, blue]: [f64; 3]) -> i32 {
    let channel = |value: f64| (value as f32 * 255.0).floor() as i32 & 0xff;
    channel(alpha) << 24 | channel(red) << 16 | channel(green) << 8 | channel(blue)
}

fn rgb_color(tag: &Tag) -> Read<i32> {
    either(int(tag), || Ok(argb(1.0, numbers::<3>(tag)?)))
}

fn argb_color(tag: &Tag) -> Read<i32> {
    either(int(tag), || {
        let [red, green, blue, alpha] = numbers::<4>(tag)?;
        Ok(argb(alpha, [red, green, blue]))
    })
}

/// An entry of a built-in registry by name.
fn entry(registry: &str, tag: &Tag) -> Read<(i32, String)> {
    let Tag::String(name) = tag else {
        return Err("Not a string".to_owned());
    };
    let id = full_id(name);
    match ferrite_data::registries::id(registry, &id) {
        Some(number) => Ok((number, id)),
        None => Err(format!(
            "Unknown registry key in ResourceKey[minecraft:root / {registry}]: {id}"
        )),
    }
}

fn no_key(key: &str, map: &Compound) -> String {
    format!(
        "No key {key} in MapLike[{}]",
        shown(&Tag::Compound(map.clone()))
    )
}

/// The `type` a map must have, out of `registry`.
pub(super) fn typed(map: &Compound, registry: &str) -> Read<String> {
    let kind = map.get("type").ok_or_else(|| no_key("type", map))?;
    entry(registry, kind).map(|(_, id)| id)
}

fn map(tag: &Tag) -> Read<&Compound> {
    match tag {
        Tag::Compound(map) => Ok(map),
        other => Err(format!("Not a map: {}", shown(other))),
    }
}

fn block_state(tag: &Tag) -> Read<i32> {
    const BLOCKS: &str = "minecraft:block";
    let default = |tag: &Tag| {
        let (_, id) = entry(BLOCKS, tag)?;
        let state = ferrite_data::blocks::default_state(&id);
        state.map(i32::from).ok_or_else(|| "Not a block".to_owned())
    };
    let state = either(default(tag), || {
        let map = map(tag)?;
        let id = map.get("id").ok_or_else(|| no_key("id", map))?;
        let plain = default(id)?;
        let (_, id) = entry(BLOCKS, id)?;
        let wanted = match map.get("properties") {
            Some(Tag::Compound(properties)) => properties,
            _ => return Ok(plain),
        };
        // Properties the block does not know, or values they do not take, are passed over.
        let mut properties = (u16::try_from(plain).ok())
            .and_then(ferrite_data::blocks::state)
            .map(|(_, properties)| properties.to_vec())
            .unwrap_or_default();
        let mut state = plain;
        for at in 0..properties.len() {
            let Some(Tag::String(value)) = wanted.get(properties[at].0) else {
                continue;
            };
            let before = std::mem::replace(&mut properties[at].1, value.as_str());
            match ferrite_data::blocks::state_id(&id, &properties) {
                Some(found) => state = i32::from(found),
                None => properties[at].1 = before,
            }
        }
        Ok(state)
    });
    either(state, || default(tag))
}

/// The item of an `item` particle, in the shape it is sent.
fn item(tag: &Tag) -> Read<Vec<u8>> {
    let of = |tag: &Tag| match entry("minecraft:item", tag)? {
        (0, _) => Err("Item must not be minecraft:air".to_owned()),
        (id, _) => Ok(id),
    };
    let mut patch = vec![0, 0];
    let read = either(
        map(tag).and_then(|map| {
            let id = of(map.get("id").ok_or_else(|| no_key("id", map))?)?;
            let count = map.get("count").map_or(Ok(1), int)?;
            Ok((id, count))
        }),
        || of(tag).map(|id| (id, 1)),
    );
    let (id, count) = read?;
    if !(1..=99).contains(&count) {
        return Err(format!("Value must be within range [1;99]: {count}"));
    }
    if let Tag::Compound(map) = tag
        && map.contains_key("components")
        && let Ok(stack) = ferrite_item::ItemStack::from_nbt(map)
        && let Ok(sent) = stack.encode_network()
    {
        // A stack is its count, its item and the changes to its components.
        let head = VarInt(stack.count).len() + VarInt(i32::from(stack.item)).len();
        patch = sent[head..].to_vec();
    }
    let mut out = Vec::new();
    VarInt(id).encode(&mut out);
    VarInt(count).encode(&mut out);
    out.extend(patch);
    Ok(out)
}

/// Where a `vibration` flies to.
fn destination(tag: &Tag) -> Read<VibrationTarget> {
    let map = map(tag)?;
    let kind = typed(map, "minecraft:position_source_type")?;
    if kind == "minecraft:entity" {
        return Err("Entity position sources are not allowed".to_owned());
    }
    let pos = map.get("pos").ok_or_else(|| no_key("pos", map))?;
    let pos = match pos {
        Tag::IntArray(pos) => <[i32; 3]>::try_from(&pos[..]).ok(),
        list => (numbers::<3>(list).ok()).map(|pos| pos.map(|axis| axis as i32)),
    };
    let [x, y, z] = pos.ok_or_else(|| "Input is not a list of 3 ints".to_owned())?;
    Ok(VibrationTarget::Block(BlockPos::new(x, y, z).pack()))
}

/// The fields of a record codec, which lists what is wrong with them last field first.
struct Fields<'a> {
    map: &'a Compound,
    errors: Vec<String>,
}

impl Fields<'_> {
    fn field<T>(&mut self, key: &str, read: impl FnOnce(&Tag) -> Read<T>) -> Option<T> {
        let found = match self.map.get(key) {
            Some(tag) => read(tag),
            None => Err(no_key(key, self.map)),
        };
        found.map_err(|error| self.errors.push(error)).ok()
    }

    fn field_or<T>(
        &mut self,
        key: &str,
        default: T,
        read: impl FnOnce(&Tag) -> Read<T>,
    ) -> Option<T> {
        match self.map.contains_key(key) {
            true => self.field(key, read),
            false => Some(default),
        }
    }
}

fn data(fields: &mut Fields, shape: &ParticleData) -> Option<ParticleData> {
    // Every field is read before any is asked for, so that all their errors are told.
    Some(match shape {
        ParticleData::None | ParticleData::Item { .. } => return None,
        ParticleData::Block { .. } => ParticleData::Block {
            state: fields.field("block_state", block_state)?,
        },
        ParticleData::Dust { .. } => {
            let color = fields.field("color", rgb_color);
            let scale = fields.field("scale", scale);
            ParticleData::Dust {
                color: color?,
                scale: scale?,
            }
        }
        ParticleData::DustTransition { .. } => {
            let from = fields.field("from_color", rgb_color);
            let to = fields.field("to_color", rgb_color);
            let scale = fields.field("scale", scale);
            ParticleData::DustTransition {
                from: from?,
                to: to?,
                scale: scale?,
            }
        }
        ParticleData::Color { .. } => ParticleData::Color {
            argb: fields.field("color", argb_color)?,
        },
        ParticleData::Spell { .. } => {
            let color = fields.field_or("color", -1, rgb_color);
            let power = fields.field_or("power", 1.0, float);
            ParticleData::Spell {
                color: color?,
                power: power?,
            }
        }
        ParticleData::Power { .. } => ParticleData::Power {
            power: fields.field_or("power", 1.0, float)?,
        },
        ParticleData::Geyser { .. } => ParticleData::Geyser {
            water_blocks: fields.field("water_blocks", positive)?,
        },
        ParticleData::GeyserBase { .. } => {
            let water_blocks = fields.field("water_blocks", positive);
            let burst = fields.field("burst_impulse_base", float);
            ParticleData::GeyserBase {
                water_blocks: water_blocks?,
                burst_impulse_base: burst?,
            }
        }
        ParticleData::SculkCharge { .. } => ParticleData::SculkCharge {
            roll: fields.field("roll", float)?,
        },
        ParticleData::Shriek { .. } => ParticleData::Shriek {
            delay: fields.field("delay", int)?,
        },
        ParticleData::Vibration { .. } => {
            let target = fields.field("destination", destination);
            let arrival = fields.field("arrival_in_ticks", int);
            ParticleData::Vibration {
                target: target?,
                arrival_ticks: arrival?,
            }
        }
        ParticleData::Trail { .. } => {
            let target = fields.field("target", numbers::<3>);
            let color = fields.field("color", rgb_color);
            let duration = fields.field("duration", positive);
            ParticleData::Trail {
                target: target?,
                color: color?,
                duration: duration?,
            }
        }
    })
}

/// The particle `raw` describes.
pub(super) fn parse(raw: &str) -> Result<ParticleOptions, CommandError> {
    let (name, options) = match raw.find('{') {
        Some(at) => (&raw[..at], &raw[at..]),
        None => (raw, "{}"),
    };
    let name = full_id(name);
    let id = ferrite_data::registries::id("minecraft:particle_type", &name)
        .ok_or_else(|| failure("particle.notFound", vec![name]))?;
    let invalid = |error: String| failure("particle.invalidOptions", vec![error]);
    let map = match ferrite_nbt::snbt::parse(options) {
        Ok(Tag::Compound(map)) => map,
        Ok(other) => return Err(invalid(format!("Not a map: {}", shown(&other)))),
        Err(error) => return Err(invalid(error.message().to_owned())),
    };
    if !ParticleData::has_options(id) {
        return Ok(ParticleOptions::new(id));
    }
    let mut fields = Fields {
        map: &map,
        errors: Vec::new(),
    };
    // Zeroed bytes decode to the option shape this particle carries.
    let shape = ParticleData::decode_for(id, &mut [0u8; 64].as_slice())
        .map_err(|error| invalid(error.to_string()))?;
    let read = match shape {
        ParticleData::Item { .. } => {
            let item = fields.field("item", item);
            item.map(|data| ParticleOptions { id, data })
        }
        shape => data(&mut fields, &shape).map(|data| ParticleOptions::from_data(id, &data)),
    };
    fields.errors.reverse();
    read.ok_or_else(|| invalid(fields.errors.join("; ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(raw: &str) -> ParticleData {
        parse(raw).unwrap().typed().unwrap()
    }

    #[test]
    fn options_are_read_for_every_shape() {
        assert_eq!(
            read("minecraft:dust{color:[1.0,0.0,0.0],scale:2.0}"),
            ParticleData::Dust {
                color: 0xFFFF_0000_u32 as i32,
                scale: 2.0
            }
        );
        assert_eq!(
            read("dust{color:255,scale:1b}"),
            ParticleData::Dust {
                color: 255,
                scale: 1.0
            }
        );
        let stone = i32::from(ferrite_data::blocks::default_state("minecraft:stone").unwrap());
        for text in ["'minecraft:stone'", "{id:stone,properties:{axis:x}}"] {
            assert_eq!(
                read(&format!("block{{block_state:{text}}}")),
                ParticleData::Block { state: stone }
            );
        }
        let log = ferrite_data::blocks::state_id("minecraft:oak_log", &[("axis", "x")]).unwrap();
        assert_eq!(
            read("block{block_state:{id:oak_log,properties:{axis:x}}}"),
            ParticleData::Block {
                state: i32::from(log)
            }
        );
        assert_eq!(
            read("vibration{destination:{type:block,pos:[I;1,2,3]},arrival_in_ticks:5}"),
            ParticleData::Vibration {
                target: VibrationTarget::Block(BlockPos::new(1, 2, 3).pack()),
                arrival_ticks: 5
            }
        );
        assert_eq!(
            read("trail{target:[1,2.5,3],color:5,duration:7}"),
            ParticleData::Trail {
                target: [1.0, 2.5, 3.0],
                color: 5,
                duration: 7
            }
        );
        assert_eq!(
            read("effect"),
            ParticleData::Spell {
                color: -1,
                power: 1.0
            }
        );
        let stone = i32::from(ferrite_item::item_id("minecraft:stone").unwrap());
        assert_eq!(
            read("item{item:stone}"),
            ParticleData::Item {
                item: stone,
                count: 1
            }
        );
        let named = parse("item{item:{id:stone,components:{damage:3}}}").unwrap();
        assert!(named.data.len() > 4, "{:?}", named.data);
        // What a particle without options is given does not matter.
        assert!(parse("flame{color:1}").unwrap().data.is_empty());
    }

    #[test]
    fn errors_list_the_last_field_first() {
        for (raw, expected) in [
            (
                "dust{b:1,a:'x y'}",
                "No key scale in MapLike[{a:\"x y\",b:1}]; No key color in MapLike[{a:\"x y\",b:1}]",
            ),
            (
                "dust{scale:9f,color:[1f,1f]}",
                "Value must be within range [0.01;4.0]: 9.0; Failed to parse either. First: Not a number; Second: Input is not a list of 3 elements",
            ),
            (
                "dust{scale:1,color:[1,2,x]}",
                "Failed to parse either. First: Not a number; Second: Not a number; Input is not a list of 3 elements",
            ),
            (
                "block{block_state:foo}",
                "Failed to parse either. First: Failed to parse either. First: Unknown registry key in ResourceKey[minecraft:root / minecraft:block]: minecraft:foo; Second: Not a map: \"foo\"; Second: Unknown registry key in ResourceKey[minecraft:root / minecraft:block]: minecraft:foo",
            ),
            (
                "item{item:air}",
                "Failed to parse either. First: Not a map: \"air\"; Second: Item must not be minecraft:air",
            ),
            (
                "item{item:{id:stone,count:0}}",
                "Value must be within range [1;99]: 0",
            ),
            (
                "vibration{destination:{type:entity},arrival_in_ticks:5}",
                "Entity position sources are not allowed",
            ),
        ] {
            let error = parse(raw).unwrap_err().to_string();
            assert_eq!(error, format!("Can't parse particle options: {expected}"));
        }
    }
}
