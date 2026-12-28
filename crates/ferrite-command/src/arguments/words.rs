//! Arguments that are one word out of a known set, ids of registry entries, and the other
//! parsers of the game that need no more than their text checked.

use super::item::{ItemArgument, ItemPredicateArgument};
use super::scan::{read_identifier, read_token};
use super::{known, range, snbt};
use crate::error::{CommandSyntaxError, builtin, error_from, minecraft};
use crate::reader::{ARGUMENT_SEPARATOR, StringReader};

type Checked = Result<(), CommandSyntaxError>;

const COLORS: [&str; 16] = [
    "black",
    "dark_blue",
    "dark_green",
    "dark_aqua",
    "dark_red",
    "dark_purple",
    "gold",
    "gray",
    "dark_gray",
    "blue",
    "green",
    "aqua",
    "red",
    "light_purple",
    "yellow",
    "white",
];

/// Reads an argument of the parser `parser`, leaving the cursor behind it.
pub(super) fn read(parser: &str, reader: &mut StringReader) -> Checked {
    let name = parser.strip_prefix("minecraft:").unwrap_or(parser);
    match name {
        "item_stack" => {
            // Every complaint of the item parser keeps its own cursor.
            ItemArgument::parse(reader)?;
        }
        "item_predicate" => {
            ItemPredicateArgument::parse(reader)?;
        }
        "nbt_tag" | "style" => {
            snbt::read(reader)?;
        }
        "nbt_compound_tag" => snbt::read_compound(reader)?,
        "nbt_path" => nbt_path(reader)?,
        "int_range" => {
            range::read_ints(reader)?;
        }
        "float_range" => {
            range::read_doubles(reader)?;
        }
        "particle" => {
            let id = read_identifier(reader)?;
            if known("minecraft:particle_type", &id) == Some(false) {
                let message = format!("Unknown particle: {id}");
                return Err(error_from("particle.notFound", vec![id], message, reader));
            }
            if reader.peek_is('{') {
                snbt::read(reader)?;
            }
        }
        "scoreboard_slot" => word(
            reader,
            "argument.scoreboardDisplaySlot.invalid",
            |id| format!("Unknown display slot '{id}'"),
            |id| {
                matches!(id, "list" | "sidebar" | "below_name")
                    || (id.strip_prefix("sidebar.team.")).is_some_and(|id| COLORS.contains(&id))
            },
        )?,
        "team_color" => word(
            reader,
            "argument.color.invalid",
            |id| format!("Unknown color '{id}'"),
            |id| COLORS.contains(&id),
        )?,
        "swing_animation" => word(
            reader,
            "argument.swing_animation.invalid",
            |id| format!("Unknown swing animation type: {id}"),
            |id| ["none", "whack", "stab"].contains(&id),
        )?,
        "heightmap" => one_of(
            reader,
            &[
                "world_surface",
                "ocean_floor",
                "motion_blocking",
                "motion_blocking_no_leaves",
            ],
        )?,
        "template_mirror" => one_of(reader, &["none", "left_right", "front_back"])?,
        "template_rotation" => one_of(
            reader,
            &["none", "clockwise_90", "180", "counterclockwise_90"],
        )?,
        "objective" | "team" => {
            reader.read_unquoted_string();
        }
        "objective_criteria" => {
            let start = reader.cursor();
            let id = reader.read_until_separator().to_owned();
            if !criterion(&id) {
                reader.set_cursor(start);
                let message = format!("Unknown criterion '{id}'");
                let key = "argument.criteria.invalid";
                return Err(error_from(key, vec![id], message, reader));
            }
        }
        "operation" => {
            let start = reader.clone();
            let known = ["=", "+=", "-=", "*=", "/=", "%=", "<", ">", "><"];
            if !known.contains(&reader.read_until_separator()) {
                let error = CommandSyntaxError::new(
                    "arguments.operation.invalid",
                    Vec::new(),
                    "Invalid operation".to_owned(),
                );
                // Only a missing operation is pointed at.
                return Err(match start.can_read() {
                    true => error,
                    false => error.with_context(&start),
                });
            }
        }
        "swizzle" => {
            let mut seen = Vec::new();
            while let Some(axis) = reader.peek().filter(|c| *c != ARGUMENT_SEPARATOR) {
                reader.skip();
                if !matches!(axis, 'x' | 'y' | 'z') || seen.contains(&axis) {
                    return Err(error_from(
                        "arguments.swizzle.invalid",
                        Vec::new(),
                        "Invalid swizzle: expected combination of 'x', 'y' and 'z'".to_owned(),
                        reader,
                    ));
                }
                seen.push(axis);
            }
        }
        "uuid" => {
            let text = reader.remaining();
            let end = text
                .find(|c: char| !c.is_ascii_hexdigit() && c != '-')
                .unwrap_or(text.len());
            let groups: Vec<&str> = text[..end].split('-').collect();
            let fine = |group: &&str| (1..=16).contains(&group.len());
            if groups.len() != 5 || !groups.iter().all(fine) || end > 36 {
                return Err(error_from(
                    "argument.uuid.invalid",
                    Vec::new(),
                    "Invalid UUID".to_owned(),
                    reader,
                ));
            }
            reader.set_cursor(reader.cursor() + end);
        }
        "hex_color" => {
            let text = reader.read_unquoted_string().to_owned();
            if !matches!(text.len(), 3 | 6) {
                let message = format!("Invalid hex color code '{text}'");
                let key = "argument.hexcolor.invalid";
                return Err(error_from(key, vec![text], message, reader));
            }
            // Java's complaint about a digit, which vanilla lets through as an exception.
            let step = text.len() / 3;
            for at in (0..text.len()).step_by(step) {
                let digits = &text[at..at + step];
                if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
                    let reason = format!("Error at index 0 in: \"{digits}\"");
                    return Err(builtin::parse_exception(reader, &reason));
                }
            }
        }
        "item_slot" => {
            let id = reader.read_until_separator().to_owned();
            let (key, message) = match slots(&id) {
                Some(1) => return Ok(()),
                Some(_) => (
                    "slot.only_single_allowed",
                    format!("Only single slots allowed: got '{id}'"),
                ),
                None => ("slot.unknown", format!("Unknown slot '{id}'")),
            };
            return Err(error_from(key, vec![id], message, reader));
        }
        "slot_source" => {
            let start = reader.cursor();
            if slots(reader.read_until_separator()).is_some() {
                return Ok(());
            }
            reader.set_cursor(start);
            let id = resource_or_id(reader)?;
            if let Some(id) = id.filter(|id| id.starts_with("minecraft:")) {
                return Err(no_such_element(reader, &id, "minecraft:slot_source"));
            }
        }
        "function" => {
            if reader.peek_is('#') {
                reader.skip();
            }
            read_identifier(reader)?;
        }
        "loot_table"
        | "loot_predicate"
        | "loot_modifier"
        | "feature"
        | "dialog"
        | "context_int_provider"
        | "context_float_provider" => {
            resource_or_id(reader)?;
        }
        _ => {
            read_token(reader)?;
        }
    }
    Ok(())
}

/// Reads an id, or an inline value (`None`).
fn resource_or_id(reader: &mut StringReader) -> Result<Option<String>, CommandSyntaxError> {
    let start = reader.cursor();
    if let Ok(id) = read_identifier(reader)
        && reader.cursor() > start
    {
        return Ok(Some(id));
    }
    reader.set_cursor(start);
    if !reader.can_read() {
        return Err(minecraft::id_invalid(reader));
    }
    snbt::read(reader).map(|_| None)
}

/// `argument.resource_or_id.no_such_element` at `reader`'s cursor.
pub fn no_such_element(reader: &StringReader, id: &str, registry: &str) -> CommandSyntaxError {
    error_from(
        "argument.resource_or_id.no_such_element",
        vec![id.to_owned(), registry.to_owned()],
        format!("Can't find element '{id}' in registry '{registry}'"),
        reader,
    )
}

/// An unquoted word `accepts` knows.
fn word(
    reader: &mut StringReader,
    key: &'static str,
    message: impl FnOnce(&str) -> String,
    accepts: impl FnOnce(&str) -> bool,
) -> Checked {
    let id = reader.read_unquoted_string().to_owned();
    if accepts(&id) {
        return Ok(());
    }
    let message = message(&id);
    Err(error_from(key, vec![id], message, reader))
}

fn one_of(reader: &mut StringReader, names: &[&str]) -> Checked {
    word(
        reader,
        "argument.enum.invalid",
        |id| format!("Invalid value '{id}'"),
        |id| names.contains(&id),
    )
}

/// `ObjectiveCriteria.byName`: a criterion of its own, or `type:stat` with dots in both ids.
fn criterion(name: &str) -> bool {
    const PLAIN: [&str; 11] = [
        "dummy",
        "trigger",
        "deathCount",
        "playerKillCount",
        "totalKillCount",
        "health",
        "food",
        "air",
        "armor",
        "xp",
        "level",
    ];
    let of_team = ["teamkill.", "killedByTeam."]
        .iter()
        .find_map(|prefix| name.strip_prefix(prefix))
        .is_some_and(|color| COLORS.contains(&color));
    if PLAIN.contains(&name) || of_team {
        return true;
    }
    let Some((kind, stat)) = name.split_once(':') else {
        return false;
    };
    let id = |text: &str| match text.split_once('.') {
        Some(("", path)) => format!("minecraft:{path}"),
        Some((namespace, path)) => format!("{namespace}:{path}"),
        None => format!("minecraft:{text}"),
    };
    let registry = match id(kind).as_str() {
        "minecraft:custom" => "minecraft:custom_stat",
        "minecraft:mined" => "minecraft:block",
        "minecraft:killed" | "minecraft:killed_by" => "minecraft:entity_type",
        "minecraft:broken"
        | "minecraft:crafted"
        | "minecraft:dropped"
        | "minecraft:picked_up"
        | "minecraft:used" => "minecraft:item",
        _ => return false,
    };
    known(registry, &id(stat)) != Some(false)
}

/// How many slots the range `name` has (`SlotRanges`).
fn slots(name: &str) -> Option<usize> {
    const RANGES: [(&str, usize); 8] = [
        ("container.", 54),
        ("hotbar.", 9),
        ("inventory.", 27),
        ("enderchest.", 27),
        ("mob.inventory.", 8),
        ("horse.", 15),
        ("player.crafting.", 4),
        // Not a range of its own; named here for its `*`.
        ("weapon.", 0),
    ];
    match name {
        "contents" | "weapon" | "weapon.mainhand" | "weapon.offhand" | "armor.head"
        | "armor.chest" | "armor.legs" | "armor.feet" | "armor.body" | "saddle" | "horse.chest"
        | "player.cursor" => return Some(1),
        "weapon.*" => return Some(2),
        "armor.*" => return Some(5),
        _ => {}
    }
    let (rest, size) = RANGES
        .iter()
        .find_map(|(prefix, size)| Some((name.strip_prefix(prefix)?, *size)))?;
    if rest == "*" {
        return Some(size);
    }
    let index: usize = rest.parse().ok()?;
    (index < size && index.to_string() == rest).then_some(1)
}

/// `NbtPathArgument.parse`: nodes with dots between them.
fn nbt_path(reader: &mut StringReader) -> Checked {
    let invalid = |reader: &StringReader| {
        error_from(
            "arguments.nbtpath.node.invalid",
            Vec::new(),
            "Invalid NBT path element".to_owned(),
            reader,
        )
    };
    let mut first = true;
    while let Some(c) = reader.peek().filter(|c| *c != ARGUMENT_SEPARATOR) {
        match c {
            '[' => {
                reader.skip();
                match reader.peek() {
                    None => {
                        // Vanilla looks past the end of the command here.
                        let end = reader.string().encode_utf16().count();
                        let reason = format!("Index {end} out of bounds for length {end}");
                        return Err(builtin::parse_exception(reader, &reason));
                    }
                    Some('{') => {
                        snbt::read_compound(reader)?;
                        reader.expect(']')?;
                    }
                    Some(']') => reader.skip(),
                    Some(_) => {
                        reader.read_int()?;
                        reader.expect(']')?;
                    }
                }
            }
            '{' => {
                if !first {
                    return Err(invalid(reader));
                }
                snbt::read_compound(reader)?;
            }
            _ => {
                let empty = if matches!(c, '"' | '\'') {
                    reader.read_string()?.is_empty()
                } else {
                    let start = reader.cursor();
                    let ends = [' ', '"', '\'', '[', ']', '.', '{', '}'];
                    while reader.peek().is_some_and(|c| !ends.contains(&c)) {
                        reader.skip();
                    }
                    reader.cursor() == start
                };
                if empty {
                    return Err(invalid(reader));
                }
                if reader.peek_is('{') {
                    snbt::read_compound(reader)?;
                }
            }
        }
        first = false;
        if !matches!(reader.peek(), None | Some(ARGUMENT_SEPARATOR | '[' | '{')) {
            reader.expect('.')?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(parser: &str, text: &str) -> Result<usize, (String, Option<usize>)> {
        let mut reader = StringReader::new(text.to_owned());
        read(&format!("minecraft:{parser}"), &mut reader)
            .map(|()| reader.cursor())
            .map_err(|error| (error.message().to_owned(), error.cursor()))
    }

    #[test]
    fn known_words_pass() {
        for (parser, text, end) in [
            ("scoreboard_slot", "sidebar.team.dark_red x", 21),
            ("team_color", "light_purple", 12),
            ("heightmap", "motion_blocking run", 15),
            ("objective_criteria", "killedByTeam.gold", 17),
            (
                "objective_criteria",
                "minecraft.custom:minecraft.jump 1",
                31,
            ),
            ("operation", ">< b", 2),
            ("swizzle", "xz run", 2),
            ("uuid", "1-2-3-4-5 x", 9),
            ("hex_color", "FFAA00", 6),
            ("item_slot", "hotbar.8", 8),
            ("slot_source", "container.* stone", 11),
            ("nbt_path", "a.\"b c\"[0].d{x:1}[{y:2}] set", 24),
            ("function", "#a:b", 4),
            ("loot_table", "{pools:[]} x", 10),
        ] {
            assert_eq!(check(parser, text), Ok(end), "{parser} {text}");
        }
    }

    #[test]
    fn unknown_words_are_named() {
        for (parser, text, message, at) in [
            (
                "scoreboard_slot",
                "foo",
                "Unknown display slot 'foo'",
                Some(3),
            ),
            ("team_color", "foo", "Unknown color 'foo'", Some(3)),
            ("heightmap", "foo x", "Invalid value 'foo'", Some(3)),
            (
                "objective_criteria",
                "foo",
                "Unknown criterion 'foo'",
                Some(0),
            ),
            ("operation", "foo", "Invalid operation", None),
            (
                "swizzle",
                "xx run",
                "Invalid swizzle: expected combination of 'x', 'y' and 'z'",
                Some(2),
            ),
            ("uuid", "foo", "Invalid UUID", Some(0)),
            ("item_slot", "hotbar.9", "Unknown slot 'hotbar.9'", Some(8)),
            (
                "item_slot",
                "hotbar.*",
                "Only single slots allowed: got 'hotbar.*'",
                Some(8),
            ),
            (
                "slot_source",
                "foo stone",
                "Can't find element 'minecraft:foo' in registry 'minecraft:slot_source'",
                Some(3),
            ),
            ("nbt_path", "a..b", "Invalid NBT path element", Some(2)),
            ("nbt_path", "a[x]", "Expected integer", Some(2)),
        ] {
            let expected = (message.to_owned(), at);
            assert_eq!(check(parser, text), Err(expected), "{parser} {text}");
        }
    }
}
