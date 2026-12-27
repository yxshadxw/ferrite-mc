//! NBT as the colored text of `/data get` (vanilla `TextComponentTagVisitor`).

use ferrite_nbt::{Compound, List, Tag, snbt};

/// `MAX_LENGTH` and `MAX_DEPTH`: what goes beyond is shown as `<...>`.
const MAX_LENGTH: usize = 128;
const MAX_DEPTH: usize = 64;

#[derive(Default)]
struct Writer {
    parts: Vec<(String, Option<&'static str>)>,
}

/// The keys in the order a `java.util.HashMap` gives them, as vanilla's compounds do.
fn java_order(map: &Compound) -> Vec<&String> {
    let mut capacity = 16_usize;
    while map.len() * 4 > capacity * 3 {
        capacity *= 2;
    }
    let mut keys: Vec<(usize, &String)> = map
        .keys()
        .map(|key| {
            let hash = key
                .encode_utf16()
                .fold(0_u32, |hash, c| hash.wrapping_mul(31).wrapping_add(c.into()));
            (((hash ^ (hash >> 16)) as usize) & (capacity - 1), key)
        })
        .collect();
    keys.sort_by_key(|(bucket, _)| *bucket);
    keys.into_iter().map(|(_, key)| key).collect()
}

fn is_simple(key: &str) -> bool {
    !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'+' | b'-'))
}

impl Writer {
    fn plain(&mut self, text: &str) {
        match self.parts.last_mut() {
            Some((last, None)) => last.push_str(text),
            _ => self.parts.push((text.to_owned(), None)),
        }
    }

    fn colored(&mut self, text: impl Into<String>, color: &'static str) {
        self.parts.push((text.into(), Some(color)));
    }

    fn quoted(&mut self, text: &str, color: &'static str) {
        let quoted = snbt::format(&Tag::String(text.to_owned()));
        let quote = &quoted[..1];
        self.plain(quote);
        self.colored(&quoted[1..quoted.len() - 1], color);
        self.plain(quote);
    }

    /// A number as SNBT writes it: gold digits, and its red type letter.
    fn number(&mut self, tag: &Tag) {
        let text = snbt::format(tag);
        let digits = match tag {
            Tag::Int(_) => text.as_str(),
            _ => text.trim_end_matches(|c: char| c.is_ascii_alphabetic()),
        };
        self.colored(digits, "gold");
        if digits.len() < text.len() {
            self.colored(&text[digits.len()..], "red");
        }
    }

    fn array(&mut self, letter: &'static str, items: impl ExactSizeIterator<Item = Tag>) {
        let len = items.len();
        self.plain("[");
        self.colored(letter, "red");
        self.plain(";");
        for (index, item) in items.take(MAX_LENGTH).enumerate() {
            self.plain(" ");
            self.number(&item);
            if index + 1 != len {
                self.plain(",");
            }
        }
        if len > MAX_LENGTH {
            self.colored("<...>", "gray");
        }
        self.plain("]");
    }

    fn list(&mut self, items: Vec<Tag>, depth: usize) {
        if items.is_empty() {
            return self.plain("[]");
        }
        self.plain("[");
        if depth >= MAX_DEPTH {
            self.colored("<...>", "gray");
            return self.plain("]");
        }
        // Up to seven numbers stay on one line, which is not cut off; it is never that long.
        let len = items.len();
        for (index, item) in items.iter().take(MAX_LENGTH).enumerate() {
            self.tag(item, depth + 1);
            if index + 1 != len {
                self.plain(", ");
            }
        }
        if len > MAX_LENGTH {
            self.colored("<...>", "gray");
        }
        self.plain("]");
    }

    fn tag(&mut self, tag: &Tag, depth: usize) {
        match tag {
            Tag::String(text) => self.quoted(text, "green"),
            Tag::ByteArray(v) => self.array("B", v.iter().map(|v| Tag::Byte(*v as _))),
            Tag::IntArray(v) => self.array("I", v.iter().map(|v| Tag::Int(*v))),
            Tag::LongArray(v) => self.array("L", v.iter().map(|v| Tag::Long(*v))),
            Tag::List(list) => self.list(super::nbt_path::elements(list), depth),
            Tag::Compound(map) if map.is_empty() => self.plain("{}"),
            Tag::Compound(_) if depth >= MAX_DEPTH => {
                self.plain("{");
                self.colored("<...>", "gray");
                self.plain("}");
            }
            Tag::Compound(map) => {
                self.plain("{");
                for (index, key) in java_order(map).into_iter().enumerate() {
                    if index > 0 {
                        self.plain(", ");
                    }
                    if is_simple(key) {
                        self.colored(key.as_str(), "aqua");
                    } else {
                        self.quoted(key, "aqua");
                    }
                    self.plain(": ");
                    self.tag(&map[key], depth + 1);
                }
                self.plain("}");
            }
            number => self.number(number),
        }
    }
}

/// The text without colors, for the console, and the colored component's source.
pub fn pretty(tag: &Tag) -> (String, String) {
    let mut writer = Writer::default();
    writer.tag(tag, 0);
    let plain = writer.parts.iter().map(|(text, _)| text.as_str()).collect();
    let extra = writer
        .parts
        .into_iter()
        .map(|(text, color)| {
            let mut part = Compound::new();
            part.insert("text".into(), Tag::String(text));
            if let Some(color) = color {
                part.insert("color".into(), Tag::String(color.into()));
            }
            part
        })
        .collect();
    let mut root = Compound::new();
    root.insert("text".into(), Tag::String(String::new()));
    root.insert("extra".into(), Tag::List(List::Compound(extra)));
    let source = snbt::format(&Tag::Compound(root));
    (plain, ferrite_protocol::types::PlainText::rich(&source).0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_is_spaced_and_in_the_order_of_a_java_map() {
        let tag =
            snbt::parse("{id:\"minecraft:stone\",count:1,l:[1b,2b],u:[I;1,2],\"a b\":2.5d}").unwrap();
        let (plain, rich) = pretty(&tag);
        for part in [
            "l: [1b, 2b]",
            "u: [I; 1, 2]",
            "\"a b\": 2.5d",
            "id: \"minecraft:stone\"",
        ] {
            assert!(plain.contains(part), "{plain}");
        }
        assert!(plain.find("count").unwrap() < plain.find("id:").unwrap());
        assert!(rich.contains("gold") && rich.contains("aqua") && rich.contains("green"));
    }
}
