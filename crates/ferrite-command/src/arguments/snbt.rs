//! Reads SNBT arguments and says where and why one is wrong the way vanilla does.
//!
//! Vanilla tries the alternatives of its grammar in order, remembers the complaints of the
//! ones that got furthest into the text and answers with the first of those. [`read`] goes
//! through the same alternatives; the value itself is parsed by `ferrite_nbt::snbt`.

use crate::error::{CommandSyntaxError, error_from};
use crate::reader::{StringReader, is_java_whitespace};

/// Nesting `ferrite_nbt::snbt` reads as well.
const MAX_DEPTH: usize = 512;

/// What kind of value was read.
#[derive(Debug, Clone, PartialEq)]
pub enum SnbtKind {
    Compound,
    List,
    Text(String),
    /// Numbers and `true`/`false`.
    Number,
}

/// Reads one value, leaving the cursor behind it.
pub fn read(reader: &mut StringReader) -> Result<SnbtKind, CommandSyntaxError> {
    let mut grammar = Grammar::new(reader);
    match grammar.literal(0) {
        Some(kind) => {
            let end = grammar.at;
            reader.set_cursor(end);
            Ok(kind)
        }
        None => Err(grammar.error()),
    }
}

/// Reads a compound: `argument.nbt.expected.compound` for anything else.
pub fn read_compound(reader: &mut StringReader) -> Result<(), CommandSyntaxError> {
    match read(reader)? {
        SnbtKind::Compound => Ok(()),
        _ => Err(error_from(
            "argument.nbt.expected.compound",
            Vec::new(),
            "Expected compound tag".to_owned(),
            reader,
        )),
    }
}

fn english(key: &str, args: &[String]) -> String {
    let arg = args.first().map_or("", String::as_str);
    match key {
        "argument.nbt.expected.value" => "Expected value".to_owned(),
        "argument.literal.incorrect" => format!("Expected literal {arg}"),
        "snbt.parser.empty_key" => "Key cannot be empty".to_owned(),
        "snbt.parser.expected_binary_numeral" => "Expected a binary number".to_owned(),
        "snbt.parser.expected_decimal_numeral" => "Expected a decimal number".to_owned(),
        "snbt.parser.expected_hex_numeral" => "Expected a hexadecimal number".to_owned(),
        "snbt.parser.expected_hex_escape" => {
            format!("Expected a character literal of length {arg}")
        }
        "snbt.parser.expected_non_negative_number" => "Expected a non-negative number".to_owned(),
        "snbt.parser.expected_number_or_boolean" => "Expected a number or a boolean".to_owned(),
        "snbt.parser.expected_string_uuid" => {
            "Expected a string representing a valid UUID".to_owned()
        }
        "snbt.parser.expected_unquoted_string" => "Expected a valid unquoted string".to_owned(),
        "snbt.parser.infinity_not_allowed" => "Non-finite numbers are not allowed".to_owned(),
        "snbt.parser.invalid_array_element_type" => "Invalid array element type".to_owned(),
        "snbt.parser.invalid_character_name" => "Invalid Unicode character name".to_owned(),
        "snbt.parser.invalid_codepoint" => format!("Invalid Unicode character value: {arg}"),
        "snbt.parser.invalid_string_contents" => "Invalid string contents".to_owned(),
        "snbt.parser.invalid_unquoted_start" => {
            "Unquoted strings can't start with digits 0-9, + or -".to_owned()
        }
        "snbt.parser.leading_zero_not_allowed" => "Decimal numbers can't start with 0".to_owned(),
        "snbt.parser.no_such_operation" => format!("No such operation: {arg}"),
        "snbt.parser.number_parse_failure" => format!("Failed to parse number: {arg}"),
        // Vanilla has no text for the key of a misplaced underscore.
        key => key.to_owned(),
    }
}

/// The digits of a whole number with what surrounds them.
struct Integer {
    negative: bool,
    radix: u32,
    digits: String,
    signed: Option<bool>,
    /// `b`, `s`, `i` or `l`.
    size: Option<char>,
}

enum Reason {
    Plain(&'static str, Vec<String>),
    /// Complete, with a cursor of its own.
    Whole(Box<CommandSyntaxError>),
}

/// The text with the first of the complaints that got furthest.
pub(super) struct Grammar<'a> {
    input: &'a StringReader,
    text: &'a str,
    at: usize,
    furthest: usize,
    reason: Option<Reason>,
}

impl<'a> Grammar<'a> {
    pub(super) fn new(input: &'a StringReader) -> Self {
        Self {
            input,
            text: input.string(),
            at: input.cursor(),
            furthest: 0,
            reason: None,
        }
    }

    pub(super) fn cursor(&self) -> usize {
        self.at
    }

    pub(super) fn set_cursor(&mut self, at: usize) {
        self.at = at;
    }

    /// The input from the cursor on.
    pub(super) fn reader(&self) -> StringReader {
        let mut reader = self.input.clone();
        reader.set_cursor(self.at);
        reader
    }

    /// The complaint to answer with.
    pub(super) fn error(self) -> CommandSyntaxError {
        let (key, args) = match self.reason {
            Some(Reason::Whole(error)) => return *error,
            Some(Reason::Plain(key, args)) => (key, args),
            None => ("argument.nbt.expected.value", Vec::new()),
        };
        let mut there = self.input.clone();
        there.set_cursor(self.furthest);
        let message = english(key, &args);
        error_from(key, args, message, &there)
    }

    pub(super) fn complain_with(&mut self, at: usize, error: CommandSyntaxError) {
        if at > self.furthest || self.reason.is_none() {
            self.furthest = at;
            self.reason = Some(Reason::Whole(Box::new(error)));
        }
    }

    fn complain(&mut self, at: usize, key: &'static str, args: Vec<String>) {
        if at > self.furthest || self.reason.is_none() {
            self.furthest = at;
            self.reason = Some(Reason::Plain(key, args));
        }
    }

    /// Complains at the cursor and fails.
    fn fail<T>(&mut self, key: &'static str) -> Option<T> {
        self.complain(self.at, key, Vec::new());
        None
    }

    fn peek(&self) -> Option<char> {
        self.text[self.at..].chars().next()
    }

    pub(super) fn space(&mut self) {
        while let Some(c) = self.peek().filter(|c| is_java_whitespace(*c)) {
            self.at += c.len_utf8();
        }
    }

    /// One of the characters `accepted`, after any space.
    pub(super) fn symbol(&mut self, accepted: &[char]) -> Option<char> {
        let start = self.at;
        self.space();
        match self.peek().filter(|c| accepted.contains(c)) {
            Some(c) => {
                self.at += c.len_utf8();
                Some(c)
            }
            None => {
                let wanted: Vec<String> = accepted.iter().map(char::to_string).collect();
                self.complain(
                    self.at,
                    "argument.literal.incorrect",
                    vec![wanted.join("|")],
                );
                self.at = start;
                None
            }
        }
    }

    /// Runs `part`, going back when it fails.
    pub(super) fn attempt<T>(&mut self, part: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        let start = self.at;
        let result = part(self);
        if result.is_none() {
            self.at = start;
        }
        result
    }

    fn run(&mut self, accepted: impl Fn(char) -> bool) -> &'a str {
        let rest = &self.text[self.at..];
        let end = rest.find(|c| !accepted(c)).unwrap_or(rest.len());
        self.at += end;
        &rest[..end]
    }

    fn numeral(&mut self, radix: u32) -> Option<&'a str> {
        self.space();
        let start = self.at;
        let digits = self.run(|c| c == '_' || c.is_digit(radix));
        if digits.is_empty() {
            return self.fail(match radix {
                2 => "snbt.parser.expected_binary_numeral",
                16 => "snbt.parser.expected_hex_numeral",
                _ => "snbt.parser.expected_decimal_numeral",
            });
        }
        if digits.starts_with('_') || digits.ends_with('_') {
            self.at = start;
            return self.fail("snbt.parser.underscore_not_allowed");
        }
        Some(digits)
    }

    /// Whether there is a minus sign.
    fn sign(&mut self) -> Option<bool> {
        if self.symbol(&['+']).is_some() {
            return Some(false);
        }
        self.symbol(&['-']).map(|_| true)
    }

    fn exponent(&mut self) -> Option<()> {
        self.symbol(&['e', 'E'])?;
        self.sign();
        self.numeral(10).map(|_| ())
    }

    fn float(&mut self) -> Option<()> {
        let start = self.at;
        self.sign();
        let digits = self.at;
        // 1.5, 1., 1.5e3f
        if self.numeral(10).is_some() && self.symbol(&['.']).is_some() {
            self.attempt(|g| g.numeral(10));
            self.attempt(Self::exponent);
            self.symbol(&['f', 'F'])
                .or_else(|| self.symbol(&['d', 'D']));
            return self.finite(start);
        }
        self.at = digits;
        // .5
        if self.symbol(&['.']).is_some() {
            self.numeral(10)?;
            self.attempt(Self::exponent);
            self.symbol(&['f', 'F'])
                .or_else(|| self.symbol(&['d', 'D']));
            return self.finite(start);
        }
        self.at = digits;
        // 1e3
        if self.numeral(10).is_some() && self.exponent().is_some() {
            self.symbol(&['f', 'F'])
                .or_else(|| self.symbol(&['d', 'D']));
            return self.finite(start);
        }
        self.at = digits;
        // 1f
        self.numeral(10)?;
        self.symbol(&['f', 'F'])
            .or_else(|| self.symbol(&['d', 'D']))?;
        self.finite(start)
    }

    fn finite(&mut self, start: usize) -> Option<()> {
        let written = &self.text[start..self.at];
        let single = written.ends_with(['f', 'F']);
        let number: String = written
            .chars()
            .filter(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'))
            .collect();
        let finite = match single {
            true => number.parse::<f32>().is_ok_and(f32::is_finite),
            false => number.parse::<f64>().is_ok_and(f64::is_finite),
        };
        match finite {
            true => Some(()),
            false => self.fail("snbt.parser.infinity_not_allowed"),
        }
    }

    fn integer(&mut self) -> Option<Integer> {
        let negative = self.sign().unwrap_or(false);
        let (radix, digits) = if self.symbol(&['0']).is_some() {
            self.after_zero()?
        } else {
            (10, self.numeral(10)?)
        };
        let digits = digits.replace('_', "");
        let (signed, size) = self.attempt(Self::integer_suffix).unwrap_or((None, None));
        Some(Integer {
            negative,
            radix,
            digits,
            signed,
            size,
        })
    }

    fn after_zero(&mut self) -> Option<(u32, &'a str)> {
        if self.symbol(&['x', 'X']).is_some() {
            return self.numeral(16).map(|digits| (16, digits));
        }
        let binary = self.attempt(|g| {
            g.symbol(&['b', 'B'])?;
            g.numeral(2)
        });
        if let Some(digits) = binary {
            return Some((2, digits));
        }
        if self.attempt(|g| g.numeral(10)).is_some() {
            return self.fail("snbt.parser.leading_zero_not_allowed");
        }
        Some((10, "0"))
    }

    fn integer_suffix(&mut self) -> Option<(Option<bool>, Option<char>)> {
        const SIZES: [[char; 2]; 4] = [['b', 'B'], ['s', 'S'], ['i', 'I'], ['l', 'L']];
        for (first, signed) in [(['u', 'U'], false), (['s', 'S'], true)] {
            let sized = self.attempt(|g| {
                g.symbol(&first)?;
                SIZES
                    .iter()
                    .find_map(|size| g.symbol(size).map(|_| size[0]))
            });
            if sized.is_some() {
                return Some((Some(signed), sized));
            }
        }
        let size = SIZES
            .iter()
            .find_map(|size| self.symbol(size).map(|_| size[0]))?;
        Some((None, Some(size)))
    }

    /// Whether `number` fits `size`.
    fn fits(&mut self, number: &Integer, size: char) -> Option<()> {
        let signed = number.signed.unwrap_or(number.radix == 10);
        if !signed && number.negative {
            return self.fail("snbt.parser.expected_non_negative_number");
        }
        let bits = match size {
            'b' => 8,
            's' => 16,
            'i' => 32,
            _ => 64,
        };
        let magnitude = u128::from_str_radix(&number.digits, number.radix).ok();
        let limit = match (signed, number.negative) {
            (false, _) => (1u128 << bits) - 1,
            (true, false) => (1u128 << (bits - 1)) - 1,
            (true, true) => 1u128 << (bits - 1),
        };
        if magnitude.is_some_and(|magnitude| magnitude <= limit) {
            return Some(());
        }
        let digits = match number.negative {
            true => format!("-{}", number.digits),
            false => number.digits.clone(),
        };
        let radix = number.radix;
        // What the Java parsers of each size say.
        let reason = match (signed, size) {
            (true, 'b' | 's') if magnitude.is_some_and(|value| value <= 1 << 31) => {
                format!("Value out of range. Value:\"{digits}\" Radix:{radix}")
            }
            (false, 'i') if magnitude.is_some_and(|value| value < 1 << 63) => {
                format!("String value {digits} exceeds range of unsigned int.")
            }
            (false, 'l') => format!("String value {digits} exceeds range of unsigned long."),
            (false, 'b') if magnitude.is_some_and(|value| value < 1 << 31) => {
                format!("out of range: {}", magnitude.unwrap_or_default())
            }
            (false, 's') if magnitude.is_some_and(|value| value < 1 << 31) => {
                format!("out of range: {}", magnitude.unwrap_or_default())
            }
            _ if radix == 10 => format!("For input string: \"{digits}\""),
            _ => format!("For input string: \"{digits}\" under radix {radix}"),
        };
        self.complain(self.at, "snbt.parser.number_parse_failure", vec![reason]);
        None
    }

    /// A quoted string whose opening quote is still ahead.
    fn quoted(&mut self) -> Option<String> {
        let start = self.at;
        for quote in ['"', '\''] {
            if self.symbol(&[quote]).is_none() {
                continue;
            }
            let text = self.contents(quote);
            if self.symbol(&[quote]).is_some() {
                return Some(text);
            }
            if quote == '"' {
                break;
            }
        }
        self.at = start;
        None
    }

    fn contents(&mut self, quote: char) -> String {
        let other = if quote == '"' { '\'' } else { '"' };
        let mut out = String::new();
        loop {
            let start = self.at;
            let plain = self.run(|c| !matches!(c, '"' | '\'' | '\\'));
            if !plain.is_empty() {
                out.push_str(plain);
                continue;
            }
            self.complain(start, "snbt.parser.invalid_string_contents", Vec::new());
            let escaped = self.attempt(|g| {
                g.symbol(&['\\'])?;
                g.escape()
            });
            if let Some(c) = escaped {
                out.push(c);
            } else if self.symbol(&[other]).is_some() {
                out.push(other);
            } else {
                self.at = start;
                return out;
            }
        }
    }

    fn escape(&mut self) -> Option<char> {
        const PLAIN: [(char, char); 9] = [
            ('b', '\u{8}'),
            ('s', ' '),
            ('t', '\t'),
            ('n', '\n'),
            ('f', '\u{c}'),
            ('r', '\r'),
            ('\\', '\\'),
            ('\'', '\''),
            ('"', '"'),
        ];
        for (name, c) in PLAIN {
            if self.symbol(&[name]).is_some() {
                return Some(c);
            }
        }
        for (name, length) in [('x', 2), ('u', 4), ('U', 8)] {
            let start = self.at;
            if self.symbol(&[name]).is_none() {
                continue;
            }
            let from = self.at;
            let digits = self.run(|c| c.is_ascii_hexdigit());
            if digits.len() < length {
                self.at = from;
                let args = vec![length.to_string()];
                self.complain(from, "snbt.parser.expected_hex_escape", args);
                self.at = start;
                continue;
            }
            self.at = from + length;
            let code = u32::from_str_radix(&digits[..length], 16).unwrap_or(u32::MAX);
            if code > 0x10FFFF {
                let args = vec![format!("U+{code:08X}")];
                self.complain(self.at, "snbt.parser.invalid_codepoint", args);
                return None;
            }
            // Halves of a pair have no value of their own; the value is parsed elsewhere.
            return Some(char::from_u32(code).unwrap_or('\u{fffd}'));
        }
        self.symbol(&['N'])?;
        self.symbol(&['{'])?;
        let name = self.run(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | ' '));
        if name.is_empty() {
            return self.fail("snbt.parser.invalid_character_name");
        }
        self.symbol(&['}'])?;
        let known = ferrite_nbt::snbt::parse(&format!("\"\\N{{{name}}}\"")).is_ok();
        if !known {
            return self.fail("snbt.parser.invalid_character_name");
        }
        Some('\u{fffd}')
    }

    fn unquoted(&mut self) -> Option<&'a str> {
        self.space();
        match self.run(StringReader::is_allowed_in_unquoted_string) {
            "" => self.fail("snbt.parser.expected_unquoted_string"),
            text => Some(text),
        }
    }

    /// Entries up to one that does not parse, each followed by a comma or the end.
    fn entries<T>(&mut self, mut entry: impl FnMut(&mut Self) -> Option<T>) -> Vec<T> {
        let mut out = Vec::new();
        loop {
            if !out.is_empty() && self.symbol(&[',']).is_none() {
                return out;
            }
            let Some(value) = self.attempt(&mut entry) else {
                return out;
            };
            out.push(value);
        }
    }

    fn text_or_operation(&mut self, depth: usize) -> Option<SnbtKind> {
        let text = self.unquoted()?;
        // Vanilla keeps the arguments of an operation that is never closed.
        let mut arguments = None;
        self.attempt(|g| {
            g.symbol(&['('])?;
            arguments = Some(g.entries(|g| g.literal(depth + 1)));
            g.symbol(&[')'])
        });
        if starts_number(text.chars().next()) {
            return self.fail("snbt.parser.invalid_unquoted_start");
        }
        let Some(arguments) = arguments else {
            let boolean = ["true", "false"]
                .iter()
                .any(|b| text.eq_ignore_ascii_case(b));
            return Some(match boolean {
                true => SnbtKind::Number,
                false => SnbtKind::Text(text.to_owned()),
            });
        };
        match (text, &arguments[..]) {
            ("bool", [SnbtKind::Number]) => Some(SnbtKind::Number),
            ("bool", [_]) => self.fail("snbt.parser.expected_number_or_boolean"),
            ("uuid", [SnbtKind::Text(id)])
                if ferrite_nbt::snbt::parse(&format!("uuid('{id}')")).is_ok() =>
            {
                Some(SnbtKind::List)
            }
            ("uuid", [_]) => self.fail("snbt.parser.expected_string_uuid"),
            _ => {
                let name = format!("{text}/{}", arguments.len());
                self.complain(self.at, "snbt.parser.no_such_operation", vec![name]);
                None
            }
        }
    }

    fn compound(&mut self, depth: usize) -> Option<SnbtKind> {
        self.symbol(&['{'])?;
        self.entries(|g| {
            let key = match g.quoted() {
                Some(key) => key,
                None => g.unquoted()?.to_owned(),
            };
            g.symbol(&[':'])?;
            g.literal(depth + 1)?;
            if key.is_empty() {
                return g.fail("snbt.parser.empty_key");
            }
            Some(())
        });
        self.symbol(&['}'])?;
        Some(SnbtKind::Compound)
    }

    fn list(&mut self, depth: usize) -> Option<SnbtKind> {
        self.symbol(&['['])?;
        let array = self.attempt(|g| {
            let kind = ['B', 'L', 'I']
                .into_iter()
                .find(|c| g.symbol(&[*c]).is_some())?;
            g.symbol(&[';'])?;
            Some((kind.to_ascii_lowercase(), g.entries(Self::integer)))
        });
        if array.is_none() {
            self.entries(|g| g.literal(depth + 1));
        }
        self.symbol(&[']'])?;
        let (kind, numbers) = array.unwrap_or_default();
        for number in &numbers {
            let size = number.size.unwrap_or(kind);
            let allowed = match kind {
                'b' => "b",
                'i' => "bsi",
                _ => "bsil",
            };
            if !allowed.contains(size) {
                return self.fail("snbt.parser.invalid_array_element_type");
            }
            self.fits(number, size)?;
        }
        Some(SnbtKind::List)
    }

    fn literal(&mut self, depth: usize) -> Option<SnbtKind> {
        if depth > MAX_DEPTH {
            return None;
        }
        self.space();
        match self.peek() {
            c if starts_number(c) => {
                if self.attempt(Self::float).is_some() {
                    return Some(SnbtKind::Number);
                }
                if let Some(number) = self.attempt(Self::integer) {
                    self.fits(&number, number.size.unwrap_or('i'))?;
                    return Some(SnbtKind::Number);
                }
                self.text_or_operation(depth)
            }
            Some('"' | '\'') => self.quoted().map(SnbtKind::Text),
            Some('{') => self.compound(depth),
            Some('[') => self.list(depth),
            _ => self.text_or_operation(depth),
        }
    }
}

fn starts_number(c: Option<char>) -> bool {
    matches!(c, Some('0'..='9' | '+' | '-' | '.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_end_where_they_end() {
        for (text, end) in [
            ("{a:1,b:[1b,2b],c:'x'} rest", 21),
            ("\"a b\" c", 5),
            ("[I;1,2,]x", 8),
            ("1.5e3f]", 6),
            ("foo bar", 3),
            ("0x1Fub,", 6),
            ("bool(1) x", 7),
            ("{ a : [ ] , } ", 13),
        ] {
            let mut reader = StringReader::new(text);
            read(&mut reader).unwrap_or_else(|error| panic!("{text}: {error}"));
            assert_eq!(reader.cursor(), end, "{text}");
        }
    }

    #[test]
    fn errors_are_the_first_of_the_furthest() {
        for (text, message, at) in [
            ("{", "Expected literal \"", 1),
            ("{a}", "Expected literal :", 2),
            ("{a:}", "Expected a valid unquoted string", 3),
            ("{a:1", "Expected literal .", 4),
            ("{a:b", "Expected literal (", 4),
            ("[", "Expected literal B", 1),
            ("\"abc", "Invalid string contents", 4),
            ("{'':1b}", "Key cannot be empty", 6),
            ("01", "Expected literal .", 2),
            ("[B;1s]", "Invalid array element type", 6),
            ("foo(1", "Expected literal .", 5),
            ("0x", "Expected a hexadecimal number", 2),
            ("foo(1)", "No such operation: foo/1", 6),
            (
                "300b",
                "Failed to parse number: Value out of range. Value:\"300\" Radix:10",
                4,
            ),
        ] {
            let error = read(&mut StringReader::new(text)).unwrap_err();
            assert_eq!(
                (error.message(), error.cursor()),
                (message, Some(at)),
                "{text}"
            );
        }
    }
}
