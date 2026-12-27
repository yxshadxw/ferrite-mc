//! Components that only the server can fill in (`ComponentUtils.resolve`): `selector`, `score` and
//! `nbt` become text before a client gets them. Also the text of chat messages, whose selectors
//! become names (`MessageArgument`).

use super::commands::{GameState, Source};
use super::commands_exec::{EntityView, resolve_optional};
use super::names;
use super::nbt_path::{NbtPath, elements};
use ferrite_command::arguments::EntityTarget;
use ferrite_command::arguments::entity::{parse_selector, parse_target};
use ferrite_command::{CommandError, StringReader};
use ferrite_nbt::{Compound, List, Tag, snbt};
use ferrite_protocol::packets::play::NumberFormat;
use ferrite_protocol::types::PlainText;

/// `ResolutionContext.DEFAULT_DEPTH_LIMIT`.
const MAX_DEPTH: usize = 100;
/// The keys that say what a component shows; the rest is its style and its siblings.
const CONTENTS: [&str; 17] = [
    "type",
    "text",
    "translate",
    "fallback",
    "with",
    "selector",
    "separator",
    "score",
    "nbt",
    "interpret",
    "plain",
    "source",
    "block",
    "entity",
    "storage",
    "keybind",
    "object",
];

pub(super) fn text(text: &str) -> Compound {
    [("text".to_owned(), Tag::String(text.into()))]
        .into_iter()
        .collect()
}

/// A component as a compound: plain text and lists are short forms of one.
fn expanded(tag: &Tag) -> Compound {
    match tag {
        Tag::Compound(whole) => whole.clone(),
        Tag::List(list) => {
            let mut parts = elements(list).into_iter();
            let mut whole = parts.next().map_or_else(|| text(""), |tag| expanded(&tag));
            append(&mut whole, parts.map(|part| expanded(&part)));
            whole
        }
        Tag::String(plain) => text(plain),
        other => text(&snbt::format(other)),
    }
}

/// The compound a `PlainText` argument stands for.
pub(super) fn of_argument(argument: &str) -> Compound {
    match PlainText(argument.to_owned()).source() {
        Some(source) => snbt::parse(source).map_or_else(|_| text(source), |tag| expanded(&tag)),
        None => text(argument),
    }
}

/// The `PlainText` argument of a compound.
pub(super) fn argument(component: Compound) -> String {
    match (component.len(), component.get("text")) {
        (1, Some(Tag::String(plain))) => plain.clone(),
        _ => PlainText::rich(&snbt::format(&Tag::Compound(component))).0,
    }
}

fn append(whole: &mut Compound, parts: impl IntoIterator<Item = Compound>) {
    let mut all: Vec<Compound> = match whole.get("extra") {
        Some(Tag::List(list)) => elements(list).iter().map(expanded).collect(),
        _ => Vec::new(),
    };
    all.extend(parts);
    if !all.is_empty() {
        whole.insert("extra".into(), Tag::List(List::Compound(all)));
    }
}

/// Whether the server has anything to fill in.
fn needs_server(tag: &Tag) -> bool {
    match tag {
        Tag::Compound(fields) => {
            ["selector", "score", "nbt"]
                .iter()
                .any(|key| fields.contains_key(*key))
                || fields.values().any(needs_server)
        }
        Tag::List(list) => elements(list).iter().any(needs_server),
        _ => false,
    }
}

/// The source of a component argument with everything filled in for `source`. `*` as a score
/// holder is `reader`, the player it is shown to.
pub(super) fn resolve(
    source: &Source,
    raw: &str,
    reader: Option<&str>,
) -> Result<String, CommandError> {
    let Some(tag) = snbt::parse(raw.trim()).ok().filter(needs_server) else {
        return Ok(raw.to_owned());
    };
    let resolver = Resolver { source, reader };
    let whole = resolver.component(&expanded(&tag), 0)?;
    Ok(snbt::format(&Tag::Compound(whole)))
}

/// Whether [`resolve`] gives every reader their own text.
pub(super) fn differs_by_reader(raw: &str) -> bool {
    raw.contains('*') && raw.contains("score")
}

struct Resolver<'a> {
    source: &'a Source,
    reader: Option<&'a str>,
}

impl Resolver<'_> {
    fn component(&self, component: &Compound, depth: usize) -> Result<Compound, CommandError> {
        if depth > MAX_DEPTH {
            return Ok(text("..."));
        }
        let mut whole = self.contents(component, depth + 1)?;
        if let Some(Tag::List(list)) = component.get("extra") {
            let parts = elements(list)
                .iter()
                .map(|part| self.component(&expanded(part), depth + 1))
                .collect::<Result<Vec<_>, _>>()?;
            append(&mut whole, parts);
        }
        for (key, value) in component {
            if key == "extra" || CONTENTS.contains(&key.as_str()) {
                continue;
            }
            let value = match value {
                Tag::Compound(hover) if key == "hover_event" => {
                    let mut hover = hover.clone();
                    if hover.get("action") == Some(&Tag::String("show_text".into()))
                        && let Some(shown) = hover.get("value")
                    {
                        let shown = self.component(&expanded(shown), depth + 1)?;
                        hover.insert("value".into(), Tag::Compound(shown));
                    }
                    Tag::Compound(hover)
                }
                other => other.clone(),
            };
            whole.insert(key.clone(), value);
        }
        Ok(whole)
    }

    fn contents(&self, component: &Compound, depth: usize) -> Result<Compound, CommandError> {
        if let Some(Tag::String(selector)) = component.get("selector") {
            return self.selector(selector, component.get("separator"), depth);
        }
        if let Some(Tag::Compound(score)) = component.get("score") {
            return self.score(score);
        }
        if let Some(Tag::String(path)) = component.get("nbt") {
            return self.nbt(path, component, depth);
        }
        let mut kept: Compound = component
            .iter()
            .filter(|(key, _)| CONTENTS.contains(&key.as_str()))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        if let Some(Tag::List(args)) = component.get("with") {
            let args = elements(args)
                .iter()
                .map(|arg| match arg {
                    // Numbers stay numbers.
                    Tag::String(_) | Tag::Compound(_) | Tag::List(_) => {
                        self.component(&expanded(arg), depth)
                    }
                    number => Ok(text(
                        snbt::format(number).trim_end_matches(char::is_alphabetic),
                    )),
                })
                .collect::<Result<Vec<_>, _>>()?;
            kept.insert("with".into(), Tag::List(List::Compound(args)));
        }
        Ok(kept)
    }

    /// The entities a selector, name or UUID in a component means.
    fn entities(&self, raw: &str) -> Result<Vec<EntityView>, CommandError> {
        let Ok(target) = parse_target(&mut StringReader::new(raw)) else {
            return Ok(Vec::new());
        };
        self.found(&target)
    }

    fn found(&self, target: &EntityTarget) -> Result<Vec<EntityView>, CommandError> {
        let state = self.source.state.lock().unwrap_or_else(|e| e.into_inner());
        resolve_optional(&state, target, self.source.uuid, self.source.origin)
    }

    fn selector(
        &self,
        raw: &str,
        separator: Option<&Tag>,
        depth: usize,
    ) -> Result<Compound, CommandError> {
        let separator = match separator {
            Some(separator) => self.component(&expanded(separator), depth)?,
            None => {
                let mut comma = text(", ");
                comma.insert("color".into(), Tag::String("gray".into()));
                comma
            }
        };
        Ok(self.listed(&self.entities(raw)?, &separator))
    }

    /// `ComponentUtils.formatList` of display names.
    fn listed(&self, entities: &[EntityView], separator: &Compound) -> Compound {
        let name = |entity| of_argument(&names::shown(self.source, entity));
        if let [only] = entities {
            return name(only);
        }
        let mut whole = text("");
        let mut parts = Vec::new();
        for (index, entity) in entities.iter().enumerate() {
            if index > 0 {
                parts.push(separator.clone());
            }
            parts.push(name(entity));
        }
        append(&mut whole, parts);
        whole
    }

    fn score(&self, score: &Compound) -> Result<Compound, CommandError> {
        let (Some(Tag::String(raw)), Some(Tag::String(objective))) =
            (score.get("name"), score.get("objective"))
        else {
            return Ok(text(""));
        };
        let holder = match self.entities(raw)?.as_slice() {
            [] => match (raw.as_str(), self.reader) {
                ("*", Some(reader)) => reader.to_owned(),
                _ => raw.clone(),
            },
            [only] if only.player => only.name.clone(),
            [only] => only.uuid.to_string(),
            _ => {
                return Err(super::commands::failure("argument.entity.toomany", vec![]));
            }
        };
        let state = self.source.state.lock().unwrap_or_else(|e| e.into_inner());
        Ok(shown_score(&state, holder, objective).unwrap_or_else(|| text("")))
    }

    fn nbt(
        &self,
        path: &str,
        component: &Compound,
        depth: usize,
    ) -> Result<Compound, CommandError> {
        let is_on = |key| matches!(component.get(key), Some(Tag::Byte(on)) if *on != 0);
        let Ok(path) = NbtPath::parse(path) else {
            return Ok(text(""));
        };
        let found = self
            .data(component)?
            .iter()
            .flat_map(|data| path.get_all(data).unwrap_or_default())
            .collect::<Vec<_>>();
        let separator = match component.get("separator") {
            Some(separator) => self.component(&expanded(separator), depth)?,
            None => text(", "),
        };
        let mut whole: Option<Compound> = None;
        for tag in &found {
            let part = if is_on("interpret") {
                match tag {
                    Tag::String(_) | Tag::Compound(_) | Tag::List(_) => {
                        self.component(&expanded(tag), depth)?
                    }
                    _ => continue,
                }
            } else {
                let (plain, colored) = super::nbt_text::pretty(tag);
                if is_on("plain") {
                    text(&plain)
                } else {
                    of_argument(&colored)
                }
            };
            match &mut whole {
                Some(whole) => append(whole, [separator.clone(), part]),
                None => whole = Some(part),
            }
        }
        Ok(whole.unwrap_or_else(|| text("")))
    }

    /// `DataSource.getData`.
    fn data(&self, component: &Compound) -> Result<Vec<Tag>, CommandError> {
        let field = |key| match component.get(key) {
            Some(Tag::String(raw)) => Some(raw.as_str()),
            _ => None,
        };
        if let Some(raw) = field("entity") {
            return Ok(self
                .entities(raw)?
                .iter()
                .filter_map(|entity| super::commands_data::entity_data(self.source, entity.uuid))
                .collect());
        }
        if let Some(raw) = field("block") {
            let mut reader = StringReader::new(raw);
            let Ok(at) = ferrite_command::arguments::coords::parse_block_pos(&mut reader) else {
                return Ok(Vec::new());
            };
            let [x, y, z] = self.source.locate(&at).map(|v| v.floor() as i32);
            let entity = (self.source.block_world())
                .and_then(|world| world.block_entity(x, y, z))
                .map(|entity| Tag::Compound(entity.data));
            return Ok(entity.into_iter().collect());
        }
        let Some(raw) = field("storage") else {
            return Ok(Vec::new());
        };
        let state = self.source.state.lock().unwrap_or_else(|e| e.into_inner());
        let id = super::commands_data::namespaced(raw);
        Ok(vec![
            state
                .storage
                .get(&id)
                .cloned()
                .unwrap_or_else(|| Tag::Compound(Compound::new())),
        ])
    }
}

/// `ReadOnlyScoreInfo.formatValue`.
fn shown_score(state: &GameState, holder: String, objective: &str) -> Option<Compound> {
    let key = (holder, objective.to_owned());
    let value = state.scores.get(&key)?.to_string();
    let format = (state.more.score_number_format.get(&key))
        .or_else(|| state.more.objective_number_format.get(objective));
    Some(match format {
        Some(NumberFormat::Blank) => text(""),
        Some(NumberFormat::Fixed(fixed)) => of_argument(&fixed.0),
        _ => text(&value),
    })
}

/// A chat message with the selectors in it as names, for those who may use selectors.
pub(super) fn message(source: &Source, raw: &str) -> Result<String, CommandError> {
    if source.permission < super::commands::SELECTOR_PERMISSION || !raw.contains('@') {
        return Ok(raw.to_owned());
    }
    let resolver = Resolver {
        source,
        reader: None,
    };
    let mut reader = StringReader::new(raw);
    let mut parts: Vec<Compound> = Vec::new();
    let mut plain = String::new();
    let mut found_any = false;
    while let Some(next) = reader.peek() {
        if next == '@' {
            let start = reader.clone();
            match parse_selector(&mut reader) {
                Ok(target) => {
                    let mut comma = text(", ");
                    comma.insert("color".into(), Tag::String("gray".into()));
                    parts.push(text(&std::mem::take(&mut plain)));
                    parts.push(resolver.listed(&resolver.found(&target)?, &comma));
                    found_any = true;
                    continue;
                }
                // `@` on its own and `@x` are only text.
                Err(error)
                    if error.translation_key().ends_with("selector.missing")
                        || error.translation_key().ends_with("selector.unknown") =>
                {
                    reader = start;
                }
                Err(error) => return Err(CommandError::Syntax(error)),
            }
        }
        plain.push(next);
        reader.skip();
    }
    if !found_any {
        return Ok(raw.to_owned());
    }
    if !plain.is_empty() {
        parts.push(text(&plain));
    }
    let mut whole = parts.remove(0);
    append(&mut whole, parts);
    Ok(argument(whole))
}

#[cfg(test)]
mod tests {
    use super::super::commands::dispatcher;
    use super::super::commands_extras::PlayerPacket;
    use super::*;
    use crate::game::commands::Action;
    use std::sync::{Arc, Mutex};
    use uuid::Uuid;

    fn state() -> Arc<Mutex<GameState>> {
        let mut state = GameState::default();
        for (id, name) in [(1, "Ann"), (2, "Ben")] {
            state.join(Uuid::from_u128(id), name.into(), 0, 20);
        }
        state.scores.insert(("Ann".into(), "kills".into()), 7);
        state.scores.insert(("Ben".into(), "kills".into()), 9);
        let data = snbt::parse("{names:[\"x\",\"y\"],shown:{text:\"bold\",bold:true}}").unwrap();
        state.storage.insert("a:b".into(), data);
        Arc::new(Mutex::new(state))
    }

    fn sent(input: &str) -> Vec<(usize, String)> {
        let (actions, mut received) = tokio::sync::mpsc::unbounded_channel();
        let mut source = crate::game::commands::tests::source(2);
        source.actions = actions;
        source.state = state();
        dispatcher().execute(input, source).unwrap();
        std::iter::from_fn(|| received.try_recv().ok())
            .map(|action| match action {
                Action::Packets {
                    targets,
                    packet: PlayerPacket::Tellraw(chat),
                } => (targets.len(), names::plain(&chat.content.0)),
                Action::Broadcast(line) => (0, line.text),
                other => panic!("{other:?}"),
            })
            .collect()
    }

    #[test]
    fn the_server_fills_in_selectors_scores_and_data() {
        for (component, shown) in [
            (r#"{selector:"@a"}"#, "Ann, Ben"),
            (r#"{selector:"@a",separator:"/"}"#, "Ann/Ben"),
            (r#"{selector:"Nobody"}"#, ""),
            (
                r#"["a ",{score:{name:"Ann",objective:"kills"}},"!"]"#,
                "a 7!",
            ),
            (r#"{score:{name:"Ann",objective:"none"}}"#, ""),
            (r#"{storage:"a:b",nbt:"names[]"}"#, r#""x", "y""#),
            (r#"{storage:"a:b",nbt:"shown",interpret:true}"#, "bold"),
            (r#"{text:"hi ",extra:[{selector:"Ann"}]}"#, "hi Ann"),
        ] {
            let lines = sent(&format!("tellraw @a {component}"));
            assert_eq!(lines, [(2, shown.to_owned())], "{component}");
        }
    }

    #[test]
    fn a_star_score_is_the_readers_own() {
        let lines = sent(r#"tellraw @a {score:{name:"*",objective:"kills"}}"#);
        assert_eq!(lines, [(1, "7".to_owned()), (1, "9".to_owned())]);
    }

    #[test]
    fn selectors_in_chat_become_names() {
        for (input, shown) in [
            ("say hello @a", "[Server] hello Ann, Ben"),
            ("say @a[name=Ann] and @", "[Server] Ann and @"),
            ("say mail me@x.org", "[Server] mail me@x.org"),
        ] {
            assert_eq!(sent(input), [(0, shown.to_owned())]);
        }
    }
}
