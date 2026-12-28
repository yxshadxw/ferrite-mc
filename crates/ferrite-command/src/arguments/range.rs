//! Ranges (`MinMaxBounds`): `5`, `1..`, `..7`, `2..9`.

use std::str::FromStr;

use crate::error::{CommandSyntaxError, builtin, error_from};
use crate::reader::StringReader;

/// Both ends of a range, each open when `None`.
pub type Range<T> = (Option<T>, Option<T>);

type Invalid = fn(&StringReader, &str) -> CommandSyntaxError;

fn empty(reader: &StringReader) -> CommandSyntaxError {
    error_from(
        "argument.range.empty",
        Vec::new(),
        "Expected value or range of values".to_owned(),
        reader,
    )
}

fn end<T: FromStr>(
    reader: &mut StringReader,
    invalid: Invalid,
) -> Result<Option<T>, CommandSyntaxError> {
    let start = reader.cursor();
    while let Some(c) = reader.peek() {
        let dots = c == '.' && reader.peek_at(1) == Some('.');
        if dots || !StringReader::is_allowed_number(c) {
            break;
        }
        reader.skip();
    }
    let text = reader.string()[start..reader.cursor()].to_owned();
    if text.is_empty() {
        return Ok(None);
    }
    text.parse().map(Some).map_err(|_| invalid(reader, &text))
}

fn ends<T: FromStr + Copy>(
    reader: &mut StringReader,
    invalid: Invalid,
) -> Result<Range<T>, CommandSyntaxError> {
    if !reader.can_read() {
        return Err(empty(reader));
    }
    let min = end(reader, invalid)?;
    let max = if reader.peek_is('.') && reader.peek_at(1) == Some('.') {
        reader.skip();
        reader.skip();
        end(reader, invalid)?
    } else {
        min
    };
    if min.is_none() && max.is_none() {
        return Err(empty(reader));
    }
    Ok((min, max))
}

fn read<T: FromStr + Copy + PartialOrd>(
    reader: &mut StringReader,
    invalid: Invalid,
    ordered: bool,
) -> Result<Range<T>, CommandSyntaxError> {
    let start = reader.cursor();
    let range = ends(reader, invalid).map_err(|error| {
        // Whatever is wrong, the whole range is what vanilla points at.
        reader.set_cursor(start);
        error.with_context(reader)
    })?;
    if ordered
        && let (Some(min), Some(max)) = range
        && min > max
    {
        reader.set_cursor(start);
        return Err(error_from(
            "argument.range.swapped",
            Vec::new(),
            "Min cannot be bigger than max".to_owned(),
            reader,
        ));
    }
    Ok(range)
}

pub fn read_ints(reader: &mut StringReader) -> Result<Range<i32>, CommandSyntaxError> {
    read(reader, builtin::invalid_int, true)
}

pub fn read_doubles(reader: &mut StringReader) -> Result<Range<f64>, CommandSyntaxError> {
    read(reader, builtin::invalid_double, true)
}

/// A range of angles, which may go over the top: `170..-170`.
pub fn read_degrees(reader: &mut StringReader) -> Result<Range<f32>, CommandSyntaxError> {
    read(reader, builtin::invalid_float, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_have_two_ends() {
        let ints = |text: &str| read_ints(&mut StringReader::new(text.to_owned()));
        assert_eq!(ints("5 x").unwrap(), (Some(5), Some(5)));
        assert_eq!(ints("-3..").unwrap(), (Some(-3), None));
        assert_eq!(ints("..7").unwrap(), (None, Some(7)));
        assert_eq!(ints("2..9]").unwrap(), (Some(2), Some(9)));
        for (text, message) in [
            ("", "Expected value or range of values"),
            ("..", "Expected value or range of values"),
            ("x", "Expected value or range of values"),
            ("1.5", "Invalid integer '1.5'"),
            ("0..1000000000000", "Invalid integer '1000000000000'"),
            ("7..3", "Min cannot be bigger than max"),
        ] {
            let error = ints(text).unwrap_err();
            assert_eq!(
                (error.message(), error.cursor()),
                (message, Some(0)),
                "{text}"
            );
        }
        let degrees = read_degrees(&mut StringReader::new("170..-170"));
        assert_eq!(degrees.unwrap(), (Some(170.0), Some(-170.0)));
    }
}
