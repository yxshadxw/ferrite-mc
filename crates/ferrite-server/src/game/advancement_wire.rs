//! Network form and place on the screen of advancements that data packs add or change.
//!
//! The game's own advancements come encoded (see `advancement_packets`). A pack's are encoded
//! here, and the tree they belong to is laid out again: vanilla's `TreeNodePosition` is the
//! tree-drawing algorithm of Buchheim, Jünger and Leipert, one row per leaf. The tests encode
//! every vanilla advancement and compare the bytes with what the real server wrote.

use std::collections::{BTreeMap, BTreeSet};

use ferrite_datapack::Entry as File;
use ferrite_item::{Component, ItemStack};
use ferrite_protocol::{Encode, VarInt};
use serde_json::Value;

use super::advancement_packets::Entry;

const FLAG_BACKGROUND: i32 = 1;
const FLAG_TOAST: i32 = 2;
const FLAG_HIDDEN: i32 = 4;

fn string(out: &mut Vec<u8>, text: &str) {
    VarInt(text.len() as i32).encode(out);
    out.extend_from_slice(text.as_bytes());
}

fn component(value: &Value) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    ferrite_text::Component::from_json_value(value.clone())
        .and_then(|text| text.try_encode_network(&mut out))
        .map_err(|error| error.to_string())?;
    Ok(out)
}

/// `ItemStackTemplate`: the item, the count and the component patch.
fn icon(value: &Value) -> Result<Vec<u8>, String> {
    let id = value["id"].as_str().ok_or("an icon needs an item")?;
    let count = value["count"].as_i64().unwrap_or(1) as i32;
    let mut stack = ItemStack::from_name(id)
        .ok_or_else(|| format!("no item {id}"))?
        .copy_with_count(count.max(1));
    for (name, value) in value["components"].as_object().into_iter().flatten() {
        let id = ferrite_item::component_id(name).ok_or_else(|| format!("no component {name}"))?;
        let tag = ferrite_loot::json_to_tag(value).ok_or("a component cannot be read")?;
        stack.components.insert(id, Component::from_nbt(id, &tag));
    }
    stack
        .encode_template()
        .ok_or_else(|| format!("{id} cannot be sent"))
}

/// Encodes one advancement file, at the origin of the screen.
fn encode(id: &str, file: &Value) -> Result<Entry, String> {
    let criteria = file["criteria"]
        .as_object()
        .filter(|criteria| !criteria.is_empty())
        .ok_or("an advancement needs criteria")?;
    let requirements: Vec<Vec<String>> = match file.get("requirements") {
        None => criteria.keys().map(|name| vec![name.clone()]).collect(),
        Some(groups) => serde_json::from_value(groups.clone())
            .map_err(|_| "`requirements` must be lists of criteria")?,
    };
    // `AdvancementRequirements.validate`.
    let named: BTreeSet<&String> = requirements.iter().flatten().collect();
    if let Some(odd) = named.iter().find(|name| !criteria.contains_key(**name)) {
        return Err(format!("`requirements` names an unknown criterion {odd}"));
    }
    if let Some(left) = criteria.keys().find(|name| !named.contains(name)) {
        return Err(format!("`requirements` leaves out criterion {left}"));
    }
    let parent = file["parent"].as_str().map(ferrite_datapack::full_id);
    let display = file.get("display");
    let flag = |name: &str, otherwise: bool| {
        display.map_or(!otherwise && otherwise, |display| {
            display[name].as_bool().unwrap_or(otherwise)
        })
    };
    let hidden = flag("hidden", false);
    let frame = display.map_or("task", |display| {
        display["frame"].as_str().unwrap_or("task")
    });

    let mut wire = Vec::new();
    string(&mut wire, id);
    parent.is_some().encode(&mut wire);
    if let Some(parent) = &parent {
        string(&mut wire, parent);
    }
    display.is_some().encode(&mut wire);
    if let Some(display) = display {
        let text = |name: &str| {
            let value = display.get(name).ok_or(format!("no `{name}`"))?;
            component(value).map_err(|error| format!("`{name}`: {error}"))
        };
        wire.extend(text("title")?);
        wire.extend(text("description")?);
        wire.extend(icon(&display["icon"])?);
        let kind = ["task", "challenge", "goal"]
            .iter()
            .position(|kind| *kind == frame)
            .ok_or_else(|| format!("no frame {frame}"))?;
        VarInt(kind as i32).encode(&mut wire);
        let background = display["background"].as_str();
        let flags = [
            (background.is_some(), FLAG_BACKGROUND),
            (flag("show_toast", true), FLAG_TOAST),
            (hidden, FLAG_HIDDEN),
        ];
        let flags: i32 = flags.iter().filter(|f| f.0).map(|f| f.1).sum();
        wire.extend(flags.to_be_bytes());
        if let Some(background) = background {
            string(&mut wire, &ferrite_datapack::full_id(background));
        }
    }
    VarInt(requirements.len() as i32).encode(&mut wire);
    for group in &requirements {
        VarInt(group.len() as i32).encode(&mut wire);
        for name in group {
            string(&mut wire, name);
        }
    }
    let telemetry = file["sends_telemetry_event"].as_bool().unwrap_or(false);
    telemetry.encode(&mut wire);
    wire.extend([0; 8]);
    Ok(Entry {
        prefix: format!("{id}#"),
        id: id.to_owned(),
        parent,
        hidden,
        frame: frame.to_owned(),
        announce: flag("announce_to_chat", true),
        title: display.map(|display| display["title"].clone()),
        description: display.map(|display| display["description"].clone()),
        displayed: display.is_some(),
        requirements,
        wire,
    })
}

/// The advancements to show when packs changed some of `files`: `vanilla` has the encoded ones of
/// the game, `changed` tells which files are not the game's own. The second list says what is
/// wrong with those that cannot be used.
pub fn build(
    files: &[File],
    vanilla: &BTreeMap<String, Entry>,
    changed: &BTreeSet<&str>,
) -> (BTreeMap<String, Entry>, Vec<String>) {
    let mut failures = Vec::new();
    let mut all = BTreeMap::new();
    let known: BTreeMap<&str, &Value> = (files.iter())
        .map(|(id, file)| (id.as_str(), &**file))
        .collect();
    let mut fail = |id: &str, reason: String| failures.push(format!("advancement {id}: {reason}"));
    for (id, file) in &known {
        if !changed.contains(id) {
            if let Some(entry) = vanilla.get(*id) {
                all.insert((*id).to_owned(), entry.clone());
            }
            continue;
        }
        match encode(id, file) {
            Ok(entry) => {
                all.insert((*id).to_owned(), entry);
            }
            Err(reason) => fail(id, reason),
        }
    }
    // `AdvancementTree.addAll`: one without its parent, or its own ancestor, is not there.
    let parent_of = |id: &str| known.get(id).and_then(|file| file["parent"].as_str());
    let root_of = |id: &str| -> Result<String, String> {
        let mut current = id.to_owned();
        for _ in 0..=known.len() {
            let Some(parent) = parent_of(&current).map(ferrite_datapack::full_id) else {
                return Ok(current);
            };
            if !known.contains_key(&*parent) {
                return Err(format!("no parent {parent}"));
            }
            current = parent;
        }
        Err("it is its own ancestor".to_owned())
    };
    let mut stale: BTreeSet<String> = (vanilla.keys())
        .filter(|id| !known.contains_key(id.as_str()))
        .filter_map(|id| root_in(vanilla, id))
        .collect();
    let ids: Vec<String> = all.keys().cloned().collect();
    for id in ids {
        match root_of(&id) {
            Ok(root) => {
                if changed.contains(id.as_str()) {
                    stale.insert(root);
                }
            }
            Err(reason) => {
                all.remove(&id);
                fail(&id, reason);
            }
        }
    }
    let children = children(&all);
    place(&mut all, &stale, &children);
    (all, failures)
}

/// The root of `id` among the game's own advancements.
fn root_in(all: &BTreeMap<String, Entry>, id: &str) -> Option<String> {
    let mut entry = all.get(id)?;
    while let Some(parent) = entry.parent.as_deref().and_then(|parent| all.get(parent)) {
        entry = parent;
    }
    Some(entry.id.clone())
}

type Children = BTreeMap<String, Vec<String>>;

fn children(all: &BTreeMap<String, Entry>) -> Children {
    let mut children = Children::new();
    for entry in all.values() {
        if let Some(parent) = &entry.parent {
            let siblings = children.entry(parent.clone()).or_default();
            siblings.push(entry.id.clone());
        }
    }
    children
}

/// Lays the trees of `roots` out and writes the places into the wire form, whose last eight bytes
/// they are.
fn place(all: &mut BTreeMap<String, Entry>, roots: &BTreeSet<String>, children: &Children) {
    for root in roots {
        if !all.get(root).is_some_and(|entry| entry.displayed) {
            continue;
        }
        let mut layout = Layout::default();
        layout.add(root, None, all, children);
        for (id, x, y) in layout.run() {
            if let Some(entry) = all.get_mut(&id) {
                let at = entry.wire.len() - 8;
                entry.wire[at..at + 4].copy_from_slice(&x.to_be_bytes());
                entry.wire[at + 4..].copy_from_slice(&y.to_be_bytes());
            }
        }
    }
}

#[derive(Default)]
struct Node {
    id: String,
    parent: Option<usize>,
    children: Vec<usize>,
    /// Place among its siblings.
    index: usize,
    depth: usize,
    ancestor: Option<usize>,
    thread: Option<usize>,
    y: f32,
    modifier: f32,
    change: f32,
    shift: f32,
}

#[derive(Default)]
struct Layout(Vec<Node>);

impl Layout {
    /// Adds `id` below `parent`. One that is not shown gives its place to its children.
    fn add(
        &mut self,
        id: &str,
        parent: Option<usize>,
        all: &BTreeMap<String, Entry>,
        children: &Children,
    ) {
        let mut below = parent;
        if all.get(id).is_some_and(|entry| entry.displayed) {
            let at = self.0.len();
            let (index, depth) = parent.map_or((0, 0), |parent| {
                (self.0[parent].children.len(), self.0[parent].depth + 1)
            });
            if let Some(parent) = parent {
                self.0[parent].children.push(at);
            }
            self.0.push(Node {
                id: id.to_owned(),
                parent,
                index,
                depth,
                ..Node::default()
            });
            below = Some(at);
        }
        for child in children.get(id).into_iter().flatten() {
            self.add(child, below, all, children);
        }
    }

    /// Every node with its column and row.
    fn run(mut self) -> Vec<(String, f32, f32)> {
        self.first_walk(0);
        let top = self.second_walk(0, 0.0);
        (self.0.into_iter())
            .map(|node| (node.id, node.depth as f32, node.y - top.min(0.0)))
            .collect()
    }

    fn previous(&self, node: usize) -> Option<usize> {
        let parent = self.0[node].parent?;
        let index = self.0[node].index.checked_sub(1)?;
        Some(self.0[parent].children[index])
    }

    /// The next node down the upper edge of a subtree.
    fn upper(&self, node: usize) -> Option<usize> {
        let node = &self.0[node];
        node.children.first().copied().or(node.thread)
    }

    /// The next node down the lower edge of a subtree.
    fn lower(&self, node: usize) -> Option<usize> {
        let node = &self.0[node];
        node.children.last().copied().or(node.thread)
    }

    fn first_walk(&mut self, node: usize) {
        let previous = self.previous(node).map(|previous| self.0[previous].y);
        let children = self.0[node].children.clone();
        let (Some(first), Some(last)) = (children.first(), children.last()) else {
            self.0[node].y = previous.map_or(0.0, |y| y + 1.0);
            return;
        };
        let mut default = None;
        for child in &children {
            self.first_walk(*child);
            default = Some(self.apportion(*child, default.unwrap_or(*child)));
        }
        self.execute_shifts(&children);
        let middle = (self.0[*first].y + self.0[*last].y) / 2.0;
        match previous {
            Some(y) => {
                self.0[node].y = y + 1.0;
                self.0[node].modifier = self.0[node].y - middle;
            }
            None => self.0[node].y = middle,
        }
    }

    /// Settles the rows below `node`; the smallest is returned.
    fn second_walk(&mut self, node: usize, offset: f32) -> f32 {
        self.0[node].y += offset;
        let mut top = self.0[node].y;
        let offset = offset + self.0[node].modifier;
        for child in self.0[node].children.clone() {
            top = top.min(self.second_walk(child, offset));
        }
        top
    }

    fn execute_shifts(&mut self, children: &[usize]) {
        let (mut shift, mut change) = (0.0, 0.0);
        for child in children.iter().rev() {
            let child = &mut self.0[*child];
            child.y += shift;
            child.modifier += shift;
            change += child.change;
            shift += child.shift + change;
        }
    }

    /// Moves the subtree of `node` off the ones before it.
    fn apportion(&mut self, node: usize, default: usize) -> usize {
        let Some(before) = self.previous(node) else {
            return default;
        };
        let first = self.0[self.0[node].parent.expect("a sibling has a parent")].children[0];
        let (mut inner, mut outer) = (node, node);
        let (mut inner_before, mut outer_before) = (before, first);
        let mut inner_sum = self.0[inner].modifier;
        let mut outer_sum = inner_sum;
        let mut inner_before_sum = self.0[inner_before].modifier;
        let mut outer_before_sum = self.0[outer_before].modifier;
        while let (Some(low), Some(high)) = (self.lower(inner_before), self.upper(inner)) {
            inner_before = low;
            inner = high;
            outer_before = self.upper(outer_before).expect("as deep as the inner edge");
            outer = self.lower(outer).expect("as deep as the inner edge");
            self.0[outer].ancestor = Some(node);
            let shift =
                self.0[inner_before].y + inner_before_sum - (self.0[inner].y + inner_sum) + 1.0;
            if shift > 0.0 {
                let from = self.0[inner_before]
                    .ancestor
                    .filter(|a| self.0[*a].parent == self.0[node].parent)
                    .unwrap_or(default);
                self.move_subtree(from, node, shift);
                inner_sum += shift;
                outer_sum += shift;
            }
            inner_before_sum += self.0[inner_before].modifier;
            inner_sum += self.0[inner].modifier;
            outer_before_sum += self.0[outer_before].modifier;
            outer_sum += self.0[outer].modifier;
        }
        let (low, high) = (self.lower(inner_before), self.upper(inner));
        if low.is_some() && self.lower(outer).is_none() {
            self.0[outer].thread = low;
            self.0[outer].modifier += inner_before_sum - outer_sum;
            return default;
        }
        if high.is_some() && self.upper(outer_before).is_none() {
            self.0[outer_before].thread = high;
            self.0[outer_before].modifier += inner_sum - outer_before_sum;
        }
        node
    }

    fn move_subtree(&mut self, from: usize, node: usize, shift: f32) {
        let between = self.0[node].index as f32 - self.0[from].index as f32;
        if between != 0.0 {
            self.0[node].change -= shift / between;
            self.0[from].change += shift / between;
        }
        let node = &mut self.0[node];
        node.shift += shift;
        node.y += shift;
        node.modifier += shift;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrite_datapack::Source;

    fn files() -> Vec<File> {
        super::super::packs::vanilla_data().entries("advancement")
    }

    const BANNERS: [&str; 2] = [
        "minecraft:adventure/hero_of_the_village",
        "minecraft:adventure/voluntary_exile",
    ];

    #[test]
    fn every_vanilla_advancement_encodes_to_the_bytes_the_server_wrote() {
        let vanilla = super::super::advancement_packets::vanilla();
        let files = files();
        if vanilla.is_empty() || files.is_empty() {
            return;
        }
        let shown: Vec<File> = (files.into_iter())
            .filter(|(id, _)| vanilla.contains_key(id))
            .collect();
        let changed = shown.iter().map(|(id, _)| id.as_str()).collect();
        let (mut ours, failures) = build(&shown, vanilla, &changed);
        assert_eq!(failures, Vec::<String>::new());
        assert_eq!(ours.len(), vanilla.len());
        let row = |wire: &[u8]| f32::from_be_bytes(wire[wire.len() - 4..].try_into().unwrap());
        // Vanilla walks the children of an advancement in no fixed order. In the order that this
        // extraction happened to use, every advancement must come out on the same row.
        let mut order = children(&ours);
        for siblings in order.values_mut() {
            siblings.sort_by(|a, b| row(&vanilla[a].wire).total_cmp(&row(&vanilla[b].wire)));
        }
        let roots = (ours.values().filter(|entry| entry.parent.is_none()))
            .map(|entry| entry.id.clone())
            .collect();
        place(&mut ours, &roots, &order);
        for (id, entry) in vanilla.iter() {
            let own = &ours[id];
            let end = entry.wire.len() - 4;
            // Before the position comes `sends_telemetry_event`. Every vanilla file sets it, but
            // extractions made before the extractor read it hold false.
            let telemetry = end - 5;
            // The ominous banner's components come in another order and its patterns are written out
            // instead of by registry number, which clients read as the same banner.
            if BANNERS.contains(&id.as_str()) {
                let icon = own.wire.escape_ascii().to_string();
                assert!(icon.contains("minecraft:half_horizontal"), "{id}");
            } else {
                assert_eq!(own.wire[..telemetry], entry.wire[..telemetry], "{id}");
            }
            let position = own.wire.len() - 8;
            assert_eq!(own.wire[position - 1], 1, "{id}");
            assert_eq!(
                own.wire[position..position + 4],
                entry.wire[end - 4..end],
                "{id}"
            );
            assert_eq!(own.requirements, entry.requirements, "{id}");
            assert_eq!(
                (own.hidden, own.announce, &own.frame, &own.parent),
                (entry.hidden, entry.announce, &entry.frame, &entry.parent),
                "{id}"
            );
            assert_eq!(row(&own.wire), row(&entry.wire), "{id}");
        }
    }

    fn file(id: &str, parent: Option<&str>) -> File {
        let mut file = serde_json::json!({
            "criteria": {"a": {"trigger": "minecraft:impossible"}},
            "display": {"title": id, "description": "", "icon": {"id": "minecraft:stick"}},
        });
        if let Some(parent) = parent {
            file["parent"] = parent.into();
        }
        (id.to_owned(), std::sync::Arc::new(file))
    }

    #[test]
    fn a_tree_is_laid_out_and_orphans_are_told() {
        let files = [
            file("t:a", None),
            file("t:b", Some("t:a")),
            file("t:c", Some("t:a")),
            file("t:d", Some("t:c")),
            file("t:e", Some("t:c")),
            file("t:lost", Some("t:none")),
            file("t:self", Some("t:self")),
        ];
        let changed = files.iter().map(|(id, _)| id.as_str()).collect();
        let (all, failures) = build(&files, &BTreeMap::new(), &changed);
        assert_eq!(
            failures,
            [
                "advancement t:lost: no parent t:none",
                "advancement t:self: it is its own ancestor"
            ]
        );
        let at = |id: &str| {
            let wire = &all[id].wire;
            let at = wire.len() - 8;
            let read = |at: usize| f32::from_be_bytes(wire[at..at + 4].try_into().unwrap());
            (read(at), read(at + 4))
        };
        assert_eq!(at("t:b"), (1.0, 0.0));
        assert_eq!(at("t:c"), (1.0, 1.0));
        assert_eq!(at("t:a"), (0.0, 0.5));
        assert_eq!((at("t:d").0, at("t:e").0), (2.0, 2.0));
        assert_eq!(at("t:e").1 - at("t:d").1, 1.0);
        assert_eq!((at("t:e").1 + at("t:d").1) / 2.0, 1.0);
    }
}
