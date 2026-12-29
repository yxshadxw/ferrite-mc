//! Small helpers for untyped records.
use ferrite_nbt::{Compound, List, Tag, snbt};

pub fn text<'a>(c: &'a Compound, k: &str) -> &'a str {
    match c.get(k) {
        Some(Tag::String(s)) => s,
        _ => "",
    }
}
pub fn minecraft(s: &str) -> String {
    if s.contains(':') {
        s.into()
    } else {
        format!("minecraft:{s}")
    }
}
/// The path of a vanilla id, or an empty string for another namespace.
pub fn path(id: &str) -> &str {
    match id.split_once(':') {
        Some(("minecraft", p)) => p,
        Some(_) => "",
        None => id,
    }
}
pub fn rename(c: &mut Compound, old: &str, new: &str) {
    if !c.contains_key(new)
        && let Some(v) = c.shift_remove(old)
    {
        c.insert(new.into(), v);
    }
}
pub fn renames(c: &mut Compound, pairs: &[(&str, &str)]) {
    for (old, new) in pairs {
        rename(c, old, new);
    }
}
pub fn make<const N: usize>(entries: [(&str, Tag); N]) -> Compound {
    entries.into_iter().map(|(k, v)| (k.into(), v)).collect()
}
pub fn float(t: &Tag) -> Option<f64> {
    Some(match t {
        Tag::Float(v) => f64::from(*v),
        Tag::Double(v) => *v,
        _ => int(t)? as f64,
    })
}
pub fn int(t: &Tag) -> Option<i64> {
    Some(match t {
        Tag::Byte(v) => i64::from(*v),
        Tag::Short(v) => i64::from(*v),
        Tag::Int(v) => i64::from(*v),
        Tag::Long(v) => *v,
        Tag::Float(v) => v.floor() as i64,
        Tag::Double(v) => v.floor() as i64,
        _ => return None,
    })
}
pub fn get_int(c: &Compound, k: &str) -> Option<i32> {
    c.get(k).and_then(int).map(|n| n as i32)
}
pub fn get_float(c: &Compound, k: &str) -> Option<f64> {
    c.get(k).and_then(float)
}
pub fn flag(c: &Compound, k: &str) -> bool {
    get_int(c, k).is_some_and(|n| n != 0)
}
pub fn take_compound(c: &mut Compound, k: &str) -> Option<Compound> {
    if !matches!(c.get(k), Some(Tag::Compound(_))) {
        return None;
    }
    match c.shift_remove(k) {
        Some(Tag::Compound(v)) => Some(v),
        _ => None,
    }
}
pub fn compound_mut<'a>(c: &'a mut Compound, k: &str) -> Option<&'a mut Compound> {
    match c.get_mut(k) {
        Some(Tag::Compound(v)) => Some(v),
        _ => None,
    }
}
/// Compound elements of a list. Empty for every other element type.
pub fn entries<'a>(c: &'a Compound, k: &str) -> &'a [Compound] {
    match c.get(k) {
        Some(Tag::List(List::Compound(v))) => v,
        _ => &[],
    }
}
pub fn entries_mut<'a>(c: &'a mut Compound, k: &str) -> &'a mut [Compound] {
    match c.get_mut(k) {
        Some(Tag::List(List::Compound(v))) => v,
        _ => &mut [],
    }
}
pub fn take_entries(c: &mut Compound, k: &str) -> Option<Vec<Compound>> {
    match c.get(k) {
        Some(Tag::List(List::Compound(_) | List::End)) => {}
        _ => return None,
    }
    match c.shift_remove(k) {
        Some(Tag::List(List::Compound(v))) => Some(v),
        _ => Some(vec![]),
    }
}
pub fn strings(c: &Compound, k: &str) -> Vec<String> {
    match c.get(k) {
        Some(Tag::List(List::String(v))) => v.clone(),
        _ => vec![],
    }
}
pub fn compounds(v: Vec<Compound>) -> Tag {
    Tag::List(if v.is_empty() {
        List::End
    } else {
        List::Compound(v)
    })
}
pub fn elements(list: List) -> Vec<Tag> {
    macro_rules! map {
        ($v:expr, $t:ident) => {
            $v.into_iter().map(Tag::$t).collect()
        };
    }
    match list {
        List::End => vec![],
        List::Byte(v) => map!(v, Byte),
        List::Short(v) => map!(v, Short),
        List::Int(v) => map!(v, Int),
        List::Long(v) => map!(v, Long),
        List::Float(v) => map!(v, Float),
        List::Double(v) => map!(v, Double),
        List::ByteArray(v) => map!(v, ByteArray),
        List::String(v) => map!(v, String),
        List::List(v) => map!(v, List),
        List::IntArray(v) => map!(v, IntArray),
        List::LongArray(v) => map!(v, LongArray),
        // Mixed lists keep each odd element below an empty key.
        List::Compound(v) => v
            .into_iter()
            .map(|mut c| {
                if c.len() == 1
                    && let Some(inner) = c.shift_remove("")
                {
                    return inner;
                }
                Tag::Compound(c)
            })
            .collect(),
    }
}
/// Apply `f` to each element and rebuild a valid list.
pub fn map_list(tag: &mut Tag, mut f: impl FnMut(Tag) -> Tag) {
    if let Tag::List(list) = tag {
        let list = std::mem::replace(list, List::End);
        *tag = snbt::list_of(elements(list).into_iter().map(&mut f).collect());
    }
}
pub fn update(c: &mut Compound, k: &str, f: impl FnOnce(Tag) -> Tag) {
    if let Some(slot) = c.get_mut(k) {
        let old = std::mem::replace(slot, Tag::Byte(0));
        *slot = f(old);
    }
}
pub fn halves(most: i64, least: i64) -> Tag {
    Tag::IntArray(vec![
        (most >> 32) as i32,
        most as i32,
        (least >> 32) as i32,
        least as i32,
    ])
}
pub fn uuid_text(s: &str) -> Option<Tag> {
    let parts: Vec<_> = s.split('-').collect();
    if parts.len() != 5 || parts.iter().any(|p| p.is_empty() || p.len() > 16) {
        return None;
    }
    let mut n = [0u64; 5];
    for (out, p) in n.iter_mut().zip(parts) {
        *out = u64::from_str_radix(p, 16).ok()?;
    }
    let most = (n[0] & 0xffff_ffff) << 32 | (n[1] & 0xffff) << 16 | (n[2] & 0xffff);
    let least = (n[3] & 0xffff) << 48 | (n[4] & 0xffff_ffff_ffff);
    Some(halves(most as i64, least as i64))
}
pub fn uuid_string(t: &Tag) -> Option<String> {
    let Tag::IntArray(v) = t else { return None };
    let [a, b, c, d] = v.as_slice() else {
        return None;
    };
    let (b, c) = (*b as u32, *c as u32);
    Some(format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:04x}{:08x}",
        *a as u32,
        b >> 16,
        b & 0xffff,
        c >> 16,
        c & 0xffff,
        *d as u32
    ))
}
/// Join a pair of longs. A zero id means that nobody was recorded.
pub fn join_uuid(c: &mut Compound, most: &str, least: &str, to: &str) {
    if let (Some(a), Some(b)) = (c.get(most).and_then(int), c.get(least).and_then(int)) {
        c.shift_remove(most);
        c.shift_remove(least);
        if a != 0 && b != 0 {
            c.insert(to.into(), halves(a, b));
        }
    }
}
/// Join `{L, M}` stored below `from`.
pub fn nested_uuid(c: &mut Compound, from: &str, to: &str) {
    if let Some(Tag::Compound(v)) = c.get(from)
        && let (Some(a), Some(b)) = (v.get("M").and_then(int), v.get("L").and_then(int))
    {
        let id = halves(a, b);
        c.shift_remove(from);
        if a != 0 && b != 0 {
            c.insert(to.into(), id);
        }
    }
}
pub fn text_uuid(c: &mut Compound, from: &str, to: &str) {
    if let Some(Tag::String(s)) = c.get(from) {
        let id = uuid_text(s);
        c.shift_remove(from);
        if let Some(id) = id {
            c.insert(to.into(), id);
        }
    }
}
/// `{X, Y, Z}` to a packed position.
pub fn xyz(c: &Compound, keys: [&str; 3]) -> Option<Tag> {
    Some(Tag::IntArray(vec![
        get_int(c, keys[0])?,
        get_int(c, keys[1])?,
        get_int(c, keys[2])?,
    ]))
}
pub fn position(c: &mut Compound, from: &str, to: &str) {
    if let Some(Tag::Compound(p)) = c.get(from)
        && let Some(pos) = xyz(p, ["X", "Y", "Z"])
    {
        c.shift_remove(from);
        c.insert(to.into(), pos);
    }
}
pub fn flat_position(c: &mut Compound, keys: [&str; 3], to: &str) {
    if let Some(pos) = xyz(c, keys) {
        for k in keys {
            c.shift_remove(k);
        }
        c.insert(to.into(), pos);
    }
}
