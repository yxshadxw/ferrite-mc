//! Blocks as arguments (`BlockStateParser`): `id[property=value]{nbt}`, or `#tag[...]` when
//! testing.

use ferrite_data::blocks;

use super::scan::read_identifier;
use super::{BlockStateValue, known_tag, snbt};
use crate::error::{CommandSyntaxError, error_from};
use crate::reader::StringReader;

type Read<T> = Result<T, CommandSyntaxError>;

/// Reads a block; `testing` allows tags.
pub fn parse_block(reader: &mut StringReader, testing: bool) -> Read<BlockStateValue> {
    let start = reader.cursor();
    let tag = reader.peek_is('#');
    if tag {
        if !testing {
            return Err(error_from(
                "argument.block.tag.disallowed",
                Vec::new(),
                "Tags aren't allowed here; only actual blocks are".to_owned(),
                reader,
            ));
        }
        reader.skip();
    }
    let id = read_identifier(reader)?;
    let unknown = match tag {
        true => (!known_tag("minecraft:block", &id)).then_some((
            "arguments.block.tag.unknown",
            format!("Unknown block tag '{id}'"),
        )),
        false => missing(&id).then_some((
            "argument.block.id.invalid",
            format!("Unknown block type '{id}'"),
        )),
    };
    if let Some((key, message)) = unknown {
        reader.set_cursor(start);
        return Err(error_from(key, vec![id], message, reader));
    }
    let properties = match reader.peek_is('[') {
        // Blocks this build knows nothing about are left to the game.
        true => parse_properties(reader, &id, tag || blocks::default_state(&id).is_none())?,
        false => Vec::new(),
    };
    let nbt = if reader.peek_is('{') {
        let start = reader.cursor();
        snbt::read_compound(reader)?;
        Some(reader.string()[start..reader.cursor()].to_owned())
    } else {
        None
    };
    Ok(BlockStateValue {
        id: if tag { format!("#{id}") } else { id },
        properties,
        nbt,
    })
}

fn missing(id: &str) -> bool {
    id.starts_with("minecraft:")
        && blocks::default_state("minecraft:stone").is_some()
        && blocks::default_state(id).is_none()
}

/// Reads `[a=b,...]`; `vague` properties are not checked against a block.
fn parse_properties(
    reader: &mut StringReader,
    id: &str,
    vague: bool,
) -> Read<Vec<(String, String)>> {
    let unclosed = |reader: &StringReader| {
        error_from(
            "argument.block.property.unclosed",
            Vec::new(),
            "Expected closing ] for block state properties".to_owned(),
            reader,
        )
    };
    let mut out: Vec<(String, String)> = Vec::new();
    let known = blocks::default_state(id)
        .and_then(blocks::state)
        .map_or(&[][..], |(_, properties)| properties);
    let mut value_start = None;
    reader.skip();
    reader.skip_whitespace();
    while reader.can_read() && !reader.peek_is(']') {
        reader.skip_whitespace();
        let start = reader.cursor();
        let key = reader.read_string()?;
        let wrong = if !vague && !known.iter().any(|(name, _)| *name == key) {
            Some((
                "argument.block.property.unknown",
                vec![id.to_owned(), key.clone()],
                format!("Block {id} does not have property '{key}'"),
            ))
        } else if out.iter().any(|(name, _)| *name == key) {
            Some((
                "argument.block.property.duplicate",
                vec![key.clone(), id.to_owned()],
                format!("Property '{key}' can only be set once for block {id}"),
            ))
        } else {
            None
        };
        if let Some((name, args, message)) = wrong {
            reader.set_cursor(start);
            return Err(error_from(name, args, message, reader));
        }
        reader.skip_whitespace();
        if !reader.peek_is('=') {
            if vague {
                reader.set_cursor(start);
            }
            return Err(error_from(
                "argument.block.property.novalue",
                vec![key.clone(), id.to_owned()],
                format!("Expected value for property '{key}' on block {id}"),
                reader,
            ));
        }
        reader.skip();
        reader.skip_whitespace();
        let start = reader.cursor();
        let value = reader.read_string()?;
        if !vague && blocks::state_id(id, &[(&key, &value)]).is_none() {
            reader.set_cursor(start);
            return Err(error_from(
                "argument.block.property.invalid",
                vec![id.to_owned(), value.clone(), key.clone()],
                format!("Block {id} does not accept '{value}' for {key} property"),
                reader,
            ));
        }
        out.push((key, value));
        value_start = Some(start);
        reader.skip_whitespace();
        if reader.can_read() {
            value_start = None;
            if !reader.peek_is(',') {
                if !reader.peek_is(']') {
                    return Err(unclosed(reader));
                }
                break;
            }
            reader.skip();
        }
    }
    if !reader.can_read() {
        if let Some(start) = value_start.filter(|_| vague) {
            reader.set_cursor(start);
        }
        return Err(unclosed(reader));
    }
    reader.skip();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn properties_are_checked() {
        if blocks::default_state("stone").is_none() {
            return; // no extracted vanilla data on this machine
        }
        let parse = |text: &str, testing| {
            parse_block(&mut StringReader::new(text.to_owned()), testing)
                .map_err(|error| (error.message().to_owned(), error.cursor().unwrap()))
        };
        let value = parse("oak_log[ axis = x ]{a:1} b", false).unwrap();
        assert_eq!(value.properties, [("axis".to_owned(), "x".to_owned())]);
        assert_eq!(value.nbt.as_deref(), Some("{a:1}"));
        assert_eq!(parse("#logs[foo=1]", true).unwrap().id, "#minecraft:logs");
        for (text, testing, message, at) in [
            ("foo", false, "Unknown block type 'minecraft:foo'", 0),
            ("#foo", true, "Unknown block tag 'minecraft:foo'", 0),
            (
                "#logs",
                false,
                "Tags aren't allowed here; only actual blocks are",
                0,
            ),
            (
                "stone[foo=1]",
                false,
                "Block minecraft:stone does not have property 'foo'",
                6,
            ),
            (
                "oak_log[axis=q]",
                false,
                "Block minecraft:oak_log does not accept 'q' for axis property",
                13,
            ),
            (
                "oak_log[axis]",
                false,
                "Expected value for property 'axis' on block minecraft:oak_log",
                12,
            ),
            (
                "oak_log[axis=x",
                false,
                "Expected closing ] for block state properties",
                14,
            ),
            (
                "oak_log[axis=x,axis=y]",
                false,
                "Property 'axis' can only be set once for block minecraft:oak_log",
                15,
            ),
        ] {
            assert_eq!(parse(text, testing).unwrap_err(), (message.to_owned(), at));
        }
    }
}
