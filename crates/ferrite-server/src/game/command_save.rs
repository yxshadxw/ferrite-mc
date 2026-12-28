//! The world state that commands create: scoreboard, teams, boss bars, command storage,
//! scheduled functions, player tags, attribute changes, `/random` sequences, stopwatches and
//! the world border. It is kept in
//! `data/ferrite/command_state.dat` and sent to every player who joins.

use ferrite_worldgen::random::XoroshiroRandom;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use ferrite_nbt::{Compound, List, Tag, binary};
use ferrite_net::game::{Outbound, packet};
use ferrite_protocol::{Decode, Encode, VarInt, packets::play::*};
use uuid::Uuid;

use super::Dimension;
use super::attributes::{Operation, Stored};
use super::commands::{BossBarState, GameState, Objective, TeamState};

const FILE: &str = "data/ferrite/command_state.dat";

fn path(world: &Path) -> PathBuf {
    world.join(FILE)
}

fn string(value: &str) -> Tag {
    Tag::String(value.to_owned())
}

fn strings<'a>(values: impl IntoIterator<Item = &'a String>) -> Tag {
    Tag::List(List::String(values.into_iter().cloned().collect()))
}

fn uuids<'a>(values: impl IntoIterator<Item = &'a Uuid>) -> Tag {
    Tag::List(List::String(
        values.into_iter().map(Uuid::to_string).collect(),
    ))
}

fn compounds(values: Vec<Compound>) -> Tag {
    Tag::List(List::Compound(values))
}

fn format_tag(format: &NumberFormat) -> Tag {
    let mut bytes = Vec::new();
    format.encode(&mut bytes);
    Tag::ByteArray(bytes.into_iter().map(|b| b as i8).collect())
}

fn text<'a>(c: &'a Compound, key: &str) -> Option<&'a str> {
    match c.get(key) {
        Some(Tag::String(value)) => Some(value),
        _ => None,
    }
}

fn int(c: &Compound, key: &str) -> Option<i32> {
    match c.get(key) {
        Some(Tag::Int(value)) => Some(*value),
        _ => None,
    }
}

fn double(c: &Compound, key: &str) -> Option<f64> {
    match c.get(key) {
        Some(Tag::Double(value)) => Some(*value),
        _ => None,
    }
}

fn float(c: &Compound, key: &str) -> Option<f32> {
    match c.get(key) {
        Some(Tag::Float(value)) => Some(*value),
        _ => None,
    }
}

fn flag(c: &Compound, key: &str) -> bool {
    matches!(c.get(key), Some(Tag::Byte(value)) if *value != 0)
}

fn entries<'a>(c: &'a Compound, key: &str) -> &'a [Compound] {
    match c.get(key) {
        Some(Tag::List(List::Compound(values))) => values,
        _ => &[],
    }
}

fn names(c: &Compound, key: &str) -> BTreeSet<String> {
    match c.get(key) {
        Some(Tag::List(List::String(values))) => values.iter().cloned().collect(),
        _ => BTreeSet::new(),
    }
}

fn ids(c: &Compound, key: &str) -> BTreeSet<Uuid> {
    names(c, key)
        .iter()
        .filter_map(|id| Uuid::parse_str(id).ok())
        .collect()
}

fn number_format(c: &Compound, key: &str) -> Option<NumberFormat> {
    let Some(Tag::ByteArray(bytes)) = c.get(key) else {
        return None;
    };
    let bytes: Vec<u8> = bytes.iter().map(|b| *b as u8).collect();
    NumberFormat::decode(&mut bytes.as_slice()).ok()
}

pub(super) fn to_nbt(state: &GameState) -> Compound {
    let mut root = Compound::new();

    let objectives = state.objectives.iter().map(|(name, objective)| {
        let mut c = Compound::new();
        c.insert("name".into(), string(name));
        c.insert("criteria".into(), string(&objective.criteria));
        c.insert("display".into(), string(&objective.display_name));
        c.insert("render".into(), Tag::Int(objective.render_type));
        let auto = state.more.objective_auto_update.contains(name);
        c.insert("auto_update".into(), Tag::Byte(auto.into()));
        if let Some(format) = state.more.objective_number_format.get(name) {
            c.insert("format".into(), format_tag(format));
        }
        c
    });
    root.insert("objectives".into(), compounds(objectives.collect()));

    let scores = state.scores.iter().map(|(key, value)| {
        let mut c = Compound::new();
        c.insert("holder".into(), string(&key.0));
        c.insert("objective".into(), string(&key.1));
        c.insert("value".into(), Tag::Int(*value));
        if let Some(name) = state.more.score_display_name.get(key) {
            c.insert("display".into(), string(name));
        }
        if let Some(format) = state.more.score_number_format.get(key) {
            c.insert("format".into(), format_tag(format));
        }
        c
    });
    root.insert("scores".into(), compounds(scores.collect()));

    let enabled = state.trigger_enabled.iter().map(|(holder, objective)| {
        let mut c = Compound::new();
        c.insert("holder".into(), string(holder));
        c.insert("objective".into(), string(objective));
        c
    });
    root.insert("triggers".into(), compounds(enabled.collect()));

    let displays = state.displays.iter().map(|(slot, objective)| {
        let mut c = Compound::new();
        c.insert("slot".into(), Tag::Int(*slot));
        c.insert("objective".into(), string(objective));
        c
    });
    root.insert("displays".into(), compounds(displays.collect()));

    let teams = state.teams.iter().map(|(name, team)| {
        let mut c = Compound::new();
        c.insert("name".into(), string(name));
        c.insert("display".into(), string(&team.display_name));
        c.insert("color".into(), Tag::Int(team.color));
        c.insert("prefix".into(), string(&team.prefix));
        c.insert("suffix".into(), string(&team.suffix));
        c.insert("friendly_fire".into(), Tag::Byte(team.friendly_fire.into()));
        c.insert(
            "see_invisibles".into(),
            Tag::Byte(team.see_friendly_invisibles.into()),
        );
        c.insert("nametag".into(), string(&team.nametag_visibility));
        c.insert("collision".into(), string(&team.collision_rule));
        c.insert("death".into(), string(&team.death_message_visibility));
        c.insert("members".into(), strings(&team.members));
        c
    });
    root.insert("teams".into(), compounds(teams.collect()));

    let bossbars = state.bossbars.iter().map(|(id, bar)| {
        let mut c = Compound::new();
        c.insert("id".into(), string(id));
        c.insert("uuid".into(), string(&bar.uuid.to_string()));
        c.insert("name".into(), string(&bar.name));
        c.insert("value".into(), Tag::Int(bar.value));
        c.insert("max".into(), Tag::Int(bar.max));
        c.insert("color".into(), Tag::Int(bar.color));
        c.insert("overlay".into(), Tag::Int(bar.overlay));
        c.insert("visible".into(), Tag::Byte(bar.visible.into()));
        c.insert("players".into(), uuids(&bar.players));
        c
    });
    root.insert("bossbars".into(), compounds(bossbars.collect()));

    let storage: Compound = state
        .storage
        .iter()
        .map(|(id, value)| (id.clone(), value.clone()))
        .collect();
    root.insert("storage".into(), Tag::Compound(storage));

    let schedules = state.schedules.iter().flat_map(|(id, times)| {
        times.iter().map(|time| {
            let mut c = Compound::new();
            c.insert("id".into(), string(id));
            c.insert("time".into(), Tag::Long(*time));
            c
        })
    });
    root.insert("schedules".into(), compounds(schedules.collect()));

    // Online players carry their tags; the rest are stashed since they left.
    let mut tags: BTreeMap<Uuid, &BTreeSet<String>> = state
        .more
        .player_tags
        .iter()
        .map(|(uuid, tags)| (*uuid, tags))
        .collect();
    for player in &state.players {
        tags.insert(player.uuid, &player.tags);
    }
    let tags = tags
        .into_iter()
        .filter(|(_, tags)| !tags.is_empty())
        .map(|(uuid, tags)| {
            let mut c = Compound::new();
            c.insert("uuid".into(), string(&uuid.to_string()));
            c.insert("tags".into(), strings(tags));
            c
        });
    root.insert("player_tags".into(), compounds(tags.collect()));

    let longs = |values: Vec<(&String, i64)>| {
        let entries = values.into_iter().map(|(id, v)| (id.clone(), Tag::Long(v)));
        Tag::Compound(entries.collect())
    };
    let sequences = state.more.sequences.iter().map(|(id, random)| {
        let (lo, hi) = random.state();
        (id.clone(), Tag::LongArray(vec![lo as i64, hi as i64]))
    });
    root.insert("sequences".into(), Tag::Compound(sequences.collect()));
    let seeded = state.more.sequence_defaults;
    root.insert("sequence_salt".into(), Tag::Int(seeded.salt));
    root.insert(
        "sequence_world_seed".into(),
        Tag::Byte(seeded.include_world.into()),
    );
    root.insert("sequence_id".into(), Tag::Byte(seeded.include_id.into()));
    // The start is a game time, which `level.dat` carries over a restart.
    let stopwatches = state.more.stopwatches.iter().map(|(id, v)| (id, *v));
    root.insert("stopwatches".into(), longs(stopwatches.collect()));

    let attributes = state.more.attributes.iter().map(|((uuid, name), stored)| {
        let mut c = Compound::new();
        c.insert("uuid".into(), string(&uuid.to_string()));
        c.insert("name".into(), string(name));
        if let Some(base) = stored.base {
            c.insert("base".into(), Tag::Double(base));
        }
        let modifiers = stored.modifiers.iter().map(|(id, (amount, operation))| {
            let mut m = Compound::new();
            m.insert("id".into(), string(id));
            m.insert("amount".into(), Tag::Double(*amount));
            m.insert("operation".into(), Tag::Int(*operation as i32));
            m
        });
        c.insert("modifiers".into(), compounds(modifiers.collect()));
        c
    });
    root.insert("attributes".into(), compounds(attributes.collect()));

    // Also kept here: a `.fworld` server picks its spawn from the terrain at startup and
    // does not read the one in `level.dat`.
    if let Some(spawn) = state.more.moved_spawn {
        root.insert("spawn".into(), Tag::IntArray(spawn.to_vec()));
        let angle = vec![state.world_spawn_yaw, state.world_spawn_pitch];
        root.insert("spawn_angle".into(), Tag::List(List::Float(angle)));
    }
    if let Some(dimension) = state.more.spawn_dimension {
        root.insert(
            "spawn_dimension".into(),
            Tag::String(dimension.key().into()),
        );
    }

    for dimension in Dimension::installed() {
        let border = state.borders.of(dimension);
        let mut c = Compound::new();
        c.insert("x".into(), Tag::Double(border.center_x));
        c.insert("z".into(), Tag::Double(border.center_z));
        c.insert("size".into(), Tag::Double(border.diameter));
        c.insert("lerp_time".into(), Tag::Long(border.lerp_time()));
        c.insert("lerp_target".into(), Tag::Double(border.lerp_target()));
        c.insert("warning_blocks".into(), Tag::Int(border.warning_distance));
        c.insert("warning_time".into(), Tag::Int(border.warning_time));
        c.insert("damage".into(), Tag::Double(border.damage_per_block));
        c.insert("buffer".into(), Tag::Double(border.damage_buffer));
        root.insert(border_key(dimension).into(), Tag::Compound(c));
    }
    root
}

/// Puts saved state into a fresh `GameState`, before any player joins.
pub(super) fn apply(state: &mut GameState, root: &Compound) {
    for c in entries(root, "objectives") {
        let Some(name) = text(c, "name") else {
            continue;
        };
        state.objectives.insert(
            name.to_owned(),
            Objective {
                criteria: text(c, "criteria").unwrap_or("dummy").to_owned(),
                display_name: text(c, "display").unwrap_or(name).to_owned(),
                render_type: int(c, "render").unwrap_or(0),
            },
        );
        if flag(c, "auto_update") {
            state.more.objective_auto_update.insert(name.to_owned());
        }
        if let Some(format) = number_format(c, "format") {
            state
                .more
                .objective_number_format
                .insert(name.to_owned(), format);
        }
    }
    for c in entries(root, "scores") {
        let (Some(holder), Some(objective), Some(value)) =
            (text(c, "holder"), text(c, "objective"), int(c, "value"))
        else {
            continue;
        };
        let key = (holder.to_owned(), objective.to_owned());
        if let Some(name) = text(c, "display") {
            state
                .more
                .score_display_name
                .insert(key.clone(), name.to_owned());
        }
        if let Some(format) = number_format(c, "format") {
            state.more.score_number_format.insert(key.clone(), format);
        }
        state.scores.insert(key, value);
    }
    for c in entries(root, "triggers") {
        if let (Some(holder), Some(objective)) = (text(c, "holder"), text(c, "objective")) {
            state
                .trigger_enabled
                .insert((holder.to_owned(), objective.to_owned()));
        }
    }
    for c in entries(root, "displays") {
        if let (Some(slot), Some(objective)) = (int(c, "slot"), text(c, "objective")) {
            state.displays.insert(slot, objective.to_owned());
        }
    }
    for c in entries(root, "teams") {
        let Some(name) = text(c, "name") else {
            continue;
        };
        let word = |key, fallback: &str| text(c, key).unwrap_or(fallback).to_owned();
        state.teams.insert(
            name.to_owned(),
            TeamState {
                display_name: word("display", name),
                color: int(c, "color").unwrap_or(15),
                prefix: word("prefix", ""),
                suffix: word("suffix", ""),
                friendly_fire: flag(c, "friendly_fire"),
                see_friendly_invisibles: flag(c, "see_invisibles"),
                nametag_visibility: word("nametag", "always"),
                collision_rule: word("collision", "always"),
                death_message_visibility: word("death", "always"),
                members: names(c, "members").into_iter().collect(),
            },
        );
    }
    for c in entries(root, "bossbars") {
        let (Some(id), Some(uuid)) = (
            text(c, "id"),
            text(c, "uuid").and_then(|u| Uuid::parse_str(u).ok()),
        ) else {
            continue;
        };
        let value = int(c, "value").unwrap_or(0);
        let max = int(c, "max").unwrap_or(100).max(1);
        state.bossbars.insert(
            id.to_owned(),
            BossBarState {
                uuid,
                name: text(c, "name").unwrap_or(id).to_owned(),
                progress: (value as f32 / max as f32).clamp(0.0, 1.0),
                value,
                max,
                color: int(c, "color").unwrap_or(0),
                overlay: int(c, "overlay").unwrap_or(0),
                visible: flag(c, "visible"),
                players: ids(c, "players"),
            },
        );
    }
    if let Some(Tag::Compound(storage)) = root.get("storage") {
        for (id, value) in storage {
            state.storage.insert(id.clone(), value.clone());
        }
    }
    for c in entries(root, "schedules") {
        if let (Some(id), Some(Tag::Long(time))) = (text(c, "id"), c.get("time")) {
            state
                .schedules
                .entry(id.to_owned())
                .or_default()
                .push(*time);
        }
    }
    for c in entries(root, "player_tags") {
        if let Some(uuid) = text(c, "uuid").and_then(|u| Uuid::parse_str(u).ok()) {
            state.more.player_tags.insert(uuid, names(c, "tags"));
        }
    }
    let longs = |key: &str| match root.get(key) {
        Some(Tag::Compound(values)) => values
            .iter()
            .filter_map(|(id, v)| match v {
                Tag::Long(v) => Some((id.clone(), *v)),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    if let Some(Tag::Compound(sequences)) = root.get("sequences") {
        for (id, saved) in sequences {
            // Older saves hold one number of a generator that is gone.
            if let Tag::LongArray(parts) = saved
                && let &[lo, hi] = parts.as_slice()
            {
                let random = XoroshiroRandom::from_128bit(lo as u64, hi as u64);
                state.more.sequences.insert(id.clone(), random);
            }
        }
    }
    if let Some(salt) = int(root, "sequence_salt") {
        state.more.sequence_defaults = super::commands_more::SequenceDefaults {
            salt,
            include_world: flag(root, "sequence_world_seed"),
            include_id: flag(root, "sequence_id"),
        };
    }
    for (id, start) in longs("stopwatches") {
        state.more.stopwatches.insert(id, start);
    }
    for c in entries(root, "attributes") {
        let (Some(uuid), Some(name)) = (
            text(c, "uuid").and_then(|u| Uuid::parse_str(u).ok()),
            text(c, "name"),
        ) else {
            continue;
        };
        let mut stored = Stored {
            base: double(c, "base"),
            ..Stored::default()
        };
        for m in entries(c, "modifiers") {
            let (Some(id), Some(amount)) = (text(m, "id"), double(m, "amount")) else {
                continue;
            };
            let operation = match int(m, "operation") {
                Some(1) => Operation::AddMultipliedBase,
                Some(2) => Operation::AddMultipliedTotal,
                _ => Operation::AddValue,
            };
            stored.modifiers.insert(id.to_owned(), (amount, operation));
        }
        state
            .more
            .attributes
            .insert((uuid, name.to_owned()), stored);
    }
    if !state.more.attributes.is_empty() {
        super::attributes::touch();
    }
    if let Some(Tag::IntArray(pos)) = root.get("spawn")
        && let Ok(spawn) = <[i32; 3]>::try_from(pos.as_slice())
    {
        state.world_spawn = spawn;
        state.more.moved_spawn = Some(spawn);
        if let Some(Tag::List(List::Float(angle))) = root.get("spawn_angle")
            && let [yaw, pitch] = angle[..]
        {
            (state.world_spawn_yaw, state.world_spawn_pitch) = (yaw, pitch);
        }
        if let Some(Tag::String(name)) = root.get("spawn_dimension") {
            state.more.spawn_dimension = Dimension::from_key(name);
        }
    }
    for dimension in Dimension::installed() {
        let Some(Tag::Compound(c)) = root.get(&*border_key(dimension)) else {
            continue;
        };
        let border = state.borders.of_mut(dimension);
        border.center_x = double(c, "x").unwrap_or(border.center_x);
        border.center_z = double(c, "z").unwrap_or(border.center_z);
        border.set_size(double(c, "size").unwrap_or(border.diameter));
        if let (Some(target), Some(&Tag::Long(ticks))) =
            (double(c, "lerp_target"), c.get("lerp_time"))
            && ticks > 0
        {
            border.lerp_size(target, ticks);
        }
        border.warning_distance = int(c, "warning_blocks").unwrap_or(border.warning_distance);
        border.warning_time = int(c, "warning_time").unwrap_or(border.warning_time);
        // Older saves hold these two as floats.
        let number = |key| double(c, key).or_else(|| float(c, key).map(f64::from));
        border.damage_per_block = number("damage").unwrap_or(border.damage_per_block);
        border.damage_buffer = number("buffer").unwrap_or(border.damage_buffer);
    }
}

/// The overworld keeps the key it had when there was only one border.
fn border_key(dimension: Dimension) -> std::borrow::Cow<'static, str> {
    match dimension {
        Dimension::Overworld => "border".into(),
        Dimension::Nether => "border_nether".into(),
        Dimension::End => "border_end".into(),
        Dimension::Custom(_) => format!("border {}", dimension.key()).into(),
    }
}

/// Writes the state through a temporary file, so a crash leaves the previous one.
pub(super) fn save(world: &Path, state: &GameState) -> std::io::Result<()> {
    let bytes =
        binary::write_compressed("", &Tag::Compound(to_nbt(state)), binary::Compression::Gzip)
            .map_err(std::io::Error::other)?;
    let path = path(world);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temp = path.with_extension("dat.tmp");
    std::fs::write(&temp, bytes)?;
    std::fs::rename(temp, path)
}

/// [`save`], plus the world spawn in `level.dat` when `/setworldspawn` moved it.
pub(super) fn save_spawn_and_state(world: &Path, state: &GameState) -> anyhow::Result<()> {
    if let Some(spawn) = state.more.moved_spawn
        && state.more.spawn_dimension.is_none()
    {
        super::anvil::write_spawn(world, spawn)?;
    }
    Ok(save(world, state)?)
}

/// Restores the saved state. A missing file is a new world; a corrupt one is reported.
pub(super) fn load(world: &Path, state: &mut GameState) {
    let path = path(world);
    let Ok(bytes) = std::fs::read(&path) else {
        return;
    };
    match binary::read_compressed(&bytes, binary::Compression::Gzip) {
        Ok((_, Tag::Compound(root))) => apply(state, &root),
        _ => tracing::warn!(path = %path.display(), "ignoring a corrupt command state"),
    }
}

/// Everything `/scoreboard`, `/team` and `/bossbar` told the players who were online then.
pub(super) fn join_packets(state: &GameState, joiner: Uuid) -> Vec<Outbound> {
    let mut out = Vec::new();
    for (name, objective) in &state.objectives {
        out.push(packet(&SetObjective {
            name: name.clone(),
            mode: 0,
            display_name: Some(super::commands_extras::styled(&objective.display_name)),
            render_type: Some(VarInt(objective.render_type)),
            number_format: state.more.objective_number_format.get(name).cloned(),
        }));
    }
    for (slot, objective) in &state.displays {
        out.push(packet(&SetDisplayObjective {
            slot: VarInt(*slot),
            objective: objective.clone(),
        }));
    }
    for (key, value) in &state.scores {
        out.push(packet(&SetScore {
            entity: key.0.clone(),
            objective: key.1.clone(),
            value: VarInt(*value),
            display_name: state
                .more
                .score_display_name
                .get(key)
                .map(|name| super::commands_extras::styled(name)),
            number_format: state.more.score_number_format.get(key).cloned(),
        }));
    }
    for (name, team) in &state.teams {
        out.push(packet(&PlayerTeam {
            name: name.clone(),
            action: TeamAction::Add {
                params: super::commands_meta::team_params(team),
                players: team.members.iter().cloned().collect(),
            },
        }));
    }
    for bar in state.bossbars.values() {
        if bar.visible && bar.players.contains(&joiner) {
            out.push(packet(&BossBar {
                uuid: bar.uuid,
                action: bar.add_action(),
            }));
        }
    }
    out
}

/// Tells the players already online that a team member is back.
pub(super) fn rejoin_packet(state: &GameState, joiner: Uuid) -> Option<Outbound> {
    let player = state.players.iter().find(|player| player.uuid == joiner)?;
    let team = player.team.as_ref()?;
    Some(packet(&PlayerTeam {
        name: team.clone(),
        action: TeamAction::Join(vec![player.name.clone()]),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filled() -> (GameState, Uuid) {
        let alice = Uuid::from_u128(0xa11ce);
        let mut state = GameState::default();
        state.join(alice, "Alice".into(), 0, 20);
        state.objectives.insert(
            "kills".into(),
            Objective {
                criteria: "dummy".into(),
                display_name: "Kills".into(),
                render_type: 1,
            },
        );
        state.scores.insert(("Alice".into(), "kills".into()), 7);
        state.displays.insert(1, "kills".into());
        state
            .more
            .score_number_format
            .insert(("Alice".into(), "kills".into()), NumberFormat::Blank);
        state.teams.insert(
            "red".into(),
            TeamState {
                display_name: "Red".into(),
                color: 12,
                prefix: "<".into(),
                suffix: ">".into(),
                friendly_fire: false,
                see_friendly_invisibles: true,
                nametag_visibility: "never".into(),
                collision_rule: "pushOwnTeam".into(),
                death_message_visibility: "always".into(),
                members: ["Alice".to_owned()].into(),
            },
        );
        state.bossbars.insert(
            "minecraft:bar".into(),
            BossBarState {
                uuid: Uuid::from_u128(5),
                name: "Bar".into(),
                progress: 0.25,
                value: 25,
                max: 100,
                color: 2,
                overlay: 1,
                visible: true,
                players: BTreeSet::new(),
            },
        );
        state
            .storage
            .insert("a:b".into(), Tag::Compound(Compound::new()));
        state.schedules.insert("a:f".into(), vec![40, 80]);
        state.players[0].tags.insert("vip".into());
        let border = state.borders.of_mut(Dimension::Overworld);
        border.set_size(200.0);
        border.center_x = 16.0;
        state.borders.of_mut(Dimension::End).lerp_size(90.0, 60);
        state.more.moved_spawn = Some([7, 70, -9]);
        state.more.spawn_dimension = Some(Dimension::Nether);
        state
            .more
            .sequences
            .insert("minecraft:dice".into(), XoroshiroRandom::from_seed(7));
        state.more.sequence_defaults.salt = 5;
        state.more.sequence_defaults.include_id = false;
        state
            .more
            .stopwatches
            .insert("minecraft:lap".into(), 12_345);
        let mut health = Stored {
            base: Some(40.0),
            ..Stored::default()
        };
        health
            .modifiers
            .insert("a:extra".into(), (0.5, Operation::AddMultipliedTotal));
        state
            .more
            .attributes
            .insert((alice, "max_health".into()), health);
        (state, alice)
    }

    #[test]
    fn command_state_survives_a_restart_and_a_rejoin() {
        let dir = tempfile::tempdir().unwrap();
        let (state, alice) = filled();
        save(dir.path(), &state).unwrap();
        let mut loaded = GameState::default();
        load(dir.path(), &mut loaded);
        assert_eq!(loaded.objectives, state.objectives);
        assert_eq!(loaded.scores, state.scores);
        assert_eq!(loaded.displays, state.displays);
        assert_eq!(loaded.teams, state.teams);
        assert_eq!(loaded.bossbars, state.bossbars);
        assert_eq!(loaded.storage, state.storage);
        assert_eq!(loaded.schedules, state.schedules);
        assert_eq!(loaded.borders, state.borders);
        assert_eq!(loaded.more.sequences, state.more.sequences);
        assert_eq!(loaded.more.sequence_defaults, state.more.sequence_defaults);
        assert_eq!(loaded.more.stopwatches, state.more.stopwatches);
        assert_eq!(loaded.more.attributes, state.more.attributes);
        assert_eq!(loaded.more.moved_spawn, Some([7, 70, -9]));
        assert_eq!(loaded.more.spawn_dimension, Some(Dimension::Nether));
        assert_eq!(
            loaded.more.score_number_format,
            state.more.score_number_format
        );
        loaded.join(alice, "Alice".into(), 0, 20);
        assert!(loaded.players[0].tags.contains("vip"));
        assert_eq!(loaded.players[0].team.as_deref(), Some("red"));
    }

    #[test]
    fn a_moved_world_spawn_reaches_level_dat() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = GameState::default();
        state.more.moved_spawn = Some([7, 70, -9]);
        save_spawn_and_state(dir.path(), &state).unwrap();
        assert_eq!(
            super::super::anvil::read_spawn(dir.path()).unwrap(),
            [7, 70, -9]
        );
    }

    #[test]
    fn a_joining_player_is_told_about_the_scoreboard() {
        let (state, alice) = filled();
        // Objective, display slot, score and team; the boss bar names no players.
        assert_eq!(join_packets(&state, alice).len(), 4);
    }
}
