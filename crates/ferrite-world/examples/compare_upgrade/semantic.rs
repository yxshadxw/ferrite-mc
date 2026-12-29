//! Compare decoded cells, not palette indexes. Never substitute air for an
//! unknown state, an unreadable index or an absent section.
use super::*;

#[derive(Default, serde::Serialize)]
pub(super) struct Semantic {
    compared: BTreeMap<String, u64>,
    light_only_sections: u64,
    differences: BTreeMap<String, u64>,
    samples: BTreeMap<String, Vec<String>>,
}
impl Semantic {
    fn checked(&mut self, key: &str, n: usize) {
        *self.compared.entry(key.into()).or_default() += n as u64;
    }
    pub fn difference(&mut self, key: &str, pos: &str, n: usize) {
        *self.differences.entry(key.into()).or_default() += n as u64;
        let samples = self.samples.entry(key.into()).or_default();
        if samples.len() < 40 {
            samples.push(pos.into());
        }
    }
    pub fn chunk(&mut self, kind: &str, pos: &str, left: &Tag, right: &Tag) -> Result<()> {
        let (Tag::Compound(a), Tag::Compound(b)) = (left, right) else {
            return Err("bad record".into());
        };
        self.checked(kind, 1);
        if kind == "region" {
            if a.contains_key("Level") || b.contains_key("Level") {
                self.difference("unconverted legacy terrain", pos, 1);
                return Ok(());
            }
            let mut other = sections(b)?;
            for (y, s) in sections(a)? {
                let loc = format!("{pos} section {y}");
                let Some(t) = other.remove(&y) else {
                    if light_only(s) {
                        self.light_only_sections += 1;
                    } else {
                        self.difference("missing section", &loc, 1);
                    }
                    continue;
                };
                for (field, count, width) in [("block_states", 4096, 16), ("biomes", 64, 4)] {
                    let (Some(Tag::Compound(x)), Some(Tag::Compound(z))) =
                        (s.get(field), t.get(field))
                    else {
                        if s.get(field) != t.get(field) || s.contains_key(field) {
                            self.difference(&format!("absent or invalid {field}"), &loc, 1);
                        }
                        continue;
                    };
                    let l = Cells::read(x, count)?;
                    let r = Cells::read(z, count)?;
                    self.checked(field, count);
                    if l == r && l.data.is_empty() {
                        continue;
                    }
                    let mut changed = 0;
                    let mut sample = String::new();
                    for i in 0..count {
                        let (before, after) = (l.at(i)?, r.at(i)?);
                        if before != after {
                            if changed == 0 {
                                sample = format!(
                                    "{loc} local x={},y={},z={} {before:?} -> {after:?}",
                                    i % width,
                                    i / (width * width),
                                    i / width % width
                                );
                            }
                            changed += 1;
                        }
                    }
                    if changed > 0 {
                        self.difference(field, &sample, changed);
                    }
                }
            }
            for (y, s) in other {
                if light_only(s) {
                    self.light_only_sections += 1;
                } else {
                    self.difference("extra section", &format!("{pos} section {y}"), 1);
                }
            }
            self.records("block_entities", pos, a, b)?;
            self.records("entities", pos, a, b)?;
        } else if kind == "entities" {
            self.records("Entities", pos, a, b)?;
        }
        Ok(())
    }
    fn records(&mut self, field: &str, pos: &str, a: &Compound, b: &Compound) -> Result<()> {
        let mut right = records(b.get(field))?;
        for (id, left) in records(a.get(field))? {
            let loc = format!("{pos} {id}");
            let Some(other) = right.remove(&id) else {
                self.difference(&format!("missing {field}"), &loc, 1);
                continue;
            };
            self.checked(field, 1);
            if left != other && normalized(left) != normalized(other) {
                let detail = changes(&normalized(left), &normalized(other));
                self.difference(field, &format!("{loc}: {detail}"), 1);
            }
            self.items(&loc, left, other);
        }
        for id in right.keys() {
            self.difference(&format!("extra {field}"), &format!("{pos} {id}"), 1);
        }
        Ok(())
    }
    pub fn items(&mut self, pos: &str, a: &Compound, b: &Compound) {
        let stack = |c: &Compound| {
            c.contains_key("id") && (c.contains_key("count") || c.contains_key("Count"))
        };
        if stack(a) || stack(b) {
            self.checked("items", 1);
            if a != b {
                self.difference("items", &format!("{pos}: {}", changes(a, b)), 1);
            }
        }
        let empty = Compound::new();
        for key in a.keys().chain(b.keys().filter(|k| !a.contains_key(*k))) {
            fn child(v: Option<&Tag>) -> Option<&Compound> {
                match v {
                    Some(Tag::Compound(c)) => Some(c),
                    _ => None,
                }
            }
            let (x, y) = (a.get(key), b.get(key));
            if child(x).is_some() || child(y).is_some() {
                self.items(
                    &format!("{pos}.{key}"),
                    child(x).unwrap_or(&empty),
                    child(y).unwrap_or(&empty),
                );
            }
            let (l, r) = (entries(x), entries(y));
            for i in 0..l.len().max(r.len()) {
                self.items(
                    &format!("{pos}.{key}[{i}]"),
                    l.get(i).unwrap_or(&empty),
                    r.get(i).unwrap_or(&empty),
                );
            }
        }
    }
}
/// The changed fields with both values, so that a sample shows what is wrong.
fn changes(a: &Compound, b: &Compound) -> String {
    fn walk(path: &str, a: Option<&Tag>, b: Option<&Tag>, out: &mut Vec<String>) {
        if a == b {
            return;
        }
        if let (Some(Tag::Compound(x)), Some(Tag::Compound(y))) = (a, b) {
            for key in x.keys().chain(y.keys().filter(|k| !x.contains_key(*k))) {
                walk(&format!("{path}.{key}"), x.get(key), y.get(key), out);
            }
            return;
        }
        if let (Some(Tag::List(List::Compound(x))), Some(Tag::List(List::Compound(y)))) = (a, b)
            && x.len() == y.len()
        {
            for (i, (l, r)) in x.iter().zip(y).enumerate() {
                let (l, r) = (Tag::Compound(l.clone()), Tag::Compound(r.clone()));
                walk(&format!("{path}[{i}]"), Some(&l), Some(&r), out);
            }
            return;
        }
        let show = |t: Option<&Tag>| {
            t.map_or_else(
                || "none".into(),
                |t| format!("{t:?}").chars().take(160).collect::<String>(),
            )
        };
        out.push(format!("{path}: {} -> {}", show(a), show(b)));
    }
    let mut out = Vec::new();
    walk(
        "",
        Some(&Tag::Compound(a.clone())),
        Some(&Tag::Compound(b.clone())),
        &mut out,
    );
    out.join("; ")
}
fn entries(v: Option<&Tag>) -> &[Compound] {
    match v {
        Some(Tag::List(List::Compound(c))) => c,
        _ => &[],
    }
}
fn light_only(s: &Compound) -> bool {
    s.keys()
        .all(|k| matches!(k.as_str(), "Y" | "SkyLight" | "BlockLight"))
        && (s.contains_key("SkyLight") || s.contains_key("BlockLight"))
}
fn normalized(c: &Compound) -> Compound {
    let mut c = c.clone();
    if matches!(c.get("components"),Some(Tag::Compound(extra)) if extra.is_empty()) {
        c.shift_remove("components");
    }
    // Attribute holders are a map by registry id. Never collapse duplicates.
    if let Some(Tag::List(List::Compound(attrs))) = c.get_mut("attributes") {
        attrs.sort_by_key(|a| match a.get("id") {
            Some(Tag::String(id)) => id.clone(),
            _ => String::new(),
        });
    }
    c
}
fn records(v: Option<&Tag>) -> Result<BTreeMap<String, &Compound>> {
    if !matches!(v, None | Some(Tag::List(List::End | List::Compound(_)))) {
        return Err("bad entity list".into());
    }
    let mut out = BTreeMap::new();
    for (index, c) in entries(v).iter().enumerate() {
        let id = match (c.get("UUID"), c.get("x"), c.get("y"), c.get("z")) {
            (Some(Tag::IntArray(id)), _, _, _) => format!("{id:?}"),
            (_, Some(Tag::Int(x)), Some(Tag::Int(y)), Some(Tag::Int(z))) => format!("{x},{y},{z}"),
            _ => format!("index {index}"),
        };
        if out.insert(id, c).is_some() {
            return Err("duplicate entity key".into());
        }
    }
    Ok(out)
}
fn sections(c: &Compound) -> Result<BTreeMap<i32, &Compound>> {
    let mut out = BTreeMap::new();
    if !matches!(
        c.get("sections"),
        Some(Tag::List(List::End | List::Compound(_)))
    ) {
        return Err("bad sections".into());
    }
    for s in entries(c.get("sections")) {
        let y = match s.get("Y") {
            Some(Tag::Int(y)) => *y,
            Some(Tag::Byte(y)) => i32::from(*y),
            _ => return Err("section Y".into()),
        };
        if out.insert(y, s).is_some() {
            return Err("duplicate Y".into());
        }
    }
    Ok(out)
}
#[derive(Debug, PartialEq)]
enum State {
    Block(u16),
    Biome(String),
    Unknown(Tag),
}
fn state(tag: &Tag, block: bool) -> State {
    let mut attrs = Vec::new();
    let id = match tag {
        Tag::String(v) if !block => return State::Biome(v.clone()),
        Tag::String(v) => v,
        // A forced upgrade can leave a few original post-1.18 palettes.
        Tag::Compound(c)
            if block
                && c.contains_key("Name")
                && c.keys()
                    .all(|k| matches!(k.as_str(), "Name" | "Properties")) =>
        {
            let converted = c
                .iter()
                .map(|(k, v)| {
                    (
                        (if k == "Name" { "id" } else { "properties" }).into(),
                        v.clone(),
                    )
                })
                .collect();
            return state(&Tag::Compound(converted), block);
        }
        // Java encodes strings inside mixed compound lists under the empty key.
        Tag::Compound(c) if c.len() == 1 && matches!(c.get(""), Some(Tag::String(_))) => {
            let Tag::String(v) = &c[""] else {
                unreachable!()
            };
            return state(&Tag::String(v.clone()), block);
        }
        Tag::Compound(c)
            if block && c.keys().all(|k| matches!(k.as_str(), "id" | "properties")) =>
        {
            let Some(Tag::String(id)) = c.get("id") else {
                return State::Unknown(tag.clone());
            };
            if let Some(p) = c.get("properties") {
                let Tag::Compound(p) = p else {
                    return State::Unknown(tag.clone());
                };
                for (k, v) in p {
                    let Tag::String(v) = v else {
                        return State::Unknown(tag.clone());
                    };
                    attrs.push((k.as_str(), v.as_str()));
                }
            }
            id
        }
        _ => return State::Unknown(tag.clone()),
    };
    ferrite_data::blocks::state_id(id, &attrs)
        .map(State::Block)
        .unwrap_or_else(|| State::Unknown(tag.clone()))
}
#[derive(PartialEq)]
struct Cells<'a> {
    palette: Vec<State>,
    data: &'a [i64],
    bits: usize,
}
impl<'a> Cells<'a> {
    fn read(c: &'a Compound, n: usize) -> Result<Self> {
        let palette: Vec<_> = match c.get("palette") {
            Some(Tag::List(List::String(s))) => s
                .iter()
                .map(|id| state(&Tag::String(id.clone()), n == 4096))
                .collect(),
            Some(Tag::List(List::Compound(s))) => s
                .iter()
                .map(|id| state(&Tag::Compound(id.clone()), n == 4096))
                .collect(),
            _ => return Err("bad palette".into()),
        };
        if palette.is_empty() || palette.len() > n {
            return Err("invalid palette length".into());
        }
        let bits = ((palette.len() - 1).checked_ilog2().unwrap_or(0) as usize + 1)
            .max(if n == 4096 { 4 } else { 1 });
        let data = match c.get("data") {
            None if palette.len() == 1 => &[][..],
            Some(Tag::LongArray(d)) if d.len() == n.div_ceil(64 / bits) => d.as_slice(),
            _ => return Err("invalid data length".into()),
        };
        Ok(Self {
            palette,
            data,
            bits,
        })
    }
    fn at(&self, i: usize) -> Result<&State> {
        if self.data.is_empty() {
            return Ok(&self.palette[0]);
        }
        let per = 64 / self.bits;
        let index = (self.data[i / per] as u64 >> (i % per * self.bits)) & ((1 << self.bits) - 1);
        self.palette
            .get(index as usize)
            .ok_or_else(|| "palette index out of bounds".into())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn record(y: &str, palette: &str, word: i64) -> Tag {
        let mut data = vec![0; 256];
        data[0] = word;
        let Tag::Compound(mut c) =
            ferrite_nbt::snbt::parse(&format!("{{palette:{palette}}}")).unwrap()
        else {
            panic!()
        };
        c.insert("data".into(), Tag::LongArray(data));
        let mut s = Compound::new();
        s.insert("Y".into(), ferrite_nbt::snbt::parse(y).unwrap());
        s.insert("block_states".into(), c.into());
        let mut root = Compound::new();
        root.insert("sections".into(), Tag::List(List::Compound(vec![s])));
        root.into()
    }
    #[test]
    fn state_properties_and_real_cell_changes() {
        let l = record("1b", r#"["minecraft:stone","minecraft:dirt"]"#, 1);
        let r = record("1", r#"[{id:"minecraft:stone"},{id:"minecraft:dirt"}]"#, 1);
        let mut s = Semantic::default();
        s.chunk("region", "test", &l, &r).unwrap();
        assert!(s.differences.is_empty());
        let changed = record("1", r#"["minecraft:stone","minecraft:dirt"]"#, 16);
        s.chunk("region", "test", &l, &changed).unwrap();
        assert_eq!(s.differences["block_states"], 2);
    }
    #[test]
    fn light_outside_build_height_has_no_cells() {
        let Tag::Compound(mut c) = ferrite_nbt::snbt::parse("{Y:-5b,SkyLight:[B;0b]}").unwrap()
        else {
            panic!()
        };
        assert!(light_only(&c));
        c.insert("biomes".into(), Compound::new().into());
        assert!(!light_only(&c));
        let old =
            ferrite_nbt::snbt::parse(r#"{Name:"minecraft:oak_log",Properties:{axis:x}}"#).unwrap();
        let now =
            ferrite_nbt::snbt::parse(r#"{id:"minecraft:oak_log",properties:{axis:x}}"#).unwrap();
        assert_eq!(state(&old, true), state(&now, true));
        assert_ne!(
            state(&old, true),
            state(&Tag::from("minecraft:oak_log"), true)
        );
    }
    #[test]
    fn mixed_palette_strings_require_an_exact_wrapper() {
        let mut c = Compound::new();
        c.insert(String::new(), Tag::from("minecraft:stone"));
        assert_eq!(
            state(&Tag::Compound(c.clone()), true),
            state(&Tag::from("minecraft:stone"), true)
        );
        c.insert("extra".into(), Tag::Int(1));
        assert_ne!(
            state(&Tag::Compound(c), true),
            state(&Tag::from("minecraft:stone"), true)
        );
    }
    #[test]
    fn reordered_biomes_still_compare_by_position() {
        let make = |ids: [&str; 2], word| {
            let mut c = Compound::new();
            c.insert(
                "palette".into(),
                Tag::List(List::String(ids.map(String::from).to_vec())),
            );
            c.insert("data".into(), Tag::LongArray(vec![word]));
            c
        };
        let a = make(["ocean", "desert"], 1);
        let b = make(["desert", "ocean"], !1);
        let (a, b) = (Cells::read(&a, 64).unwrap(), Cells::read(&b, 64).unwrap());
        for i in 0..64 {
            assert_eq!(a.at(i).unwrap(), b.at(i).unwrap());
        }
    }
}
