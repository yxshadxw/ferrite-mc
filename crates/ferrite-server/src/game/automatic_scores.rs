//! Score updates join the existing batched publication of region-owned vitals.
//! An objective starts at creation, so apply awards, never the player's lifetime total.
use super::{
    commands::{Action, GameState},
    commands_extras::{PlayerPacket, styled},
    region::{Player, Signal},
};
use ferrite_protocol::{VarInt, packets::play::SetScore};

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Change {
    Add(String, i32),
    Reset(String),
    Team(&'static str, String),
}

pub(super) fn criterion(category: &str, key: &str) -> String {
    format!(
        "{}:{}",
        category.replacen(':', ".", 1),
        key.replacen(':', ".", 1)
    )
}

fn event_value(
    state: &GameState,
    criteria: &str,
    old: Option<i32>,
    events: &[Change],
) -> Option<i32> {
    let mut value = old;
    for change in events {
        match change {
            Change::Reset(key) if criteria == key => value = Some(0),
            Change::Add(key, count) if criteria == key => {
                value = Some(value.unwrap_or(0).wrapping_add(*count))
            }
            Change::Team(prefix, other)
                if criteria.starts_with(prefix)
                    && state.teams.values().any(|t| {
                        t.members.contains(other)
                            && super::commands_meta::color_name(t.color)
                                == criteria.strip_prefix(prefix)
                    }) =>
            {
                value = Some(value.unwrap_or(0).wrapping_add(1));
            }
            _ => {}
        }
    }
    value
}

impl Player {
    pub(super) fn publish_scores(&mut self, state: &mut GameState) {
        if state.objectives.is_empty() {
            self.stats.changes = None;
            return;
        }
        let events = self.stats.changes.get_or_insert_default();
        let mut actions = Vec::new();
        for (objective, definition) in &state.objectives {
            let key = (self.name.clone(), objective.clone());
            let old = state.scores.get(&key).copied();
            let c = &definition.criteria;
            let value = match c.strip_prefix("minecraft:").unwrap_or(c) {
                "health" => Some((self.survival.health + self.survival.absorption).ceil() as i32),
                "food" => Some(self.survival.food.food),
                "air" => Some(self.survival.air),
                "xp" => Some(self.experience_total),
                "level" => Some(self.experience_level),
                "armor" => Some(
                    ferrite_entity::combat::armor_stats(&[
                        self.inventory.get(ferrite_inventory::FEET),
                        self.inventory.get(ferrite_inventory::LEGS),
                        self.inventory.get(ferrite_inventory::CHEST),
                        self.inventory.get(ferrite_inventory::HEAD),
                    ])
                    .defense
                    .floor() as i32,
                ),
                _ => event_value(state, c, old, events),
            };
            let Some(value) = value.filter(|v| Some(*v) != old) else {
                continue;
            };
            actions.push(Action::Packets {
                targets: Vec::new(),
                packet: PlayerPacket::SetScore(SetScore {
                    entity: self.name.clone(),
                    objective: objective.clone(),
                    value: VarInt(value),
                    display_name: state.more.score_display_name.get(&key).map(|s| styled(s)),
                    number_format: state.more.score_number_format.get(&key).cloned(),
                }),
            });
            state.scores.insert(key, value);
        }
        events.clear();
        if !actions.is_empty() {
            let _ = self.signals.send(Signal::BlockActions {
                origin: self.pos,
                world: self.world_id,
                actions,
            });
        }
    }
}

#[test]
fn objectives_count_only_new_awards_and_reset_timers_in_order() {
    let state = GameState::new(0, 0, 10);
    let mut c = super::statistics::Counters::default();
    c.mined("minecraft:stone");
    c.changes = Some(Vec::new());
    c.mined("minecraft:stone");
    c.tick(true, false, false);
    c.death();
    c.killed("minecraft:player");
    let events = c.changes.unwrap();
    for (criteria, want) in [
        ("minecraft.mined:minecraft.stone", 6),
        ("minecraft.custom:minecraft.time_since_death", 0),
        ("deathCount", 6),
        ("playerKillCount", 6),
        ("totalKillCount", 6),
        ("dummy", 5),
    ] {
        assert_eq!(
            event_value(&state, criteria, Some(5), &events),
            Some(want),
            "{criteria}"
        );
    }
}
