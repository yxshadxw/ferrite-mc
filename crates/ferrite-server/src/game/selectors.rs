//! Entity selector evaluation against the command-visible player and entity state.
//!
//! The parser in `ferrite-command` validates selector shape; this module resolves the selected
//! entities and implements the vanilla options that need world state. Players come from
//! [`GameState::players`], every other entity from the region-published [`EntityIndex`].
//! Folia note: the index is a snapshot. Resolution picks UUIDs; the mutation itself is
//! scheduled on the region that owns the entity (see `game::mod`).

use super::commands::GameState;
use super::entity_index::EntityIndex;
use super::nbt_path::elements;
use ferrite_command::arguments::{EntityTarget, GameMode, SelectorKind};
use ferrite_command::{CommandError, CommandSyntaxError};
use ferrite_nbt::{Compound, Tag, snbt};
use std::collections::BTreeSet;
use uuid::Uuid;

/// One resolved entity. `player` distinguishes the mailbox route from the region route.
#[derive(Debug, Clone, PartialEq)]
pub struct SelectedEntity {
    pub uuid: Uuid,
    pub name: String,
    pub player: bool,
    /// Entity type protocol id; `None` for players.
    pub kind: Option<u16>,
    /// Dimension the entity lives in, so commands can keep it there when they move it.
    pub dimension: crate::game::Dimension,
    pub pos: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
    /// A mob's current health; `None` for players and entities that have none.
    pub health: Option<f32>,
}

/// A player or region entity plus the state selector options filter on.
struct Candidate {
    selected: SelectedEntity,
    /// `None` for players.
    kind: Option<u16>,
    gamemode: Option<i32>,
    tags: BTreeSet<String>,
    team: Option<String>,
    level: i32,
    /// `Entity.isAlive`: a dying mob and a player on the death screen aren't.
    alive: bool,
}

impl Candidate {
    /// `Entity.getScoreboardName`: a player's name, any other entity's UUID.
    fn score_name(&self) -> String {
        if self.selected.player {
            self.selected.name.clone()
        } else {
            self.selected.uuid.to_string()
        }
    }

    fn type_name(&self) -> &'static str {
        self.kind.map_or("minecraft:player", |kind| {
            ferrite_data::entity_props::get(kind).key
        })
    }

    fn distance_squared(&self, origin: [f64; 3]) -> f64 {
        self.selected
            .pos
            .iter()
            .zip(origin)
            .map(|(a, b)| (a - b) * (a - b))
            .sum()
    }

    /// The width and height of the entity's bounding box.
    fn size(&self) -> (f64, f64) {
        if self.selected.player {
            return (0.6, 1.8);
        }
        ferrite_entity::mob::MobKind::from_name(self.type_name()).map_or((0.25, 0.25), |kind| {
            let props = kind.props();
            (f64::from(props.width), f64::from(props.height))
        })
    }

    /// The entity's data as `/data` shows it.
    fn nbt(&self, state: &GameState, entities: &EntityIndex) -> Option<Tag> {
        let uuid = self.selected.uuid;
        if self.selected.player {
            let player = state.players.iter().find(|player| player.uuid == uuid)?;
            return Some(super::commands_data::player_tag(player));
        }
        entities
            .visible_nbt_of(uuid)
            .or_else(|| {
                entities
                    .get(uuid)
                    .map(super::commands_data::fallback_entity_nbt)
            })
            .map(Tag::Compound)
    }
}

fn error(key: &'static str, message: impl Into<String>) -> CommandError {
    CommandError::Syntax(CommandSyntaxError::new(key, Vec::new(), message.into()))
}

fn split_negated(raw: &str) -> (bool, &str) {
    match raw.strip_prefix('!') {
        Some(value) => (true, value),
        None => (false, raw),
    }
}

fn normalized_type(raw: &str) -> String {
    if raw.contains(':') {
        raw.to_owned()
    } else {
        format!("minecraft:{raw}")
    }
}

fn range_f64(raw: &str) -> Option<(f64, f64)> {
    let raw = raw.trim();
    match raw.split_once("..") {
        Some((min, max)) => {
            let min = if min.is_empty() {
                f64::NEG_INFINITY
            } else {
                min.parse().ok()?
            };
            let max = if max.is_empty() {
                f64::INFINITY
            } else {
                max.parse().ok()?
            };
            Some((min, max))
        }
        None => {
            let value: f64 = raw.parse().ok()?;
            Some((value, value))
        }
    }
}

pub(super) fn range_i32(raw: &str) -> Option<(i32, i32)> {
    let raw = raw.trim();
    match raw.split_once("..") {
        Some((min, max)) => {
            let min = if min.is_empty() {
                i32::MIN
            } else {
                min.parse().ok()?
            };
            let max = if max.is_empty() {
                i32::MAX
            } else {
                max.parse().ok()?
            };
            Some((min, max))
        }
        None => {
            let value: i32 = raw.parse().ok()?;
            Some((value, value))
        }
    }
}

fn parse_scores(raw: &str) -> Option<Vec<(&str, (i32, i32))>> {
    let inner = raw.trim().strip_prefix('{')?.strip_suffix('}')?;
    let mut scores = Vec::new();
    for entry in inner.split(',').map(str::trim).filter(|e| !e.is_empty()) {
        let (objective, value) = entry.split_once('=')?;
        scores.push((objective.trim(), range_i32(value)?));
    }
    Some(scores)
}

/// `NbtUtils.compareNbt` with partial lists: compound keys are a subset, every wanted list
/// element matches some element there, and everything else is equal, its number type included.
pub(super) fn nbt_matches(expected: &Tag, actual: &Tag) -> bool {
    match (expected, actual) {
        (Tag::Compound(expected), Tag::Compound(actual)) => expected
            .iter()
            .all(|(key, value)| actual.get(key).is_some_and(|a| nbt_matches(value, a))),
        (Tag::List(expected), Tag::List(actual)) => {
            let (expected, actual) = (elements(expected), elements(actual));
            if expected.is_empty() {
                return actual.is_empty();
            }
            expected.len() <= actual.len()
                && expected
                    .iter()
                    .all(|wanted| actual.iter().any(|there| nbt_matches(wanted, there)))
        }
        _ => expected == actual,
    }
}

fn candidates(state: &GameState) -> Vec<Candidate> {
    let mut candidates = Vec::new();
    let mut players = BTreeSet::new();
    for player in &state.players {
        players.insert(player.uuid);
        candidates.push(Candidate {
            selected: SelectedEntity {
                uuid: player.uuid,
                name: player.name.clone(),
                player: true,
                kind: None,
                dimension: player.dimension,
                pos: player.pos,
                yaw: player.yaw,
                pitch: player.pitch,
                health: None,
            },
            kind: None,
            gamemode: Some(player.game_mode),
            tags: player.tags.clone(),
            team: player.team.clone(),
            level: player.xp_level,
            alive: player.health > 0.0,
        });
    }
    let team_of = |name: &str| {
        (state.teams.iter())
            .find(|(_, team)| team.members.contains(name))
            .map(|(name, _)| name.clone())
    };
    // Regions publish players too; the player list above is the authoritative command view.
    for entity in state.entities.lock().unwrap().entries() {
        if players.contains(&entity.uuid) {
            continue;
        }
        candidates.push(Candidate {
            selected: SelectedEntity {
                uuid: entity.uuid,
                name: entity.display_name(),
                player: false,
                kind: Some(entity.kind),
                dimension: entity.dimension,
                pos: entity.pos,
                yaw: entity.yaw,
                pitch: entity.pitch,
                health: entity.health,
            },
            kind: Some(entity.kind),
            gamemode: None,
            tags: entity.tags.clone(),
            team: team_of(&entity.uuid.to_string()),
            level: 0,
            alive: entity.health.is_none_or(|health| health > 0.0),
        });
    }
    candidates
}

fn not_found(target: &EntityTarget) -> CommandError {
    match target {
        EntityTarget::Name(_) => error("argument.entity.notfound.player", "No player was found"),
        EntityTarget::Uuid(_) => error("argument.entity.notfound.entity", "No entity was found"),
        EntityTarget::Selector { kind, .. } => match kind {
            SelectorKind::Myself | SelectorKind::AllEntities | SelectorKind::NearestEntity => {
                error("argument.entity.notfound.entity", "No entity was found")
            }
            _ => error("argument.entity.notfound.player", "No player was found"),
        },
    }
}

fn option_error(key: &'static str, option: &str) -> CommandError {
    error(key, format!("Invalid value for selector option '{option}'"))
}

/// Resolves an entity argument to the entities it selects.
///
/// `source` is the executing player (for `@s`), `origin` the source position for relative
/// selector options such as `distance` and `dx`/`dy`/`dz`.
pub fn resolve_selection(
    state: &GameState,
    target: &EntityTarget,
    source: Option<Uuid>,
    origin: [f64; 3],
) -> Result<Vec<SelectedEntity>, CommandError> {
    let all = candidates(state);
    let chosen: Vec<Candidate> = match target {
        EntityTarget::Name(name) => all
            .into_iter()
            .filter(|candidate| candidate.selected.name.eq_ignore_ascii_case(name))
            .collect(),
        EntityTarget::Uuid(raw) => {
            let Ok(uuid) = Uuid::parse_str(raw) else {
                return Err(not_found(target));
            };
            all.into_iter()
                .filter(|candidate| candidate.selected.uuid == uuid)
                .collect()
        }
        EntityTarget::Selector { kind, options } => {
            // Vanilla `EntitySelector.position`: `x`, `y` and `z` replace the command's position
            // for the distance, the volume and the sorting.
            let mut origin = origin;
            for (axis, key) in ["x", "y", "z"].into_iter().enumerate() {
                if let Some(value) = options
                    .iter()
                    .find(|option| option.key == key)
                    .and_then(|option| option.value.trim().parse().ok())
                {
                    origin[axis] = value;
                }
            }
            let mut chosen: Vec<Candidate> = match kind {
                SelectorKind::Myself => all
                    .into_iter()
                    .filter(|candidate| Some(candidate.selected.uuid) == source)
                    .collect(),
                SelectorKind::NearestPlayer
                | SelectorKind::AllPlayers
                | SelectorKind::RandomPlayer => all
                    .into_iter()
                    .filter(|candidate| candidate.selected.player)
                    .collect(),
                SelectorKind::AllEntities | SelectorKind::NearestEntity => all
                    .into_iter()
                    .filter(|candidate| candidate.alive)
                    .collect(),
            };
            apply_options(&mut chosen, options, state, origin)?;

            // `@p`, `@r` and `@n` are shorthand for a sorted, limited `@e`; explicit options
            // still override the default sort and limit.
            let explicit_sort = options.iter().any(|option| option.key == "sort");
            let explicit_limit = options.iter().any(|option| option.key == "limit");
            if !explicit_sort {
                match kind {
                    SelectorKind::NearestPlayer
                    | SelectorKind::NearestEntity
                    | SelectorKind::RandomPlayer => {
                        if *kind != SelectorKind::RandomPlayer {
                            chosen.sort_by(|a, b| {
                                a.distance_squared(origin)
                                    .total_cmp(&b.distance_squared(origin))
                            });
                        } else {
                            choose_one_random(&mut chosen);
                        }
                    }
                    _ => {}
                }
            }
            if !explicit_limit
                && *kind != SelectorKind::AllPlayers
                && *kind != SelectorKind::AllEntities
            {
                chosen.truncate(1);
            }
            chosen
        }
    };

    if chosen.is_empty() {
        return Err(not_found(target));
    }
    Ok(chosen
        .into_iter()
        .map(|candidate| candidate.selected)
        .collect())
}

fn choose_one_random(chosen: &mut [Candidate]) {
    if chosen.len() > 1 {
        let index = (Uuid::new_v4().as_u128() % chosen.len() as u128) as usize;
        chosen.swap(0, index);
    }
}

fn apply_options(
    chosen: &mut Vec<Candidate>,
    options: &[ferrite_command::arguments::SelectorOption],
    state: &GameState,
    origin: [f64; 3],
) -> Result<(), CommandError> {
    let mut sort = "arbitrary".to_owned();
    let mut limit: Option<usize> = None;
    let mut volume = false;

    for option in options {
        let raw = option.value.trim();
        match option.key.as_str() {
            "name" => {
                let (negated, name) = split_negated(raw);
                let name = name.trim_matches('"');
                chosen.retain(|candidate| {
                    candidate.selected.name.eq_ignore_ascii_case(name) != negated
                });
            }
            "distance" => {
                let Some((min, max)) = range_f64(raw) else {
                    return Err(option_error(
                        "argument.entity.options.distance.invalid",
                        raw,
                    ));
                };
                let min_sq = if min <= 0.0 { 0.0 } else { min * min };
                let max_sq = if max.is_infinite() {
                    if max.is_sign_negative() {
                        -1.0
                    } else {
                        f64::INFINITY
                    }
                } else {
                    max * max
                };
                chosen.retain(|candidate| {
                    let dist_sq = candidate.distance_squared(origin);
                    dist_sq >= min_sq && dist_sq <= max_sq
                });
            }
            "level" => {
                let Some((min, max)) = range_i32(raw) else {
                    return Err(option_error("argument.entity.options.level.invalid", raw));
                };
                chosen.retain(|candidate| {
                    candidate.selected.player && (min..=max).contains(&candidate.level)
                });
            }
            "x" | "y" | "z" => {}
            "dx" | "dy" | "dz" => volume = true,
            "x_rotation" => {
                let Some((min, max)) = range_f64(raw) else {
                    return Err(option_error(
                        "argument.entity.options.x_rotation.invalid",
                        raw,
                    ));
                };
                chosen.retain(|candidate| {
                    let pitch = f64::from(candidate.selected.pitch);
                    pitch >= min && pitch <= max
                });
            }
            "y_rotation" => {
                let Some((min, max)) = range_f64(raw) else {
                    return Err(option_error(
                        "argument.entity.options.y_rotation.invalid",
                        raw,
                    ));
                };
                chosen.retain(|candidate| {
                    let yaw = f64::from(candidate.selected.yaw);
                    yaw >= min && yaw <= max
                });
            }
            "gamemode" => {
                let Some(mode) = GameMode::from_name(raw) else {
                    return Err(option_error(
                        "argument.entity.options.gamemode.invalid",
                        raw,
                    ));
                };
                let id = match mode {
                    GameMode::Survival => 0,
                    GameMode::Creative => 1,
                    GameMode::Adventure => 2,
                    GameMode::Spectator => 3,
                };
                chosen.retain(|candidate| candidate.gamemode == Some(id));
            }
            "team" => {
                let (negated, team) = split_negated(raw);
                chosen.retain(|candidate| {
                    candidate.team.as_deref().is_some_and(|value| value == team) != negated
                });
            }
            "type" => {
                let (negated, kind) = split_negated(raw);
                if let Some(tag_name) = kind.strip_prefix('#') {
                    // Vanilla resolves `type=#tag` through the built-in entity_type tags, e.g.
                    // `@e[type=#minecraft:zombies]` and its negated form.
                    let Some(tag) = ferrite_data::tags::get("entity_type", tag_name) else {
                        return Err(option_error("argument.entity.options.type.invalid", raw));
                    };
                    chosen.retain(|candidate| tag.contains(candidate.type_name()) != negated);
                } else {
                    let kind = normalized_type(kind);
                    if ferrite_data::entity_props::by_name(&kind).is_none() {
                        return Err(option_error("argument.entity.options.type.invalid", raw));
                    }
                    chosen.retain(|candidate| (candidate.type_name() == kind) != negated);
                }
            }
            "tag" => {
                let (negated, tag) = split_negated(raw);
                chosen.retain(|candidate| candidate.tags.contains(tag) != negated);
            }
            "scores" => {
                let Some(scores) = parse_scores(raw) else {
                    return Err(option_error("argument.entity.options.scores.invalid", raw));
                };
                for (objective, (min, max)) in scores {
                    chosen.retain(|candidate| {
                        state
                            .scores
                            .get(&(candidate.score_name(), objective.to_owned()))
                            .is_some_and(|value| (min..=max).contains(value))
                    });
                }
            }
            "nbt" => {
                let Ok(expected) = snbt::parse(raw) else {
                    return Err(option_error("argument.entity.options.nbt.invalid", raw));
                };
                let entities = state.entities.lock().unwrap();
                chosen.retain(|candidate| {
                    candidate
                        .nbt(state, &entities)
                        .is_some_and(|actual| nbt_matches(&expected, &actual))
                });
            }
            "sort" => match raw {
                "nearest" | "furthest" | "random" | "arbitrary" => sort = raw.to_owned(),
                _ => return Err(option_error("argument.entity.options.sort.invalid", raw)),
            },
            "limit" => {
                let Ok(parsed) = raw.parse::<usize>() else {
                    return Err(option_error("argument.entity.options.limit.invalid", raw));
                };
                limit = Some(parsed.max(1));
            }
            "advancements" | "predicate" => {
                return Err(error(
                    "argument.entity.options.unsupported",
                    format!(
                        "The '{}' selector option needs the advancements/predicate subsystem, \
                         which Ferrite does not have yet",
                        option.key
                    ),
                ));
            }
            _ => {}
        }
    }

    if volume {
        let coordinate = |key: &str| {
            options
                .iter()
                .find(|option| option.key == key)
                .and_then(|option| option.value.trim().parse::<f64>().ok())
        };
        // Vanilla `EntitySelectorParser.createAabb`: a box one block larger than the deltas that
        // the entity's own box has to touch.
        let size = ["dx", "dy", "dz"].map(|key| coordinate(key).unwrap_or(0.0));
        let min: [f64; 3] = std::array::from_fn(|axis| origin[axis] + size[axis].min(0.0));
        let max: [f64; 3] = std::array::from_fn(|axis| origin[axis] + size[axis].max(0.0) + 1.0);
        chosen.retain(|candidate| {
            let pos = candidate.selected.pos;
            let (width, height) = candidate.size();
            pos[0] + width / 2.0 > min[0]
                && pos[0] - width / 2.0 < max[0]
                && pos[1] + height > min[1]
                && pos[1] < max[1]
                && pos[2] + width / 2.0 > min[2]
                && pos[2] - width / 2.0 < max[2]
        });
    }

    match sort.as_str() {
        "nearest" => chosen.sort_by(|a, b| {
            a.distance_squared(origin)
                .total_cmp(&b.distance_squared(origin))
        }),
        "furthest" => chosen.sort_by(|a, b| {
            b.distance_squared(origin)
                .total_cmp(&a.distance_squared(origin))
        }),
        "random" => {
            for index in (1..chosen.len()).rev() {
                let swap = (Uuid::new_v4().as_u128() % (index as u128 + 1)) as usize;
                chosen.swap(index, swap);
            }
        }
        _ => {}
    }
    if let Some(limit) = limit {
        chosen.truncate(limit);
    }
    Ok(())
}

/// A compound with one field, for tests and `/data`-style callers.
#[allow(dead_code)]
pub(crate) fn compound(fields: impl IntoIterator<Item = (String, Tag)>) -> Tag {
    let mut compound = Compound::new();
    for (key, value) in fields {
        compound.insert(key, value);
    }
    Tag::Compound(compound)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::commands::GameState;
    use crate::game::entity_index::CommandEntity;
    use ferrite_command::StringReader;
    use ferrite_command::arguments::entity::parse_entity;

    fn target(raw: &str) -> EntityTarget {
        parse_entity(&mut StringReader::new(raw.to_owned()), false, false)
            .unwrap_or_else(|error| panic!("{raw}: {error}"))
    }

    fn state() -> (GameState, Uuid, Uuid) {
        let mut state = GameState::default();
        let alice = Uuid::new_v4();
        state.join(alice, "Alice".into(), 1, 20);
        state.set_position(alice, [0.5, 64.0, 0.5], 0.0, 0.0);

        let zombie = Uuid::new_v4();
        let kind = ferrite_data::entity_props::by_name("zombie").unwrap().id;
        state.entities.lock().unwrap().insert(CommandEntity {
            called: Default::default(),
            uuid: zombie,
            network_id: 7,
            kind,
            pos: [3.5, 64.0, 4.5],
            yaw: 0.0,
            pitch: 0.0,
            dimension: crate::game::Dimension::Overworld,
            tags: BTreeSet::from(["boss".to_owned()]),
            custom_name: Some("Boss".into()),
            health: None,
            attacker: None,
            owner: None,
            leasher: None,
            target: None,
        });
        (state, alice, zombie)
    }

    #[test]
    fn attribute_limits_follow_the_selected_entity_type() {
        use crate::game::attributes::limits_for;
        let (state, alice, zombie) = state();
        let selected = resolve_selection(&state, &target("@e"), None, [0.0; 3]).unwrap();
        let find = |uuid| selected.iter().find(|entity| entity.uuid == uuid).unwrap();
        assert_eq!(
            limits_for(find(alice).kind, "attack_damage")
                .unwrap()
                .default,
            1.0
        );
        assert_eq!(
            limits_for(find(zombie).kind, "attack_damage")
                .unwrap()
                .default,
            3.0
        );
        assert_eq!(limits_for(find(zombie).kind, "minecraft:nope"), None);
    }

    #[test]
    fn all_entities_include_players_and_region_entities() {
        let (state, alice, zombie) = state();
        let selected = resolve_selection(&state, &target("@e"), None, [0.0; 3]).unwrap();
        assert_eq!(selected.len(), 2);
        assert!(
            selected
                .iter()
                .any(|entity| entity.uuid == alice && entity.player)
        );
        assert!(
            selected
                .iter()
                .any(|entity| entity.uuid == zombie && !entity.player)
        );
    }

    #[test]
    fn player_commands_honour_every_selector_option() {
        use super::super::commands::resolve_players;
        let (state, alice, _) = state();
        let players = |text: &str| resolve_players(&state, &target(text), None, [0.0; 3]);
        assert_eq!(players("@a").unwrap(), vec![alice]);
        // These used to fall through to every online player.
        assert!(players("@e[type=zombie]").is_err());
        assert!(players("@a[tag=nobody_has_it]").is_err());
        assert!(players("@a[distance=100000..]").is_err());
    }

    #[test]
    fn type_distance_limit_and_sort() {
        let (state, _, zombie) = state();
        let selected = resolve_selection(
            &state,
            &target("@e[type=zombie,distance=..10,limit=1,sort=nearest]"),
            None,
            [0.0, 64.0, 0.0],
        )
        .unwrap();
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].uuid, zombie);

        let nearest = resolve_selection(
            &state,
            &target("@n[type=zombie,sort=furthest]"),
            None,
            [0.0, 64.0, 0.0],
        )
        .unwrap();
        assert_eq!(nearest[0].uuid, zombie);
    }

    /// Vanilla: `x`, `y` and `z` replace the command's position for the distance, the volume and
    /// the sorting, and the volume is a box one block larger than its deltas.
    #[test]
    fn coordinates_replace_the_origin() {
        let (state, alice, zombie) = state();
        let far = [500.0, 64.0, 500.0];
        let found = |text: &str| {
            resolve_selection(&state, &target(text), None, far)
                .map(|all| all.iter().map(|entity| entity.uuid).collect::<Vec<_>>())
        };
        assert_eq!(
            found("@e[x=3.5,y=64,z=4.5,distance=..1]").unwrap(),
            [zombie]
        );
        assert!(found("@e[distance=..1]").is_err());
        assert_eq!(found("@n[x=3,y=64,z=4]").unwrap(), [zombie]);
        assert_eq!(found("@n[x=0,y=64,z=0]").unwrap(), [alice]);
        assert_eq!(found("@e[x=0,y=64,z=0,dx=0]").unwrap(), [alice]);
        // Negative deltas reach the other way.
        assert_eq!(
            found("@e[x=5,y=66,z=5,dx=-2,dy=-2,dz=-1]").unwrap(),
            [zombie]
        );
    }

    #[test]
    fn negation_tags_scores_volume_rotation_and_nbt() {
        let (mut state, alice, _) = state();
        {
            let mut entity = state
                .entities
                .lock()
                .unwrap()
                .entries()
                .next()
                .unwrap()
                .clone();
            entity.custom_name = None;
            entity.tags.insert("arena".into());
            entity.pos = [2.0, 64.0, 2.0];
            state.entities.lock().unwrap().insert(entity);
        }
        // Only the player is not a zombie here.
        let selected =
            resolve_selection(&state, &target("@e[type=!zombie]"), None, [0.0; 3]).unwrap();
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].uuid, alice);

        // Entity tags, volume and NBT.
        let selected = resolve_selection(
            &state,
            &target("@e[tag=arena,dx=4,dy=2,dz=4,nbt={Tags:[\"arena\"]}]"),
            None,
            [0.0, 63.0, 0.0],
        )
        .unwrap();
        assert_eq!(selected.len(), 1);
        assert!(!selected[0].player);

        // A mob's real `Health` is part of the NBT a selector can match.
        {
            let mut entity = state
                .entities
                .lock()
                .unwrap()
                .entries()
                .next()
                .unwrap()
                .clone();
            entity.health = Some(7.5);
            state.entities.lock().unwrap().insert(entity);
        }
        let hurt =
            resolve_selection(&state, &target("@e[nbt={Health:7.5f}]"), None, [0.0; 3]).unwrap();
        assert_eq!(hurt.len(), 1);
        assert_eq!(hurt[0].health, Some(7.5));
        // `@e` leaves out what is dying (`Entity.isAlive`).
        let uuid = hurt[0].uuid;
        let mut dying = state.entities.lock().unwrap().get(uuid).unwrap().clone();
        dying.health = Some(0.0);
        state.entities.lock().unwrap().insert(dying);
        let found = resolve_selection(&state, &target("@e"), None, [0.0; 3]).unwrap_or_default();
        assert!(found.iter().all(|entity| entity.uuid != uuid));
        // No entity has that health: the selector finds nothing.
        assert!(
            resolve_selection(&state, &target("@e[nbt={Health:19f}]"), None, [0.0; 3]).is_err()
        );

        // Scores and teams apply to players.
        state.players[0].team = Some("red".into());
        state.scores.insert(("Alice".into(), "points".into()), 3);
        let selected = resolve_selection(
            &state,
            &target("@a[team=red,scores={points=1..5},gamemode=creative]"),
            None,
            [0.0; 3],
        )
        .unwrap();
        assert_eq!(selected.len(), 1);
        let selected = resolve_selection(&state, &target("@a[team=!red]"), None, [0.0; 3]);
        assert!(selected.is_err());
    }

    #[test]
    fn invalid_options_and_empty_selections_are_errors() {
        let (state, _, _) = state();
        for raw in [
            "@e[type=not_a_real_entity]",
            "@e[distance=far]",
            "@e[sort=sideways]",
            "@e[nbt={oops}]",
            "@e[level=1..2]",
        ] {
            assert!(
                resolve_selection(&state, &target(raw), None, [0.0; 3]).is_err(),
                "{raw} should select nothing"
            );
        }
        // Selector permission is enforced by the dispatcher, not here.
        assert!(resolve_selection(&state, &target("@s"), None, [0.0; 3]).is_err());
    }

    #[test]
    fn entity_type_tags_match_and_negate() {
        let (state, alice, zombie) = state();
        let selected = resolve_selection(
            &state,
            &target("@e[type=#minecraft:zombies]"),
            None,
            [0.0; 3],
        )
        .unwrap();
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].uuid, zombie);

        let selected = resolve_selection(
            &state,
            &target("@e[type=!#minecraft:zombies]"),
            None,
            [0.0; 3],
        )
        .unwrap();
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].uuid, alice);

        // Unknown tags and unknown entity types are argument errors, not empty selections.
        for raw in [
            "@e[type=#minecraft:not_a_tag]",
            "@e[type=not_a_real_entity]",
        ] {
            let error = resolve_selection(&state, &target(raw), None, [0.0; 3]).unwrap_err();
            let CommandError::Syntax(error) = error else {
                panic!("{raw} should be a syntax error");
            };
            assert_eq!(
                error.translation_key(),
                "argument.entity.options.type.invalid"
            );
        }
    }
}
