//! JSON text components became inline NBT in 1.21.5.
use super::value::*;
use ferrite_nbt::{Compound, List, Tag, snbt};
use serde_json::Value;

fn tag(v: Value) -> Tag {
    match v {
        Value::Null => Tag::from(""),
        Value::Bool(b) => b.into(),
        Value::String(s) => s.into(),
        Value::Number(n) => match n.as_i64() {
            Some(n) => i8::try_from(n)
                .map(Tag::Byte)
                .or_else(|_| i16::try_from(n).map(Tag::Short))
                .or_else(|_| i32::try_from(n).map(Tag::Int))
                .unwrap_or(Tag::Long(n)),
            None => {
                let d = n.as_f64().unwrap_or(0.);
                if f64::from(d as f32) == d {
                    Tag::Float(d as f32)
                } else {
                    Tag::Double(d)
                }
            }
        },
        Value::Array(a) => snbt::list_of(a.into_iter().map(tag).collect()),
        Value::Object(o) => o
            .into_iter()
            .filter(|(_, v)| !v.is_null())
            .map(|(k, v)| (k, tag(v)))
            .collect::<Compound>()
            .into(),
    }
}
/// Valid JSON becomes a component. Anything else stays visible as literal text.
pub fn parse(s: &str) -> Tag {
    match serde_json::from_str::<Value>(s) {
        Ok(Value::Null | Value::Bool(_) | Value::Number(_)) | Err(_) => s.into(),
        Ok(v) => events(tag(v)),
    }
}
pub fn valid(s: &str) -> bool {
    serde_json::from_str::<Value>(s).is_ok_and(|v| !v.is_null())
}
pub fn field(c: &mut Compound, k: &str) {
    if let Some(Tag::String(s)) = c.get(k) {
        let v = parse(s);
        c.insert(k.into(), v);
    }
}
pub fn list(tag: &mut Tag) {
    map_list(tag, |t| match t {
        Tag::String(s) => parse(&s),
        t => t,
    });
}
fn click(mut old: Compound) -> Option<Compound> {
    let action = text(&old, "action").to_owned();
    let value = match old.get("value") {
        Some(Tag::String(s)) => s.clone(),
        Some(v) => int(v).map(|n| n.to_string()).unwrap_or_default(),
        None => String::new(),
    };
    let mut out = make([("action", action.as_str().into())]);
    let (key, value): (_, Tag) = match action.as_str() {
        "open_url" => {
            if !(value.starts_with("http://") || value.starts_with("https://"))
                || value.contains(char::is_whitespace)
            {
                return None;
            }
            ("url", value.into())
        }
        "open_file" => ("path", value.into()),
        "run_command" | "suggest_command" => ("command", value.into()),
        "change_page" => ("page", value.parse::<i32>().ok()?.into()),
        "copy_to_clipboard" => ("value", value.into()),
        _ => match old.shift_remove("value") {
            Some(v) => ("value", v),
            None => return Some(out),
        },
    };
    out.insert(key.into(), value);
    Some(out)
}
fn json(tag: &Tag) -> Value {
    match tag {
        Tag::String(s) => s.as_str().into(),
        Tag::Compound(c) => c.iter().map(|(k, v)| (k.clone(), json(v))).collect(),
        Tag::List(l) => elements(l.clone()).iter().map(json).collect(),
        t => float(t).map_or(Value::Null, |f| match int(t) {
            Some(n) if n as f64 == f => n.into(),
            _ => f.into(),
        }),
    }
}
/// Item NBT below a hover card changed format too often to be kept inline; the name and count do.
fn hover(mut old: Compound) -> Option<Compound> {
    let action = text(&old, "action").to_owned();
    let contents = old.shift_remove("contents");
    let value = old.shift_remove("value");
    let mut out = make([("action", action.as_str().into())]);
    match (action.as_str(), contents) {
        ("show_text", contents) => {
            out.insert("value".into(), contents.or(value)?);
        }
        ("show_item", Some(Tag::String(id))) => {
            out.insert("id".into(), id.into());
            out.insert("count".into(), 1.into());
        }
        ("show_item", Some(Tag::Compound(item))) => {
            out.extend(item.into_iter().filter(|(k, _)| k != "tag"));
        }
        ("show_entity", Some(Tag::Compound(mut e))) => {
            for (from, to) in [("id", "uuid"), ("type", "id"), ("name", "name")] {
                if let Some(v) = e.shift_remove(from) {
                    out.insert(to.into(), v);
                }
            }
        }
        (_, Some(v)) => {
            out.insert("value".into(), v);
        }
        (_, None) => {
            out.insert("value".into(), value?);
            let raw = json(&out.clone().into());
            out.insert("action".into(), "show_text".into());
            out.insert(
                "value".into(),
                make([("text", format!("Legacy hoverEvent: {raw}").into())]).into(),
            );
        }
    }
    Some(out)
}
pub fn events(tag: Tag) -> Tag {
    match tag {
        Tag::Compound(mut c) => {
            for k in ["extra", "with"] {
                update(&mut c, k, events);
            }
            update(&mut c, "separator", events);
            for (from, to, f) in [
                (
                    "clickEvent",
                    "click_event",
                    click as fn(Compound) -> Option<Compound>,
                ),
                (
                    "hoverEvent",
                    "hover_event",
                    hover as fn(Compound) -> Option<Compound>,
                ),
            ] {
                if let Some(old) = take_compound(&mut c, from)
                    && let Some(new) = f(old).map(Tag::Compound)
                {
                    c.insert(to.into(), new);
                }
            }
            c.into()
        }
        mut t @ Tag::List(List::Compound(_) | List::List(_)) => {
            map_list(&mut t, events);
            t
        }
        t => t,
    }
}
/// The literal text of a component without its style.
pub fn flat(tag: Option<&Tag>) -> String {
    match tag {
        Some(Tag::String(s)) => s.clone(),
        Some(Tag::Compound(c)) => {
            let mut out = text(c, "text").to_owned();
            if out.is_empty() {
                out = text(c, "translate").into();
            }
            out + &flat(c.get("extra"))
        }
        Some(Tag::List(l)) => elements(l.clone()).iter().map(|t| flat(Some(t))).collect(),
        _ => String::new(),
    }
}
