//! How players and entities are called in command answers (`Entity.getDisplayName`): the name in
//! the colours of its team, with what clicking and pointing at it does.
//!
//! Such a name is a `PlainText::rich` component source, which `Feedback` nests into its
//! translation for clients and reads as plain text for the console.

use super::commands::{BossBarState, GameState, PlayerEntry, Source, TeamState};
use super::commands_exec::EntityView;
use super::entity_index::{Called, CommandEntity, EntityIndex};
use ferrite_nbt::{Compound, List, Tag};
use ferrite_protocol::types::PlainText;
use uuid::Uuid;

fn compound(fields: impl IntoIterator<Item = (&'static str, Tag)>) -> Compound {
    fields
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect()
}

fn text(text: &str) -> Compound {
    compound([("text", Tag::String(text.into()))])
}

fn translated(key: String) -> Compound {
    compound([("translate", Tag::String(key.into()))])
}

/// A name or prefix as commands keep it (`commands_extras::kept_component`).
fn kept(source: &str) -> Compound {
    match ferrite_nbt::snbt::parse(source) {
        Ok(Tag::Compound(part)) if source.starts_with('{') => part,
        Ok(Tag::List(parts)) if source.starts_with('[') => {
            let mut whole = text("");
            whole.insert("extra".into(), Tag::List(parts));
            whole
        }
        _ => text(source),
    }
}

/// `PlayerTeam.formatNameForTeam`, then what `Entity.getDisplayName` adds.
fn dressed(name: Compound, team: Option<&TeamState>, extras: [(&'static str, Tag); 3]) -> String {
    let mut whole = match team {
        None => name,
        Some(team) => {
            let parts = vec![kept(&team.prefix), name, kept(&team.suffix)];
            let mut whole = text("");
            whole.insert("extra".into(), Tag::List(List::Compound(parts)));
            if let Some(color) = super::commands_meta::color_name(team.color) {
                whole.insert("color".into(), Tag::String(color.into()));
            }
            whole
        }
    };
    for (key, value) in extras {
        if !matches!(&value, Tag::Compound(none) if none.is_empty()) {
            whole.insert(key.into(), value);
        }
    }
    PlainText::rich(&ferrite_nbt::snbt::format(&Tag::Compound(whole))).0
}

fn hover(kind: &str, uuid: Uuid, name: &Compound) -> Tag {
    let bits = uuid.as_u128();
    let id = [96, 64, 32, 0].map(|shift| (bits >> shift) as u32 as i32);
    Tag::Compound(compound([
        ("action", Tag::String("show_entity".into())),
        ("id", Tag::String(kind.into())),
        ("uuid", Tag::IntArray(id.to_vec())),
        ("name", Tag::Compound(name.clone())),
    ]))
}

pub(super) fn player_named(
    state: &GameState,
    uuid: Uuid,
    name: &str,
    team: Option<&str>,
) -> String {
    let click = compound([
        ("action", Tag::String("suggest_command".into())),
        ("command", Tag::String(format!("/tell {name} ").into())),
    ]);
    let name = text(name);
    let hover = hover("minecraft:player", uuid, &name);
    let insertion = name.get("text").cloned().unwrap_or(Tag::Byte(0));
    dressed(
        name,
        team.and_then(|team| state.teams.get(team)),
        [
            ("click_event", Tag::Compound(click)),
            ("hover_event", hover),
            ("insertion", insertion),
        ],
    )
}

pub(super) fn player(state: &GameState, player: &PlayerEntry) -> String {
    player_named(state, player.uuid, &player.name, player.team.as_deref())
}

pub(super) fn entity(state: &GameState, entity: &CommandEntity) -> String {
    let kind = entity.type_name();
    let path = kind.strip_prefix("minecraft:").unwrap_or(kind);
    let name = match (&entity.custom_name, entity.called) {
        (Some(name), _) => kept(name),
        (None, Called::Type) => translated(format!("entity.minecraft.{path}")),
        (None, Called::Job(job)) => translated(format!("entity.minecraft.{path}.{job}")),
        _ => text(&entity.display_name()),
    };
    let holder = entity.uuid.to_string();
    let team = state.teams.values().find(|t| t.members.contains(&holder));
    let hover = hover(kind, entity.uuid, &name);
    let nothing = Tag::Compound(Compound::new());
    dressed(
        name,
        team,
        [
            ("click_event", nothing),
            ("hover_event", hover),
            ("insertion", Tag::String(holder.into())),
        ],
    )
}

/// The name of a player or entity a command reached.
pub(super) fn shown(source: &Source, entity: &EntityView) -> String {
    by_uuid(source, entity.uuid).unwrap_or_else(|| entity.name.clone())
}

/// The name of the online player or loaded entity with this UUID.
pub(super) fn by_uuid(source: &Source, uuid: Uuid) -> Option<String> {
    let state = source.state.lock().unwrap_or_else(|e| e.into_inner());
    let entities = state.entities.lock().unwrap_or_else(|e| e.into_inner());
    of(&state, &entities, uuid)
}

/// The names of `players`, in order.
pub(super) fn players(source: &Source, players: &[Uuid]) -> Vec<String> {
    let name = |uuid: &Uuid| by_uuid(source, *uuid).unwrap_or_else(|| uuid.to_string());
    players.iter().map(name).collect()
}

/// `ScoreHolder.getFeedbackDisplayName`: online players and loaded entities by their display
/// name, everything else as it is written.
pub(super) fn holder(state: &GameState, entities: &EntityIndex, holder: &str) -> String {
    if let Some(found) = state.players.iter().find(|p| p.name == holder) {
        return player(state, found);
    }
    Uuid::parse_str(holder)
        .ok()
        .and_then(|uuid| Some(entity(state, entities.get(uuid)?)))
        .unwrap_or_else(|| holder.to_owned())
}

/// The name of a player or loaded entity.
pub(super) fn of(state: &GameState, entities: &EntityIndex, uuid: Uuid) -> Option<String> {
    if let Some(found) = state.players.iter().find(|p| p.uuid == uuid) {
        return Some(player(state, found));
    }
    Some(entity(state, entities.get(uuid)?))
}

/// `ComponentUtils.formatList` of arguments.
pub(super) fn list(names: Vec<String>) -> String {
    let [first, rest @ ..] = &names[..] else {
        return String::new();
    };
    if rest.is_empty() {
        return first.clone();
    }
    if !names.iter().any(|name| name.starts_with('\0')) {
        return names.join(", ");
    }
    let mut comma = text(", ");
    comma.insert("color".into(), Tag::String("gray".into()));
    let mut parts = vec![super::text_components::of_argument(first)];
    for name in rest {
        parts.push(comma.clone());
        parts.push(super::text_components::of_argument(name));
    }
    let mut whole = text("");
    whole.insert("extra".into(), Tag::List(List::Compound(parts)));
    super::text_components::argument(whole)
}

/// `ComponentUtils.wrapInSquareBrackets`.
pub(super) fn bracketed(inner: Compound) -> Compound {
    let mut whole = translated("chat.square_brackets".to_owned());
    whole.insert("with".into(), Tag::List(List::Compound(vec![inner])));
    whole
}

fn hint(shown: &str) -> Tag {
    Tag::Compound(compound([
        ("action", Tag::String("show_text".into())),
        ("value", Tag::String(shown.into())),
    ]))
}

/// `Objective.getFormattedDisplayName`.
pub(super) fn objective(id: &str, display_name: &str) -> String {
    let mut name = kept(display_name);
    name.insert("hover_event".into(), hint(id));
    super::text_components::argument(bracketed(name))
}

/// `PlayerTeam.getFormattedDisplayName`.
pub(super) fn team(id: &str, team: &TeamState) -> String {
    let mut name = kept(&team.display_name);
    name.insert("insertion".into(), Tag::String(id.into()));
    name.insert("hover_event".into(), hint(id));
    let mut whole = bracketed(name);
    if let Some(color) = super::commands_meta::color_name(team.color) {
        whole.insert("color".into(), Tag::String(color.into()));
    }
    super::text_components::argument(whole)
}

/// `CustomBossEvent.getDisplayName`.
pub(super) fn bossbar(id: &str, bar: &BossBarState) -> String {
    let color = match bar.color {
        0 => "red",
        1 => "blue",
        2 => "dark_red",
        3 => "green",
        4 => "yellow",
        5 => "dark_blue",
        _ => "white",
    };
    let mut whole = bracketed(kept(&bar.name));
    whole.insert("color".into(), Tag::String(color.into()));
    whole.insert("hover_event".into(), hint(id));
    whole.insert("insertion".into(), Tag::String(id.into()));
    super::text_components::argument(whole)
}

/// `Advancement.name` as an argument.
pub(super) fn advancement(id: &str) -> String {
    super::advancement_packets::name_component(id).map_or_else(|| id.to_owned(), |name| name.0)
}

/// The display name of a player by the team its name is in, for those who know nothing else.
pub(super) fn online(state: &GameState, uuid: Uuid, name: &str) -> String {
    let team = (state.teams.iter()).find(|(_, team)| team.members.contains(name));
    player_named(state, uuid, name, team.map(|(id, _)| id.as_str()))
}

/// A line with the players it names shown by their display names, as death messages and
/// advancement announcements have them.
pub(super) fn in_line(state: &GameState, line: PlainText) -> PlainText {
    line.map_args(|arg| {
        let found = state.players.iter().find(|player| player.name == arg);
        found.map(|found| player(state, found))
    })
}

/// What an argument of an answer reads as.
pub(super) fn plain(argument: &str) -> String {
    let text = PlainText(argument.to_owned());
    match text.source() {
        Some(source) => super::commands_extras::component_text(source),
        None => text.english().unwrap_or(argument).to_owned(),
    }
}
