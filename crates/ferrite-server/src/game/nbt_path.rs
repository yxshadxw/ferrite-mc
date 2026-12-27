//! The NBT path of `/data`, `execute store` and `execute if data` (vanilla `NbtPathArgument`):
//! `a.b[0]`, `a[-1]`, `a[]`, `a[{id:"x"}].c`, `a{b:1}`, `{a:1}.b` and `"quoted key"`. A path may
//! match several tags; reads and writes visit all of them in order.

use ferrite_nbt::{Compound, List, Tag, snbt};

use super::feedback::render;

/// `Tag.MAX_DEPTH`.
const MAX_DEPTH: usize = 512;

#[derive(Debug, Clone, PartialEq)]
enum Node {
    /// `name`.
    Key(String),
    /// `name{...}`: the compound under `name` when it matches.
    MatchKey(String, Compound),
    /// `{...}` in front: the root when it matches.
    MatchRoot(Compound),
    /// `[]`.
    All,
    /// `[n]`, from the end when negative.
    Index(i32),
    /// `[{...}]`: every matching element.
    MatchElement(Compound),
}

/// A parsed NBT path.
#[derive(Debug, Clone, PartialEq)]
pub struct NbtPath {
    /// Every node with the end of its text.
    nodes: Vec<(Node, usize)>,
    text: String,
}

/// Any of vanilla's collection tags, taken apart: a list, or an array of numbers.
struct Elements {
    items: Vec<Tag>,
    kind: Kind,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    List,
    Bytes,
    Ints,
    Longs,
}

fn long_of(tag: &Tag) -> Option<i64> {
    Some(match tag {
        Tag::Byte(v) => i64::from(*v),
        Tag::Short(v) => i64::from(*v),
        Tag::Int(v) => i64::from(*v),
        Tag::Long(v) => *v,
        Tag::Float(v) => *v as i64,
        Tag::Double(v) => *v as i64,
        _ => return None,
    })
}

impl Elements {
    fn of(tag: &Tag) -> Option<Self> {
        let list = |items| Self {
            items,
            kind: Kind::List,
        };
        Some(match tag {
            Tag::List(elements) => list(match elements {
                List::End => Vec::new(),
                List::Byte(v) => v.iter().map(|v| Tag::Byte(*v)).collect(),
                List::Short(v) => v.iter().map(|v| Tag::Short(*v)).collect(),
                List::Int(v) => v.iter().map(|v| Tag::Int(*v)).collect(),
                List::Long(v) => v.iter().map(|v| Tag::Long(*v)).collect(),
                List::Float(v) => v.iter().map(|v| Tag::Float(*v)).collect(),
                List::Double(v) => v.iter().map(|v| Tag::Double(*v)).collect(),
                List::String(v) => v.iter().cloned().map(Tag::String).collect(),
                List::List(v) => v.iter().cloned().map(Tag::List).collect(),
                List::ByteArray(v) => v.iter().cloned().map(Tag::ByteArray).collect(),
                List::IntArray(v) => v.iter().cloned().map(Tag::IntArray).collect(),
                List::LongArray(v) => v.iter().cloned().map(Tag::LongArray).collect(),
                // Lists of mixed types are saved with their elements under an empty key.
                List::Compound(v) => v
                    .iter()
                    .map(|entry| match entry.get("") {
                        Some(inner) if entry.len() == 1 => inner.clone(),
                        _ => Tag::Compound(entry.clone()),
                    })
                    .collect(),
            }),
            Tag::ByteArray(v) => Self {
                items: v.iter().map(|v| Tag::Byte(*v as _)).collect(),
                kind: Kind::Bytes,
            },
            Tag::IntArray(v) => Self {
                items: v.iter().map(|v| Tag::Int(*v)).collect(),
                kind: Kind::Ints,
            },
            Tag::LongArray(v) => Self {
                items: v.iter().map(|v| Tag::Long(*v)).collect(),
                kind: Kind::Longs,
            },
            _ => return None,
        })
    }

    fn into_tag(self) -> Tag {
        let longs = || self.items.iter().filter_map(long_of);
        match self.kind {
            Kind::List => snbt::list_of(self.items),
            Kind::Bytes => Tag::ByteArray(longs().map(|v| v as _).collect()),
            Kind::Ints => Tag::IntArray(longs().map(|v| v as i32).collect()),
            Kind::Longs => Tag::LongArray(longs().collect()),
        }
    }

    /// The value as an element of this collection; an array takes numbers only.
    fn fit(&self, value: Tag) -> Option<Tag> {
        Some(match self.kind {
            Kind::List => value,
            Kind::Bytes => Tag::Byte(long_of(&value)? as _),
            Kind::Ints => Tag::Int(long_of(&value)? as i32),
            Kind::Longs => Tag::Long(long_of(&value)?),
        })
    }

    fn add(&mut self, index: usize, value: Tag) -> bool {
        match self.fit(value) {
            Some(value) => {
                self.items.insert(index, value);
                true
            }
            None => false,
        }
    }

    fn set(&mut self, index: usize, value: Tag) -> bool {
        match self.fit(value) {
            Some(value) => {
                self.items[index] = value;
                true
            }
            None => false,
        }
    }

    fn resolve(&self, index: i32) -> Option<usize> {
        let size = self.items.len() as i64;
        let index = i64::from(index) + if index < 0 { size } else { 0 };
        (0..size).contains(&index).then_some(index as usize)
    }
}

/// The elements of a list as separate tags.
pub(super) fn elements(list: &List) -> Vec<Tag> {
    Elements::of(&Tag::List(list.clone())).map_or_else(Vec::new, |list| list.items)
}

/// `NbtUtils.compareNbt(pattern, tag, true)`: a compound may have more keys, a list more
/// elements in any order.
fn matches(pattern: &Tag, tag: &Tag) -> bool {
    match (pattern, tag) {
        (Tag::Compound(pattern), Tag::Compound(tag)) => matches_compound(pattern, tag),
        (Tag::List(_), Tag::List(_)) => {
            let (Some(pattern), Some(tag)) = (Elements::of(pattern), Elements::of(tag)) else {
                return false;
            };
            if pattern.items.is_empty() {
                return tag.items.is_empty();
            }
            tag.items.len() >= pattern.items.len()
                && pattern
                    .items
                    .iter()
                    .all(|wanted| tag.items.iter().any(|tag| matches(wanted, tag)))
        }
        _ => pattern == tag,
    }
}

fn matches_compound(pattern: &Compound, tag: &Compound) -> bool {
    tag.len() >= pattern.len()
        && pattern
            .iter()
            .all(|(key, wanted)| tag.get(key).is_some_and(|tag| matches(wanted, tag)))
}

fn matches_pattern(pattern: &Compound, tag: &Tag) -> bool {
    matches!(tag, Tag::Compound(tag) if matches_compound(pattern, tag))
}

/// How deep the containers of a tag go.
fn depth(tag: &Tag) -> usize {
    match tag {
        Tag::Compound(map) => 1 + map.values().map(depth).max().unwrap_or(0),
        Tag::List(List::Compound(list)) => {
            1 + list
                .iter()
                .flat_map(|entry| entry.values())
                .map(|tag| 1 + depth(tag))
                .max()
                .unwrap_or(0)
        }
        Tag::List(List::List(list)) => {
            1 + list
                .iter()
                .map(|list| depth(&Tag::List(list.clone())))
                .max()
                .unwrap_or(0)
        }
        _ => 0,
    }
}

type Visit<'a> = dyn FnMut(&mut Tag) -> Result<(), String> + 'a;

impl Node {
    fn get(&self, tag: &Tag, out: &mut Vec<Tag>) {
        match self {
            Self::Key(key) => {
                if let Tag::Compound(map) = tag {
                    out.extend(map.get(key).cloned());
                }
            }
            Self::MatchKey(key, pattern) => {
                if let Tag::Compound(map) = tag {
                    out.extend(
                        map.get(key)
                            .filter(|tag| matches_pattern(pattern, tag))
                            .cloned(),
                    );
                }
            }
            Self::MatchRoot(pattern) => {
                if matches_pattern(pattern, tag) {
                    out.push(tag.clone());
                }
            }
            Self::All => out.extend(Elements::of(tag).into_iter().flat_map(|list| list.items)),
            Self::Index(index) => {
                if let Some(mut list) = Elements::of(tag)
                    && let Some(index) = list.resolve(*index)
                {
                    out.push(list.items.swap_remove(index));
                }
            }
            Self::MatchElement(pattern) => {
                if matches!(tag, Tag::List(_)) {
                    out.extend(
                        Elements::of(tag)
                            .into_iter()
                            .flat_map(|list| list.items)
                            .filter(|tag| matches_pattern(pattern, tag)),
                    );
                }
            }
        }
    }

    /// `Node.createPreferredParentTag`: what an earlier node creates for this one.
    fn parent(&self) -> Tag {
        match self {
            Self::Key(_) | Self::MatchKey(..) | Self::MatchRoot(_) => {
                Tag::Compound(Compound::new())
            }
            Self::All | Self::Index(_) | Self::MatchElement(_) => Tag::List(List::End),
        }
    }

    /// Visits the tags this node selects in `tag`; with `create`, vanilla's `getOrCreateTag`
    /// first makes one where there is none.
    fn visit(&self, tag: &mut Tag, create: Option<&Tag>, f: &mut Visit) -> Result<(), String> {
        match self {
            Self::Key(key) => {
                let Tag::Compound(map) = tag else {
                    return Ok(());
                };
                if let Some(create) = create
                    && !map.contains_key(key)
                {
                    map.insert(key.clone(), create.clone());
                }
                map.get_mut(key).map_or(Ok(()), f)
            }
            Self::MatchKey(key, pattern) => {
                let Tag::Compound(map) = tag else {
                    return Ok(());
                };
                if create.is_some() && !map.contains_key(key) {
                    map.insert(key.clone(), Tag::Compound(pattern.clone()));
                }
                map.get_mut(key)
                    .filter(|tag| matches_pattern(pattern, tag))
                    .map_or(Ok(()), f)
            }
            Self::MatchRoot(pattern) => {
                if matches_pattern(pattern, tag) {
                    f(tag)?;
                }
                Ok(())
            }
            Self::All | Self::Index(_) | Self::MatchElement(_) => {
                if matches!(self, Self::MatchElement(_)) && !matches!(tag, Tag::List(_)) {
                    return Ok(());
                }
                let Some(mut list) = Elements::of(tag) else {
                    return Ok(());
                };
                match (self, create) {
                    (Self::All, Some(create)) if list.items.is_empty() => {
                        list.add(0, create.clone());
                    }
                    (Self::MatchElement(pattern), Some(_))
                        if !list.items.iter().any(|tag| matches_pattern(pattern, tag)) =>
                    {
                        list.items.push(Tag::Compound(pattern.clone()));
                    }
                    _ => {}
                }
                let only = match self {
                    Self::Index(index) => match list.resolve(*index) {
                        Some(index) => Some(index),
                        None => return Ok(()),
                    },
                    _ => None,
                };
                let mut result = Ok(());
                for (index, item) in list.items.iter_mut().enumerate() {
                    let chosen = match self {
                        Self::MatchElement(pattern) => matches_pattern(pattern, item),
                        _ => only.is_none_or(|only| only == index),
                    };
                    if chosen {
                        result = f(item);
                        if result.is_err() {
                            break;
                        }
                    }
                }
                *tag = list.into_tag();
                result
            }
        }
    }

    /// `Node.setTag`: how many tags changed.
    fn set(&self, tag: &mut Tag, value: &Tag) -> usize {
        match self {
            Self::Key(key) => match tag {
                Tag::Compound(map) => {
                    let old = map.insert(key.clone(), value.clone());
                    usize::from(old.as_ref() != Some(value))
                }
                _ => 0,
            },
            Self::MatchKey(key, pattern) => match tag {
                Tag::Compound(map) => match map.get_mut(key) {
                    Some(old) if matches_pattern(pattern, old) && old != value => {
                        *old = value.clone();
                        1
                    }
                    _ => 0,
                },
                _ => 0,
            },
            Self::MatchRoot(_) => 0,
            Self::MatchElement(_) if !matches!(tag, Tag::List(_)) => 0,
            Self::All | Self::Index(_) | Self::MatchElement(_) => {
                let Some(mut list) = Elements::of(tag) else {
                    return 0;
                };
                let mut changed = 0;
                match self {
                    Self::All => {
                        if list.items.is_empty() {
                            list.add(0, value.clone());
                            changed = 1;
                        } else {
                            changed = list.items.iter().filter(|item| *item != value).count();
                            if changed > 0 {
                                match list.fit(value.clone()) {
                                    Some(value) => list.items.fill(value),
                                    None => {
                                        list.items.clear();
                                        changed = 0;
                                    }
                                }
                            }
                        }
                    }
                    Self::Index(index) => {
                        if let Some(index) = list.resolve(*index)
                            && list.items[index] != *value
                            && list.set(index, value.clone())
                        {
                            changed = 1;
                        }
                    }
                    Self::MatchElement(pattern) => {
                        if list.items.is_empty() {
                            list.items.push(value.clone());
                            changed = 1;
                        }
                        for item in &mut list.items {
                            if matches_pattern(pattern, item) && item != value {
                                *item = value.clone();
                                changed += 1;
                            }
                        }
                    }
                    _ => {}
                }
                *tag = list.into_tag();
                changed
            }
        }
    }

    /// `Node.removeTag`: how many tags went.
    fn remove(&self, tag: &mut Tag) -> usize {
        match self {
            Self::Key(key) => match tag {
                Tag::Compound(map) => usize::from(map.shift_remove(key).is_some()),
                _ => 0,
            },
            Self::MatchKey(key, pattern) => match tag {
                Tag::Compound(map)
                    if map
                        .get(key)
                        .is_some_and(|tag| matches_pattern(pattern, tag)) =>
                {
                    map.shift_remove(key);
                    1
                }
                _ => 0,
            },
            Self::MatchRoot(_) => 0,
            Self::MatchElement(_) if !matches!(tag, Tag::List(_)) => 0,
            Self::All | Self::Index(_) | Self::MatchElement(_) => {
                let Some(mut list) = Elements::of(tag) else {
                    return 0;
                };
                let before = list.items.len();
                match self {
                    Self::Index(index) => {
                        if let Some(index) = list.resolve(*index) {
                            list.items.remove(index);
                        }
                    }
                    Self::MatchElement(pattern) => {
                        list.items.retain(|tag| !matches_pattern(pattern, tag));
                    }
                    _ => list.items.clear(),
                }
                let removed = before - list.items.len();
                *tag = list.into_tag();
                removed
            }
        }
    }
}

struct Reader<'a> {
    text: &'a str,
    pos: usize,
}

impl Reader<'_> {
    fn peek(&self) -> Option<char> {
        self.text[self.pos..].chars().next()
    }

    fn pattern(&mut self) -> Result<Compound, String> {
        let (tag, end) =
            snbt::parse_prefix(&self.text[self.pos..]).map_err(|error| error.to_string())?;
        self.pos += end;
        match tag {
            Tag::Compound(pattern) => Ok(pattern),
            _ => Err(render("arguments.nbtpath.node.invalid", &[])),
        }
    }

    fn close(&mut self) -> Result<(), String> {
        if self.peek() != Some(']') {
            return Err("Expected ']'".into());
        }
        self.pos += 1;
        Ok(())
    }

    fn node(&mut self, first: bool) -> Result<Node, String> {
        let invalid = || render("arguments.nbtpath.node.invalid", &[]);
        match self.peek() {
            Some('{') if first => Ok(Node::MatchRoot(self.pattern()?)),
            Some('[') => {
                self.pos += 1;
                match self.peek() {
                    Some('{') => {
                        let pattern = self.pattern()?;
                        self.close()?;
                        Ok(Node::MatchElement(pattern))
                    }
                    Some(']') => {
                        self.pos += 1;
                        Ok(Node::All)
                    }
                    _ => {
                        let rest = &self.text[self.pos..];
                        let end = rest
                            .find(|c: char| !c.is_ascii_digit() && c != '-' && c != '.')
                            .unwrap_or(rest.len());
                        let index = rest[..end]
                            .parse()
                            .map_err(|_| format!("Invalid integer '{}'", &rest[..end]))?;
                        self.pos += end;
                        self.close()?;
                        Ok(Node::Index(index))
                    }
                }
            }
            Some(quote @ ('"' | '\'')) => {
                let mut name = String::new();
                let mut escaped = false;
                self.pos += 1;
                loop {
                    let c = self.peek().ok_or("Unclosed quoted string")?;
                    self.pos += c.len_utf8();
                    if escaped {
                        name.push(c);
                        escaped = false;
                    } else if c == '\\' {
                        escaped = true;
                    } else if c == quote {
                        break;
                    } else {
                        name.push(c);
                    }
                }
                self.named(name)
            }
            _ => {
                let rest = &self.text[self.pos..];
                let end = rest
                    .find([' ', '"', '\'', '[', ']', '.', '{', '}'])
                    .unwrap_or(rest.len());
                if end == 0 {
                    return Err(invalid());
                }
                let name = rest[..end].to_owned();
                self.pos += end;
                self.named(name)
            }
        }
    }

    fn named(&mut self, name: String) -> Result<Node, String> {
        if name.is_empty() {
            return Err(render("arguments.nbtpath.node.invalid", &[]));
        }
        Ok(if self.peek() == Some('{') {
            Node::MatchKey(name, self.pattern()?)
        } else {
            Node::Key(name)
        })
    }
}

impl NbtPath {
    /// Parses `input`; an empty path selects the root tag.
    pub fn parse(input: &str) -> Result<Self, String> {
        let text = input.trim();
        let mut reader = Reader { text, pos: 0 };
        let mut nodes = Vec::new();
        while reader.pos < text.len() {
            let node = reader.node(nodes.is_empty())?;
            nodes.push((node, reader.pos));
            match reader.peek() {
                None | Some('[' | '{') => {}
                Some('.') => {
                    reader.pos += 1;
                    if reader.pos == text.len() {
                        return Err(render("arguments.nbtpath.node.invalid", &[]));
                    }
                }
                Some(_) => return Err("Expected '.'".into()),
            }
        }
        Ok(Self {
            nodes,
            text: text.to_owned(),
        })
    }

    /// The path as typed.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// `NbtPath.createNotFoundException`, for the node at `at`.
    fn not_found(&self, at: usize) -> String {
        let end = self.nodes.get(at).map_or(self.text.len(), |node| node.1);
        render("arguments.nbtpath.nothing_found", &[&self.text[..end]])
    }

    /// Every tag at this path; an error when there is none.
    pub fn get_all(&self, root: &Tag) -> Result<Vec<Tag>, String> {
        let mut tags = vec![root.clone()];
        for (at, (node, _)) in self.nodes.iter().enumerate() {
            let mut next = Vec::new();
            for tag in &tags {
                node.get(tag, &mut next);
            }
            if next.is_empty() {
                return Err(self.not_found(at));
            }
            tags = next;
        }
        Ok(tags)
    }

    /// `NbtPath.countMatching`.
    pub fn count(&self, root: &Tag) -> usize {
        self.get_all(root).map_or(0, |tags| tags.len())
    }

    /// The first tag at this path.
    #[cfg(test)]
    pub fn get(&self, root: &Tag) -> Option<Tag> {
        self.get_all(root).ok()?.into_iter().next()
    }

    /// Calls `f` for the parents of the last node, creating what is missing on the way.
    fn parents(
        &self,
        root: &mut Tag,
        create: bool,
        f: &mut dyn FnMut(&mut Tag, &Node) -> Result<(), String>,
    ) -> Result<(), String> {
        type Leaf<'a> = dyn FnMut(&mut Tag, &Node) -> Result<(), String> + 'a;
        fn walk(
            tag: &mut Tag,
            nodes: &[(Node, usize)],
            create: bool,
            at: usize,
            reached: &mut usize,
            f: &mut Leaf,
        ) -> Result<(), String> {
            *reached = (*reached).max(at);
            match nodes {
                [] => Ok(()),
                [(last, _)] => f(tag, last),
                [(node, _), rest @ ..] => {
                    let parent = create.then(|| rest[0].0.parent());
                    node.visit(tag, parent.as_ref(), &mut |tag| {
                        walk(tag, rest, create, at + 1, reached, f)
                    })
                }
            }
        }
        let mut reached = 0;
        walk(root, &self.nodes, create, 0, &mut reached, f)?;
        if create && reached + 1 < self.nodes.len() {
            return Err(self.not_found(reached));
        }
        Ok(())
    }

    fn check_depth(&self, value: &Tag) -> Result<(), String> {
        if depth(value) + self.nodes.len() >= MAX_DEPTH {
            return Err(render("arguments.nbtpath.too_deep", &[]));
        }
        Ok(())
    }

    /// Writes `value` at every tag of this path, creating missing parents; how many changed.
    pub fn set(&self, root: &mut Tag, value: &Tag) -> Result<usize, String> {
        self.check_depth(value)?;
        let mut changed = 0;
        self.parents(root, true, &mut |tag, last| {
            changed += last.set(tag, value);
            Ok(())
        })?;
        Ok(changed)
    }

    /// `NbtPath.getOrCreate`: calls `f` for every tag at this path.
    fn or_create(&self, root: &mut Tag, create: &Tag, f: &mut Visit) -> Result<(), String> {
        if self.nodes.is_empty() {
            return f(root);
        }
        let mut found = false;
        self.parents(root, true, &mut |tag, last| {
            last.visit(tag, Some(create), &mut |tag| {
                found = true;
                f(tag)
            })
        })?;
        if found || self.nodes.len() == 1 {
            Ok(())
        } else {
            Err(self.not_found(self.nodes.len() - 1))
        }
    }

    /// `modify ... merge`: merges the compounds `values` into every compound at this path; how
    /// many changed.
    pub fn merge(&self, root: &mut Tag, values: &[Tag]) -> Result<usize, String> {
        let expected = |tag: &Tag| {
            render(
                "commands.data.modify.expected_object",
                &[&snbt::format(tag)],
            )
        };
        let mut merged = Compound::new();
        for value in values {
            let Tag::Compound(value) = value else {
                return Err(expected(value));
            };
            merge_compound(&mut merged, value);
        }
        self.check_depth(&Tag::Compound(merged.clone()))?;
        let mut changed = 0;
        self.or_create(root, &Tag::Compound(Compound::new()), &mut |tag| {
            let Tag::Compound(map) = tag else {
                return Err(expected(tag));
            };
            let before = map.clone();
            merge_compound(map, &merged);
            changed += usize::from(*map != before);
            Ok(())
        })?;
        Ok(changed)
    }

    /// `modify ... append/prepend/insert`: adds `values` in order at `index`, counted from the
    /// end when negative, to every list at this path; how many lists changed.
    pub fn insert(&self, root: &mut Tag, index: i32, values: &[Tag]) -> Result<usize, String> {
        for value in values {
            self.check_depth(value)?;
        }
        let mut changed = 0;
        self.or_create(root, &Tag::List(List::End), &mut |tag| {
            let Some(mut list) = Elements::of(tag) else {
                return Err(render(
                    "commands.data.modify.expected_list",
                    &[&snbt::format(tag)],
                ));
            };
            let size = list.items.len() as i64;
            let mut at = i64::from(index) + if index < 0 { size + 1 } else { 0 };
            let mut grew = false;
            for value in values {
                if !(0..=list.items.len() as i64).contains(&at) {
                    return Err(render(
                        "commands.data.modify.invalid_index",
                        &[&at.to_string()],
                    ));
                }
                if list.add(at as usize, value.clone()) {
                    at += 1;
                    grew = true;
                }
            }
            *tag = list.into_tag();
            changed += usize::from(grew);
            Ok(())
        })?;
        Ok(changed)
    }

    /// Removes the tags at this path; how many there were.
    pub fn remove(&self, root: &mut Tag) -> usize {
        let mut removed = 0;
        let _ = self.parents(root, false, &mut |tag, last| {
            removed += last.remove(tag);
            Ok(())
        });
        removed
    }
}

/// `CompoundTag.merge`.
fn merge_compound(target: &mut Compound, other: &Compound) {
    for (key, value) in other {
        match (target.get_mut(key), value) {
            (Some(Tag::Compound(existing)), Tag::Compound(value)) => {
                merge_compound(existing, value);
            }
            (Some(existing), value) => *existing = value.clone(),
            (None, value) => {
                target.insert(key.clone(), value.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(text: &str) -> Tag {
        snbt::parse(text).unwrap()
    }

    fn path(text: &str) -> NbtPath {
        NbtPath::parse(text).unwrap()
    }

    #[test]
    fn paths_resolve_and_write() {
        let mut root = tag("{a:{b:[1,2,3]},s:\"x\"}");
        assert_eq!(path("a.b[1]").get(&root), Some(Tag::Int(2)));
        assert_eq!(path("a.b[-1]").get(&root), Some(Tag::Int(3)));
        assert_eq!(path("a.b[1]").set(&mut root, &Tag::Int(9)), Ok(1));
        assert_eq!(path("a.b[1]").set(&mut root, &Tag::Int(9)), Ok(0));
        assert_eq!(snbt::format(&root), "{a:{b:[1,9,3]},s:\"x\"}");
        assert_eq!(path("missing.leaf").get(&root), None);
        assert_eq!(
            path("a.missing.leaf").get_all(&root),
            Err("Found no elements matching a.missing".into())
        );
        for bad in ["a..b", "a[", "a.", "a[1", ".a", "a.{b:1}", "a[x]"] {
            assert!(NbtPath::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_path_can_match_many_tags() {
        let mut root = tag("{l:[{id:\"a\",n:1},{id:\"b\",n:2},{id:\"a\",n:3}],\"x y\":{z:1}}");
        assert_eq!(path("l[].n").count(&root), 3);
        assert_eq!(
            path("l[{id:\"a\"}].n").get_all(&root),
            Ok(vec![Tag::Int(1), Tag::Int(3)])
        );
        assert_eq!(path("\"x y\".z").get(&root), Some(Tag::Int(1)));
        assert_eq!(path("\"x y\"{z:1}.z").count(&root), 1);
        assert_eq!(path("\"x y\"{z:2}.z").count(&root), 0);
        assert_eq!(path("{\"x y\":{z:1}}.l[0].n").count(&root), 1);
        assert_eq!(path("l[].n").set(&mut root, &Tag::Int(3)), Ok(2));
        assert_eq!(path("l[{id:\"a\"}]").remove(&mut root), 2);
        assert_eq!(
            snbt::format(&path("l").get(&root).unwrap()),
            "[{id:\"b\",n:3}]"
        );
        // A filter that finds nothing makes what it looks for.
        assert_eq!(path("l[{id:\"c\"}].n").set(&mut root, &Tag::Int(7)), Ok(1));
        assert_eq!(
            snbt::format(&path("l").get(&root).unwrap()),
            "[{id:\"b\",n:3},{id:\"c\",n:7}]"
        );
        assert_eq!(path("l[5].n").remove(&mut root), 0);
        assert!(path("l[5].n").set(&mut root, &Tag::Int(7)).is_err());
    }

    #[test]
    fn merge_remove_and_list_edits() {
        let mut root = tag("{a:{b:1}}");
        assert_eq!(path("a").merge(&mut root, &[tag("{c:2}")]), Ok(1));
        assert_eq!(snbt::format(&root), "{a:{b:1,c:2}}");
        assert_eq!(path("a").merge(&mut root, &[tag("{b:1}")]), Ok(0));
        assert!(path("a.b").merge(&mut root, &[tag("{b:1}")]).is_err());
        let list = path("l");
        assert_eq!(list.insert(&mut root, -1, &[Tag::Int(1)]), Ok(1));
        assert_eq!(list.insert(&mut root, -1, &[Tag::Int(2)]), Ok(1));
        assert_eq!(list.insert(&mut root, 0, &[Tag::Int(0)]), Ok(1));
        assert_eq!(
            list.insert(&mut root, -2, &[Tag::Int(8), Tag::Int(9)]),
            Ok(1)
        );
        assert_eq!(snbt::format(&root), "{a:{b:1,c:2},l:[0,1,8,9,2]}");
        assert_eq!(
            list.insert(&mut root, 9, &[Tag::Int(0)]),
            Err("Invalid list index: 9".into())
        );
        assert!(path("a").insert(&mut root, 0, &[Tag::Int(0)]).is_err());
        assert_eq!(list.remove(&mut root), 1);
        assert_eq!(path("a.b").remove(&mut root), 1);
        assert_eq!(path("nope").remove(&mut root), 0);
    }

    #[test]
    fn arrays_take_numbers_only() {
        let mut root = tag("{a:[I;1,2]}");
        assert_eq!(path("a").insert(&mut root, -1, &[Tag::Byte(3)]), Ok(1));
        assert_eq!(
            path("a").insert(&mut root, -1, &[Tag::String("x".into())]),
            Ok(0)
        );
        assert_eq!(path("a[0]").set(&mut root, &Tag::Int(5)), Ok(1));
        assert_eq!(snbt::format(&root), "{a:[I;5,2,3]}");
    }
}
