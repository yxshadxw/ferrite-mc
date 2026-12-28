//! The context number providers (`context_int_provider`, `context_float_provider`) that
//! `/compute` and `/data modify ... compute` evaluate, with vanilla's int and float arithmetic.

use serde_json::Value;

use super::commands_late::data_file;
use super::predicates::{Context, condition};

/// Draws a number below its argument.
pub(super) type Draw<'a> = &'a mut dyn FnMut(u64) -> u64;

/// Why a provider has no value.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Trouble {
    /// The arithmetic failed (Java's `ArithmeticException`), with its message.
    Arithmetic(String),
    /// The provider itself does not describe a number.
    Malformed(String),
}

const DEEPEST: u8 = 64;

fn overflow() -> Trouble {
    Trouble::Arithmetic("integer overflow".into())
}

fn by_zero() -> Trouble {
    Trouble::Arithmetic("/ by zero".into())
}

fn unsafe_int(value: impl std::fmt::Display) -> Trouble {
    Trouble::Arithmetic(format!("Value {value} can't be safely converted to int"))
}

fn to_int(value: i64) -> Result<i32, Trouble> {
    i32::try_from(value).map_err(|_| unsafe_int(value))
}

fn malformed(what: impl Into<String>) -> Trouble {
    Trouble::Malformed(what.into())
}

/// The part of a provider called `key`, which it must have.
fn part<'a>(value: &'a Value, key: &str) -> Result<&'a Value, Trouble> {
    (value.get(key)).ok_or_else(|| malformed(format!("No key {key} in MapLike[{value}]")))
}

/// `HolderSet`: a list of providers, or one on its own.
fn inputs(value: &Value) -> Result<&[Value], Trouble> {
    let inputs = part(value, "inputs")?;
    let inputs = match inputs {
        Value::Array(list) => list.as_slice(),
        single => std::slice::from_ref(single),
    };
    if inputs.is_empty() {
        return Err(malformed("inputs must not be empty"));
    }
    Ok(inputs)
}

/// The type of a typed provider, without vanilla's namespace.
fn kind<'a>(value: &'a Value, registry: &str) -> Result<&'a str, Trouble> {
    let kind = (part(value, "type")?.as_str()).ok_or_else(|| malformed("Not a string"))?;
    let known = kind.strip_prefix("minecraft:").unwrap_or(kind);
    if ferrite_data::registries::id(registry, &format!("minecraft:{known}")).is_none() {
        return Err(malformed(format!(
            "Unknown registry key in ResourceKey[minecraft:root / {registry}]: {kind}"
        )));
    }
    Ok(known)
}

/// The entry of a `weighted_list` that `draw` picks.
fn weighted<'a>(value: &'a Value, draw: Draw) -> Result<&'a Value, Trouble> {
    let entries = (part(value, "distribution")?.as_array())
        .filter(|entries| !entries.is_empty())
        .ok_or_else(|| malformed("Weighted list must contain at least one entry"))?;
    let weight = |entry: &Value| entry["weight"].as_u64().unwrap_or(0);
    let total: u64 = entries.iter().map(weight).sum();
    if total == 0 {
        return Err(malformed("Weighted list must contain at least one entry"));
    }
    let mut roll = draw(total);
    for entry in entries {
        if roll < weight(entry) {
            return part(entry, "data");
        }
        roll -= weight(entry);
    }
    Err(malformed("Weighted list has no entry"))
}

/// The provider a `conditional` or `number_dispatcher` settles on; `None` is its default, zero.
fn chosen<'a>(
    value: &'a Value,
    kind: &str,
    context: &Context,
) -> Result<Option<&'a Value>, Trouble> {
    if kind == "conditional" {
        return if condition(part(value, "condition")?, context, 0) {
            part(value, "on_true").map(Some)
        } else {
            Ok(value.get("on_false"))
        };
    }
    for case in part(value, "cases")?.as_array().into_iter().flatten() {
        if condition(part(case, "condition")?, context, 0) {
            return part(case, "value").map(Some);
        }
    }
    Ok(value.get("default"))
}

/// The number at the `path` of the command storage a `storage` provider names, when there is
/// exactly one.
fn stored(value: &Value, context: &Context) -> Result<Option<ferrite_nbt::Tag>, Trouble> {
    let text = |key| {
        let text = part(value, key)?.as_str();
        text.ok_or_else(|| malformed("Not a string"))
    };
    let storage = super::commands_exec_more::normalized(text("storage")?);
    let path = super::nbt_path::NbtPath::parse(text("path")?).map_err(malformed)?;
    let Some(state) = context.game() else {
        return Ok(None);
    };
    let found = (state.storage.get(&storage)).and_then(|root| path.get_all(root).ok());
    Ok(found
        .filter(|found| found.len() == 1)
        .and_then(|mut found| found.pop())
        .filter(|tag| number(tag).is_some()))
}

/// The value of a numeric tag, as a double and as Java's `intValue`.
fn number(tag: &ferrite_nbt::Tag) -> Option<(f64, i32)> {
    use ferrite_nbt::Tag;
    Some(match tag {
        Tag::Byte(v) => (f64::from(*v), i32::from(*v)),
        Tag::Short(v) => (f64::from(*v), i32::from(*v)),
        Tag::Int(v) => (f64::from(*v), *v),
        Tag::Long(v) => (*v as f64, *v as i32),
        Tag::Float(v) => (f64::from(*v), *v as i32),
        Tag::Double(v) => (*v, *v as i32),
        _ => return None,
    })
}

/// The score a `score` provider names.
fn score(value: &Value, context: &Context) -> Result<Option<i32>, Trouble> {
    let target = part(value, "target")?;
    let objective = (part(value, "score")?.as_str()).ok_or_else(|| malformed("Not a string"))?;
    let of_entity = |who: &str| match who {
        "this" => Ok(context
            .this_entity
            .as_ref()
            .map(|facts| facts.score_name.clone())),
        "target_entity" => {
            Ok((context.target_entity.as_ref()).map(|facts| facts.score_name.clone()))
        }
        "attacker" | "direct_attacker" | "attacking_player" | "interacting_entity" => Ok(None),
        other => Err(malformed(format!("Unknown element name:{other}"))),
    };
    let text = |key| {
        let text = part(target, key)?.as_str();
        text.ok_or_else(|| malformed("Not a string"))
    };
    let holder = match target.as_str() {
        Some(who) => of_entity(who)?,
        None => match text("type")?.trim_start_matches("minecraft:") {
            "fixed" => Some(text("name")?.to_owned()),
            "context" => of_entity(text("target")?)?,
            other => return Err(malformed(format!("Unknown registry key: {other}"))),
        },
    };
    let (Some(holder), Some(state)) = (holder, context.game()) else {
        return Ok(None);
    };
    Ok(state.scores.get(&(holder, objective.to_owned())).copied())
}

/// `RandomSource.nextFloat`.
pub(super) fn next_float(draw: Draw) -> f32 {
    draw(1 << 24) as f32 / (1u32 << 24) as f32
}

/// `ContextIntProvider.getIntUnsafe`.
pub(super) fn int(value: &Value, context: &Context, draw: Draw, depth: u8) -> Result<i32, Trouble> {
    if depth > DEEPEST {
        return Err(malformed("Provider is nested too deeply"));
    }
    if let Some(id) = value.as_str() {
        let named = data_file("context_int_provider", id)
            .ok_or_else(|| malformed(format!("Failed to get element {id}")))?;
        return int(&named, context, draw, depth + 1);
    }
    if value.is_number() {
        // `Codec.INT` takes any number and cuts it like Java does.
        let whole = value.as_i64().map(|value| value as i32);
        return Ok(whole.unwrap_or_else(|| value.as_f64().unwrap_or(0.0) as i32));
    }
    let kind = kind(value, "minecraft:context_int_provider_type")?;
    let mut at = |key: &str| int(part(value, key)?, context, draw, depth + 1);
    match kind {
        "constant" => at("value"),
        "abs" => at("input")?.checked_abs().ok_or_else(|| {
            Trouble::Arithmetic("Overflow to represent absolute value of Integer.MIN_VALUE".into())
        }),
        "negate" => at("input")?.checked_neg().ok_or_else(overflow),
        "sub" => at("left")?.checked_sub(at("right")?).ok_or_else(overflow),
        "div" | "mod" | "floor_div" | "floor_mod" => {
            let (left, right) = (at("left")?, at("right")?);
            if right == 0 {
                return Err(by_zero());
            }
            match kind {
                "div" => Ok(left.wrapping_div(right)),
                "mod" => Ok(left.wrapping_rem(right)),
                "floor_mod" => {
                    let rest = left.wrapping_rem(right);
                    Ok(if rest != 0 && (rest < 0) != (right < 0) {
                        rest + right
                    } else {
                        rest
                    })
                }
                _ => {
                    let quotient = left.checked_div(right).ok_or_else(overflow)?;
                    let uneven = left.wrapping_rem(right) != 0 && (left < 0) != (right < 0);
                    Ok(quotient - i32::from(uneven))
                }
            }
        }
        "pow" => {
            let (base, exponent) = (at("base")?, at("exponent")?);
            if base == 0 && exponent == 0 {
                return Err(Trouble::Arithmetic(
                    "Result of 0 to the power of 0 is undefined".into(),
                ));
            }
            let exponent = u32::try_from(exponent)
                .map_err(|_| Trouble::Arithmetic("negative exponent".into()))?;
            base.checked_pow(exponent).ok_or_else(overflow)
        }
        "uniform" => {
            let (min, max) = (at("min")?, at("max")?);
            if min >= max {
                return Ok(min);
            }
            let span = (i64::from(max) - i64::from(min) + 1) as u64;
            Ok((i64::from(min) + draw(span) as i64) as i32)
        }
        "binomial" => {
            let trials = at("n")?;
            let chance = float(part(value, "p")?, context, draw, depth + 1)?;
            if !chance.is_finite() {
                let shown = ferrite_command::error::java_float(chance);
                return Err(Trouble::Arithmetic(format!("Invalid value: {shown}")));
            }
            Ok((0..trials).filter(|_| next_float(draw) < chance).count() as i32)
        }
        "from_float" => {
            let input = float(part(value, "input")?, context, draw, depth + 1)?;
            if !input.is_finite() {
                return Err(unsafe_int(ferrite_command::error::java_float(input)));
            }
            to_int(input as i64)
        }
        "add" | "avg" | "mul" | "max" | "min" => {
            let inputs = (inputs(value)?.iter())
                .map(|input| int(input, context, draw, depth + 1))
                .collect::<Result<Vec<_>, _>>()?;
            let longs = inputs.iter().map(|input| i64::from(*input));
            match kind {
                "add" => to_int(longs.sum()),
                "avg" => to_int(longs.sum::<i64>() / inputs.len() as i64),
                "mul" => to_int(longs.fold(1, i64::wrapping_mul)),
                "max" => Ok(inputs.into_iter().fold(i32::MIN, i32::max)),
                _ => Ok(inputs.into_iter().fold(i32::MAX, i32::min)),
            }
        }
        "conditional" | "number_dispatcher" => match chosen(value, kind, context)? {
            Some(inner) => int(inner, context, draw, depth + 1),
            None => Ok(0),
        },
        "weighted_list" => {
            let inner = weighted(value, draw)?;
            int(inner, context, draw, depth + 1)
        }
        "score" | "storage" => {
            let found = if kind == "score" {
                score(value, context)?
            } else {
                stored(value, context)?.and_then(|tag| Some(number(&tag)?.1))
            };
            match (found, value.get("fallback")) {
                (Some(found), _) => Ok(found),
                (None, Some(fallback)) => int(fallback, context, draw, depth + 1),
                (None, None) => Ok(0),
            }
        }
        other => Err(malformed(format!("{other} is not supported"))),
    }
}

/// `LevelBasedValue.calculate`.
fn level_based(value: &Value, level: i32) -> Result<f32, Trouble> {
    let flat = |value: &Value| value.as_f64().map(|value| value as f32);
    let field = |key: &str| {
        flat(part(value, key)?).ok_or_else(|| malformed(format!("Not a number: {}", value[key])))
    };
    if let Some(value) = flat(value) {
        return Ok(value);
    }
    let kind = part(value, "type")?.as_str().unwrap_or_default();
    Ok(match kind.trim_start_matches("minecraft:") {
        "linear" => field("base")? + field("per_level_above_first")? * (level - 1) as f32,
        "clamped" => {
            let inner = level_based(part(value, "value")?, level)?;
            inner.max(field("min")?).min(field("max")?)
        }
        "fraction" => {
            let below = level_based(part(value, "denominator")?, level)?;
            if below == 0.0 {
                0.0
            } else {
                level_based(part(value, "numerator")?, level)? / below
            }
        }
        "levels_squared" => (level * level) as f32 + field("added")?,
        "lookup" => {
            let values = part(value, "values")?.as_array();
            let index = usize::try_from(level - 1).ok();
            match index.and_then(|index| flat(values?.get(index)?)) {
                Some(found) => found,
                None => level_based(part(value, "fallback")?, level)?,
            }
        }
        other => return Err(malformed(format!("Unknown registry key: {other}"))),
    })
}

/// `ContextFloatProvider.getFloatUnsafe`; the result may be infinite or not a number.
pub(super) fn float(
    value: &Value,
    context: &Context,
    draw: Draw,
    depth: u8,
) -> Result<f32, Trouble> {
    if depth > DEEPEST {
        return Err(malformed("Provider is nested too deeply"));
    }
    if let Some(id) = value.as_str() {
        let named = data_file("context_float_provider", id)
            .ok_or_else(|| malformed(format!("Failed to get element {id}")))?;
        return float(&named, context, draw, depth + 1);
    }
    if let Some(constant) = value.as_f64() {
        return Ok(constant as f32);
    }
    let kind = kind(value, "minecraft:context_float_provider_type")?;
    let mut at = |key: &str| float(part(value, key)?, context, draw, depth + 1);
    Ok(match kind {
        "constant" => at("value")?,
        "abs" => at("input")?.abs(),
        "negate" => -at("input")?,
        "ceil" => at("input")?.ceil() as i32 as f32,
        "floor" => at("input")?.floor(),
        // Java's `Math.round`: halves go up, and the result is an int.
        "round" => (f64::from(at("input")?) + 0.5).floor() as i32 as f32,
        "truncate" => at("input")?.trunc(),
        "sin" => super::rust_gen::sin_table(f64::from(at("input")?)),
        "cos" => super::rust_gen::cos_table(f64::from(at("input")?)),
        "sqrt" => at("input")?.sqrt(),
        "sub" => at("left")? - at("right")?,
        "div" => at("left")? / at("right")?,
        "mod" => {
            let right = at("right")?;
            if right == 0.0 {
                f32::NAN
            } else {
                at("left")? % right
            }
        }
        "pow" => {
            let (base, exponent) = (at("base")?, at("exponent")?);
            if base == 0.0 && exponent == 0.0 {
                f32::NAN
            } else {
                f64::from(base).powf(f64::from(exponent)) as f32
            }
        }
        "uniform" => {
            let (min, max) = (at("min")?, at("max")?);
            if min >= max {
                min
            } else {
                next_float(draw) * (max - min) + min
            }
        }
        "from_int" => int(part(value, "input")?, context, draw, depth + 1)? as f32,
        "add" | "avg" | "mul" | "max" | "min" | "length" => {
            let inputs = (inputs(value)?.iter())
                .map(|input| float(input, context, draw, depth + 1))
                .collect::<Result<Vec<_>, _>>()?;
            let count = inputs.len() as f32;
            let all = inputs.into_iter();
            match kind {
                "add" => all.fold(0.0, |sum, input| sum + input),
                "avg" => all.fold(0.0, |sum, input| sum + input) / count,
                "mul" => all.product(),
                "max" => all.fold(-f32::MAX, java_max),
                "min" => all.fold(f32::MAX, |a, b| -java_max(-a, -b)),
                _ => (all.fold(0.0, |sum, input| sum + input * input)).sqrt(),
            }
        }
        "conditional" | "number_dispatcher" => match chosen(value, kind, context)? {
            Some(inner) => float(inner, context, draw, depth + 1)?,
            None => 0.0,
        },
        "weighted_list" => {
            let inner = weighted(value, draw)?;
            float(inner, context, draw, depth + 1)?
        }
        // No enchantment is being looked at here, which counts as level 0.
        "enchantment_level" => level_based(part(value, "amount")?, 0)?,
        "storage" => match (stored(value, context)?, value.get("fallback")) {
            (Some(found), _) => number(&found).map_or(0.0, |(value, _)| value as f32),
            (None, Some(fallback)) => float(fallback, context, draw, depth + 1)?,
            (None, None) => 0.0,
        },
        other => return Err(malformed(format!("{other} is not supported"))),
    })
}

/// `Math.max`, which passes on a value that is not a number.
fn java_max(a: f32, b: f32) -> f32 {
    if a.is_nan() || b.is_nan() {
        f32::NAN
    } else {
        a.max(b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn whole(json: &str) -> Result<i32, Trouble> {
        let value = serde_json::from_str(json).unwrap();
        int(&value, &Context::default(), &mut |_| 0, 0)
    }

    fn decimal(json: &str) -> f32 {
        let value = serde_json::from_str(json).unwrap();
        float(&value, &Context::default(), &mut |_| 0, 0).unwrap()
    }

    #[test]
    fn integers_follow_java_arithmetic() {
        let of = |kind: &str, left: i32, right: i32| {
            whole(&format!(
                r#"{{"type":"{kind}","left":{left},"right":{right}}}"#
            ))
        };
        assert_eq!(of("div", -7, 2), Ok(-3));
        assert_eq!(of("minecraft:floor_div", -7, 2), Ok(-4));
        assert_eq!(of("mod", -7, 2), Ok(-1));
        assert_eq!(of("floor_mod", -7, 2), Ok(1));
        assert_eq!(of("floor_mod", 7, -2), Ok(-1));
        assert_eq!(of("div", 1, 0), Err(by_zero()));
        assert_eq!(of("sub", i32::MIN, 1), Err(overflow()));
        let list = |kind: &str| whole(&format!(r#"{{"type":"{kind}","inputs":[1,2,6]}}"#));
        assert_eq!(list("add"), Ok(9));
        assert_eq!(list("avg"), Ok(3));
        assert_eq!(list("mul"), Ok(12));
        assert_eq!(list("max"), Ok(6));
        assert_eq!(list("min"), Ok(1));
        assert_eq!(whole(r#"{"type":"pow","base":2,"exponent":10}"#), Ok(1024));
        assert_eq!(whole(r#"{"type":"uniform","min":3,"max":3}"#), Ok(3));
        assert_eq!(whole(r#"{"type":"binomial","n":4,"p":0.5}"#), Ok(4));
        assert_eq!(whole(r#"{"type":"from_float","input":-2.9}"#), Ok(-2));
        assert!(matches!(
            whole(r#"{"type":"nope"}"#),
            Err(Trouble::Malformed(_))
        ));
    }

    #[test]
    fn floats_follow_java_arithmetic() {
        assert_eq!(decimal(r#"{"type":"round","input":-2.5}"#), -2.0);
        assert_eq!(decimal(r#"{"type":"truncate","input":-2.5}"#), -2.0);
        assert_eq!(decimal(r#"{"type":"length","inputs":[3,4]}"#), 5.0);
        assert_eq!(decimal(r#"{"type":"sqrt","input":9}"#), 3.0);
        assert!(decimal(r#"{"type":"div","left":0,"right":0}"#).is_nan());
        assert!(decimal(r#"{"type":"mod","left":1,"right":0}"#).is_nan());
        assert_eq!(decimal(r#"{"type":"from_int","input":7}"#), 7.0);
        let level = r#"{"type":"enchantment_level","amount":{"type":"linear","base":1,"per_level_above_first":0.5}}"#;
        assert_eq!(decimal(level), 0.5);
    }

    #[test]
    fn scores_and_storage_are_read_or_fall_back() {
        let mut game = super::super::commands::GameState::new(0, 0, 10);
        game.scores.insert(("#a".into(), "o".into()), 12);
        let tag = ferrite_nbt::snbt::parse("{a:{b:2.5d}}").unwrap();
        game.storage.insert("minecraft:s".into(), tag);
        let context = Context {
            state: Some(std::sync::Arc::new(std::sync::Mutex::new(game))),
            ..Context::default()
        };
        let read = |json: &str| {
            int(
                &serde_json::from_str(json).unwrap(),
                &context,
                &mut |_| 0,
                0,
            )
            .unwrap()
        };
        let score = |name: &str, rest: &str| {
            read(&format!(
                r#"{{"type":"score","target":{{"type":"fixed","name":"{name}"}},"score":"o"{rest}}}"#
            ))
        };
        assert_eq!(score("#a", ""), 12);
        assert_eq!(score("#b", ""), 0);
        assert_eq!(score("#b", r#","fallback":4"#), 4);
        assert_eq!(read(r#"{"type":"storage","storage":"s","path":"a.b"}"#), 2);
        assert_eq!(
            read(r#"{"type":"storage","storage":"s","path":"a","fallback":9}"#),
            9
        );
    }
}
