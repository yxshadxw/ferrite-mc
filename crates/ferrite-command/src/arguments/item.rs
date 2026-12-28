//! Items as arguments: `minecraft:item_stack` (`ItemParser`) and `minecraft:item_predicate`
//! (`ComponentPredicateParser`), with vanilla's complaints about them.

use ferrite_nbt::Tag;

use super::known;
use super::scan::read_identifier;
use super::snbt;
use super::snbt::Grammar;
use crate::error::{CommandSyntaxError, builtin, error_from, minecraft};
use crate::reader::StringReader;

/// Component types that are only sent to clients: commands do not know them.
const TRANSIENT: [&str; 3] = [
    "minecraft:map_post_processing",
    "minecraft:creative_slot_lock",
    "minecraft:additional_trade_cost",
];

/// An item with changes to its components.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemArgument {
    pub item: String,
    /// Component names and the values they get.
    pub set: Vec<(String, Tag)>,
    pub removed: Vec<String>,
}

fn unknown_item(reader: &StringReader, id: &str) -> CommandSyntaxError {
    error_from(
        "argument.item.id.invalid",
        vec![id.to_owned()],
        format!("Unknown item '{id}'"),
        reader,
    )
}

fn unknown_component(reader: &StringReader, id: &str) -> CommandSyntaxError {
    error_from(
        "arguments.item.component.unknown",
        vec![id.to_owned()],
        format!("Unknown item component '{id}'"),
        reader,
    )
}

fn expected_component(reader: &StringReader) -> CommandSyntaxError {
    error_from(
        "arguments.item.component.expected",
        Vec::new(),
        "Expected item component".to_owned(),
        reader,
    )
}

/// What is wrong with the value of a component, if vanilla would not take it.
pub fn malformed(component: &str, value: &Tag) -> Option<String> {
    let number = match value {
        Tag::Byte(v) => Some(i32::from(*v)),
        Tag::Short(v) => Some(i32::from(*v)),
        Tag::Int(v) => Some(*v),
        Tag::Long(v) => Some(*v as i32),
        Tag::Float(v) => Some(*v as i32),
        Tag::Double(v) => Some(*v as i32),
        _ => None,
    };
    let number_or = || number.ok_or_else(|| "Not a number".to_owned());
    let checked = match component {
        "minecraft:damage" | "minecraft:repair_cost" => {
            number_or().and_then(|value| match value >= 0 {
                true => Ok(()),
                false => Err(format!("Value must be non-negative: {value}")),
            })
        }
        "minecraft:max_damage" => number_or().and_then(|value| match value > 0 {
            true => Ok(()),
            false => Err(format!("Value must be positive: {value}")),
        }),
        "minecraft:max_stack_size" => {
            number_or().and_then(|value| match (1..=99).contains(&value) {
                true => Ok(()),
                false => Err(format!("Value must be within range [1;99]: {value}")),
            })
        }
        _ => Ok(()),
    };
    checked.err()
}

/// `arguments.item.component.malformed` at `reader`'s cursor.
pub fn malformed_component(
    reader: &StringReader,
    component: &str,
    reason: &str,
) -> CommandSyntaxError {
    error_from(
        "arguments.item.component.malformed",
        vec![component.to_owned(), reason.to_owned()],
        format!("Malformed '{component}' component: '{reason}'"),
        reader,
    )
}

fn component_type(
    reader: &mut StringReader,
    seen: &mut Vec<String>,
) -> Result<String, CommandSyntaxError> {
    if !reader.can_read() {
        return Err(expected_component(reader));
    }
    let start = reader.cursor();
    let id = read_identifier(reader)?;
    if known("minecraft:data_component_type", &id) == Some(false) || TRANSIENT.contains(&&*id) {
        reader.set_cursor(start);
        return Err(unknown_component(reader, &id));
    }
    if seen.contains(&id) {
        return Err(CommandSyntaxError::new(
            "arguments.item.component.repeated",
            vec![id.clone()],
            format!("Item component '{id}' was repeated, but only one value can be specified"),
        ));
    }
    seen.push(id.clone());
    Ok(id)
}

/// Reads one SNBT value.
fn value(reader: &mut StringReader) -> Result<Tag, CommandSyntaxError> {
    let start = reader.cursor();
    snbt::read(reader)?;
    ferrite_nbt::snbt::parse(&reader.string()[start..reader.cursor()])
        .map_err(|error| builtin::parse_exception(reader, error.message()))
}

impl ItemArgument {
    pub fn parse(reader: &mut StringReader) -> Result<Self, CommandSyntaxError> {
        let start = reader.cursor();
        let item = read_identifier(reader)?;
        if known("minecraft:item", &item) == Some(false) {
            reader.set_cursor(start);
            return Err(unknown_item(reader, &item));
        }
        let mut out = Self {
            item,
            set: Vec::new(),
            removed: Vec::new(),
        };
        if !reader.peek_is('[') {
            return Ok(out);
        }
        reader.skip();
        let mut seen = Vec::new();
        while reader.can_read() && !reader.peek_is(']') {
            reader.skip_whitespace();
            if reader.peek_is('!') {
                reader.skip();
                out.removed.push(component_type(reader, &mut seen)?);
                reader.skip_whitespace();
            } else {
                let component = component_type(reader, &mut seen)?;
                reader.skip_whitespace();
                reader.expect('=')?;
                reader.skip_whitespace();
                let start = reader.cursor();
                let value = value(reader)?;
                if let Some(reason) = malformed(&component, &value) {
                    reader.set_cursor(start);
                    return Err(malformed_component(reader, &component, &reason));
                }
                out.set.push((component, value));
                reader.skip_whitespace();
            }
            if !reader.peek_is(',') {
                break;
            }
            reader.skip();
            reader.skip_whitespace();
            if !reader.can_read() {
                return Err(expected_component(reader));
            }
        }
        reader.expect(']')?;
        Ok(out)
    }
}

/// The items a predicate is about.
#[derive(Debug, Clone, PartialEq)]
pub enum ItemKind {
    Any,
    Item(String),
    Tag(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ItemTest {
    /// `name`: the stack has the component.
    Has(String),
    /// `name=value`: the component has exactly this value. `minecraft:count` is a range.
    Is(String, Tag),
    /// `name~value`: a data component predicate.
    Matches(String, Tag),
}

/// `id[a,b=1|c~{},!d]`: every condition holds, each through one of its alternatives.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemPredicateArgument {
    pub kind: ItemKind,
    /// Alternatives with whether they are negated.
    pub conditions: Vec<Vec<(bool, ItemTest)>>,
}

impl ItemPredicateArgument {
    pub fn parse(reader: &mut StringReader) -> Result<Self, CommandSyntaxError> {
        let mut grammar = Grammar::new(reader);
        match predicate(&mut grammar) {
            Some(parsed) => {
                let end = grammar.cursor();
                reader.set_cursor(end);
                Ok(parsed)
            }
            None => Err(grammar.error()),
        }
    }
}

/// Looks an id up; what is wrong with it counts where it starts.
fn lookup<T>(
    g: &mut Grammar,
    check: impl FnOnce(&StringReader, String) -> Result<T, CommandSyntaxError>,
) -> Option<T> {
    g.space();
    let start = g.cursor();
    let mut reader = g.reader();
    let found = match read_identifier(&mut reader) {
        Ok(_) if reader.cursor() == start => Err(minecraft::id_invalid(&reader)),
        Ok(id) => check(&reader, id),
        Err(_) => {
            reader.set_cursor(start);
            Err(minecraft::id_invalid(&reader))
        }
    };
    match found {
        Ok(found) => {
            g.set_cursor(reader.cursor());
            Some(found)
        }
        Err(error) => {
            g.complain_with(start, error);
            None
        }
    }
}

fn predicate(g: &mut Grammar) -> Option<ItemPredicateArgument> {
    let kind = item_kind(g)?;
    let mut conditions = Vec::new();
    if g.symbol(&['[']).is_some() {
        while let Some(alternatives) = g.attempt(alternatives) {
            conditions.push(alternatives);
            if g.symbol(&[',']).is_none() {
                break;
            }
        }
        g.symbol(&[']'])?;
    }
    Some(ItemPredicateArgument { kind, conditions })
}

fn item_kind(g: &mut Grammar) -> Option<ItemKind> {
    let item = g.attempt(|g| {
        lookup(g, |reader, id| match known("minecraft:item", &id) {
            Some(false) => Err(unknown_item(reader, &id)),
            _ => Ok(ItemKind::Item(id)),
        })
    });
    if item.is_some() {
        return item;
    }
    if g.symbol(&['#']).is_some() {
        return lookup(g, |reader, id| {
            match super::known_tag("minecraft:item", &id) {
                false => Err(error_from(
                    "arguments.item.tag.unknown",
                    vec![id.clone()],
                    format!("Unknown item tag '{id}'"),
                    reader,
                )),
                true => Ok(ItemKind::Tag(id)),
            }
        });
    }
    g.symbol(&['*']).map(|_| ItemKind::Any)
}

fn alternatives(g: &mut Grammar) -> Option<Vec<(bool, ItemTest)>> {
    let mut out = vec![term(g)?];
    loop {
        let more = g.attempt(|g| {
            g.symbol(&['|'])?;
            term(g)
        });
        match more {
            Some(test) => out.push(test),
            None => return Some(out),
        }
    }
}

fn term(g: &mut Grammar) -> Option<(bool, ItemTest)> {
    if let Some(test) = g.attempt(test) {
        return Some((false, test));
    }
    g.symbol(&['!'])?;
    test(g).map(|test| (true, test))
}

fn test(g: &mut Grammar) -> Option<ItemTest> {
    let component = |g: &mut Grammar| {
        lookup(g, |reader, id| {
            let missing = known("minecraft:data_component_type", &id) == Some(false);
            match (missing || TRANSIENT.contains(&&*id)) && id != "minecraft:count" {
                true => Err(unknown_component(reader, &id)),
                false => Ok(id),
            }
        })
    };
    let start = g.cursor();
    let name = component(g);
    let after = g.cursor();
    if let Some(name) = &name
        && g.symbol(&['=']).is_some()
    {
        let value = tag(g)?;
        let reason = match name == "minecraft:count" {
            true => bad_range(&value),
            false => malformed(name, &value),
        };
        if let Some(reason) = reason {
            let error = malformed_component(&g.reader(), name, &reason);
            g.complain_with(g.cursor(), error);
            return None;
        }
        return Some(ItemTest::Is(name.clone(), value));
    }
    g.set_cursor(start);
    let predicate = lookup(g, |reader, id| {
        let listed = |registry: &str| known(registry, &id) != Some(false);
        let found = id == "minecraft:count"
            || listed("minecraft:data_component_predicate_type")
            || listed("minecraft:data_component_type");
        match found {
            true => Ok(id),
            false => Err(error_from(
                "arguments.item.predicate.unknown",
                vec![id.clone()],
                format!("Unknown item predicate '{id}'"),
                reader,
            )),
        }
    });
    if let Some(predicate) = predicate
        && g.symbol(&['~']).is_some()
    {
        let value = tag(g)?;
        let reason = match predicate == "minecraft:count" {
            true => bad_range(&value),
            false => None,
        };
        if let Some(reason) = reason {
            let error = error_from(
                "arguments.item.predicate.malformed",
                vec![predicate.clone(), reason.clone()],
                format!("Malformed '{predicate}' predicate: '{reason}'"),
                &g.reader(),
            );
            g.complain_with(g.cursor(), error);
            return None;
        }
        return Some(ItemTest::Matches(predicate, value));
    }
    g.set_cursor(after);
    name.map(ItemTest::Has)
}

/// Whether a value is no `MinMaxBounds.Ints`.
fn bad_range(value: &Tag) -> Option<String> {
    let number = |tag: &Tag| {
        matches!(
            tag,
            Tag::Byte(_)
                | Tag::Short(_)
                | Tag::Int(_)
                | Tag::Long(_)
                | Tag::Float(_)
                | Tag::Double(_)
        )
    };
    let fine = match value {
        Tag::Compound(range) => ["min", "max"]
            .iter()
            .all(|end| range.get(*end).is_none_or(number)),
        value => number(value),
    };
    (!fine).then(|| "Not a number".to_owned())
}

/// An SNBT value; its own complaint counts where it starts.
fn tag(g: &mut Grammar) -> Option<Tag> {
    g.space();
    let start = g.cursor();
    let mut reader = g.reader();
    match value(&mut reader) {
        Ok(value) => {
            g.set_cursor(reader.cursor());
            Some(value)
        }
        Err(error) => {
            g.complain_with(start, error);
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stack(text: &str) -> Result<ItemArgument, CommandSyntaxError> {
        ItemArgument::parse(&mut StringReader::new(text.to_owned()))
    }

    fn predicate(text: &str) -> Result<ItemPredicateArgument, CommandSyntaxError> {
        ItemPredicateArgument::parse(&mut StringReader::new(text.to_owned()))
    }

    #[test]
    fn stacks_set_and_remove_components() {
        let item = stack("stone[damage=5, minecraft:custom_name='a,]b' ,!lore] 3").unwrap();
        assert_eq!(item.item, "minecraft:stone");
        assert_eq!(
            item.set,
            [
                ("minecraft:damage".to_owned(), Tag::Int(5)),
                (
                    "minecraft:custom_name".to_owned(),
                    Tag::String("a,]b".to_owned())
                ),
            ]
        );
        assert_eq!(item.removed, ["minecraft:lore"]);
        assert_eq!(stack("stone[]").unwrap().set, []);
    }

    #[test]
    fn predicates_have_alternatives() {
        let parsed = predicate("#logs[damage=1|!lore, count~{min:2}, enchantments]").unwrap();
        assert_eq!(parsed.kind, ItemKind::Tag("minecraft:logs".to_owned()));
        assert_eq!(
            parsed.conditions[0],
            [
                (
                    false,
                    ItemTest::Is("minecraft:damage".to_owned(), Tag::Int(1))
                ),
                (true, ItemTest::Has("minecraft:lore".to_owned())),
            ]
        );
        assert!(matches!(
            &parsed.conditions[1][..],
            [(false, ItemTest::Matches(name, _))] if name == "minecraft:count"
        ));
        assert_eq!(parsed.conditions.len(), 3);
        assert_eq!(predicate("*").unwrap().kind, ItemKind::Any);
    }

    #[test]
    fn errors_say_where() {
        for (text, message, at) in [
            ("stone[", "Expected ']'", 6),
            ("stone[damage]", "Expected '='", 12),
            ("stone[damage=]", "Expected a valid unquoted string", 13),
            (
                "stone[damage=a]",
                "Malformed 'minecraft:damage' component: 'Not a number'",
                13,
            ),
        ] {
            let error = stack(text).unwrap_err();
            assert_eq!(
                (error.message(), error.cursor()),
                (message, Some(at)),
                "{text}"
            );
        }
        for (text, message, at) in [
            ("*[", "Invalid ID", 2),
            ("*[damage", "Expected literal =", 8),
            ("*[damage=1", "Expected literal |", 10),
            (
                "*[damage=a]",
                "Malformed 'minecraft:damage' component: 'Not a number'",
                10,
            ),
        ] {
            let error = predicate(text).unwrap_err();
            assert_eq!(
                (error.message(), error.cursor()),
                (message, Some(at)),
                "{text}"
            );
        }
    }
}
