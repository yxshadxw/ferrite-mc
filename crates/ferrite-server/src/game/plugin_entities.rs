//! What entities do, as plugins hear of it: arriving, flying into something, picking up items,
//! looking for a target and getting wet from a potion.

use std::collections::HashMap;
use std::sync::Arc;

use ferrite_entity::guard::{EntityGuard, Meets, Question};
use ferrite_entity::{EntityKey, EntityStore, Flags, item, mob};
use ferrite_item::ItemStack;
use serde_json::{Value, json};
use uuid::Uuid;

use super::plugin_blocks::face;
use super::plugin_combat::party_json;
use super::plugin_events::{EntityChange, ask, change_entity, entity_json, stored_json};
use super::plugin_types::ServerHooks;
use super::region::plugin_world_name;
use super::{PluginEventPolicy, WorldId};
use crate::plugin_host::item_json;

type Hooks = (Arc<dyn ServerHooks>, PluginEventPolicy);

const ARRIVALS: [&str; 3] = ["item_spawn", "projectile_launch", "entity_spawn"];
/// How long a mob does not ask again for a target it was refused.
const REFUSED_TICKS: u8 = 20;

fn listens(hooks: &Option<Hooks>, events: &[&str]) -> bool {
    (hooks.as_ref()).is_some_and(|(hooks, _)| events.iter().any(|event| hooks.listens(event)))
}

/// Prepares the entities of a region for a tick with these plugins.
pub(super) fn attend(hooks: &Option<Hooks>, entities: &mut EntityStore, world: WorldId) {
    entities.watch_newcomers(listens(hooks, &ARRIVALS));
    entities.set_questions(
        hooks
            .clone()
            .filter(|_| {
                listens(
                    hooks,
                    &[
                        "projectile_hit",
                        "entity_pickup_item",
                        "pickup_arrow",
                        "item_despawn",
                    ],
                )
            })
            .map(|(hooks, policy)| {
                EntityGuard::new(move |entities, question| {
                    allows(hooks.as_ref(), policy, entities, question, world)
                })
            }),
    );
}

fn allows(
    hooks: &dyn ServerHooks,
    policy: PluginEventPolicy,
    entities: &EntityStore,
    question: &Question<'_>,
    world: WorldId,
) -> bool {
    let answer = match *question {
        Question::Strikes { projectile, what } => {
            ask(Some(hooks), policy, "projectile_hit", || {
                let (entity, block, side) = match what {
                    Meets::Player(id) => (json!({"uuid": id.to_string()}), None, None),
                    Meets::Entity(key) => (json!(stored_json(entities, key, world)), None, None),
                    Meets::Block(at, side) => (Value::Null, Some(at), side.map(face)),
                };
                json!({
                    "world": plugin_world_name(world),
                    "projectile": stored_json(entities, projectile, world),
                    "entity": entity,
                    "block": block,
                    "face": side,
                })
            })
        }
        Question::Picks { item, by, left } => {
            ask(Some(hooks), policy, "entity_pickup_item", || {
                json!({
                    "item": stored_json(entities, item, world),
                    "entity": party_json(entities, by, world),
                    "left": left,
                })
            })
        }
        Question::Collects { arrow, by, stack } => ask(Some(hooks), policy, "pickup_arrow", || {
            let at = entities.pos(arrow).unwrap_or_default();
            let item = item::new_item_stack(
                at,
                ferrite_math::Vec3::ZERO,
                stack,
                &mut ferrite_entity::Rng::new(1),
            );
            json!({
                "arrow": stored_json(entities, arrow, world),
                "item": entity_json(&item, world),
                "player_uuid": by.to_string(),
            })
        }),
        Question::Expires { item } => ask(
            Some(hooks),
            policy,
            "item_despawn",
            || json!({"item": stored_json(entities, item, world)}),
        ),
    };
    answer.is_none_or(|answer| !answer.cancelled)
}

/// Shows plugins the items, projectiles and other things that came into the world since the last
/// time. `held` is what a player has in the main hand.
pub(super) fn arrive(
    hooks: Option<Hooks>,
    entities: &mut EntityStore,
    world: WorldId,
    held: impl Fn(Uuid) -> Option<ItemStack>,
) {
    let newcomers = entities.take_newcomers();
    let Some((hooks, policy)) = hooks else {
        return;
    };
    for key in newcomers {
        let Some(data) = entities.data(key).filter(|data| data.mob.is_none()) else {
            continue;
        };
        if (entities.flags(key)).is_none_or(|flags| flags.has(Flags::REMOVED)) {
            continue;
        }
        let (event, age, owner) = match (&data.item, data.arrow) {
            (Some(item), _) => ("item_spawn", item.age, None),
            (_, Some(arrow)) => (
                "projectile_launch",
                i32::try_from(arrow.age).unwrap_or(i32::MAX),
                arrow.owner,
            ),
            _ => ("entity_spawn", 0, None),
        };
        if age > 1 {
            continue;
        }
        let answer = ask(Some(hooks.as_ref()), policy, event, || {
            let bow = owner.and_then(|owner| {
                held(owner).or_else(|| {
                    let shooter = (entities.keys().iter().copied())
                        .find(|&key| entities.data(key).is_some_and(|data| data.uuid == owner))?;
                    mob::equipment_stack(entities, shooter, ferrite_entity::EquipmentSlot::MainHand)
                })
            });
            json!({
                "entity": stored_json(entities, key, world),
                "shooter": owner.map(|owner| party_json(entities, owner, world)),
                "bow": bow.as_ref().map(item_json),
                "speed": entities.vel(key).map(|vel| vel.length()),
            })
        });
        let Some(answer) = answer else {
            continue;
        };
        if answer.cancelled {
            if let Some(flags) = entities.flags_mut(key) {
                flags.set(Flags::REMOVED, true);
            }
        } else if let Some(change) = answer.changes.get("entity").and_then(EntityChange::read) {
            change_entity(entities, key, &change);
        }
    }
}

/// Whom each mob hunted when plugins last heard of it.
#[derive(Default)]
pub(super) struct Targets {
    known: HashMap<EntityKey, Uuid>,
    refused: HashMap<EntityKey, (Uuid, u8)>,
}

impl Targets {
    /// Whether plugins just kept `mob` from going after `target`. It picks one and strikes in the
    /// same tick, before they are asked.
    pub(super) fn refuses(&self, mob: EntityKey, target: Uuid) -> bool {
        (self.refused.get(&mob)).is_some_and(|&(refused, _)| refused == target)
    }

    /// `EntityTargetEvent` for each mob whose target is another one than before.
    pub(super) fn check(
        &mut self,
        hooks: Option<Hooks>,
        entities: &mut EntityStore,
        world: WorldId,
    ) {
        if !listens(&hooks, &["entity_target"]) {
            if !self.known.is_empty() || !self.refused.is_empty() {
                *self = Self::default();
            }
            return;
        }
        let Some((hooks, policy)) = hooks else {
            return;
        };
        self.known.retain(|&key, _| entities.contains(key));
        self.refused.retain(|_, (_, ticks)| {
            *ticks -= 1;
            *ticks > 0
        });
        for key in entities.keys().to_vec() {
            let Some(now) = mob::state(entities, key).map(|mob| mob.target) else {
                continue;
            };
            let before = self.known.get(&key).copied();
            if now == before {
                continue;
            }
            let refused = self.refused.get(&key).map(|&(target, _)| target);
            let decided = if now.is_some() && now == refused {
                before
            } else {
                let answer = ask(Some(hooks.as_ref()), policy, "entity_target", || {
                    let hit_by = entities.last_blame(key).and_then(|blame| blame.by);
                    json!({
                        "entity": stored_json(entities, key, world),
                        "target": now.map(|target| party_json(entities, target, world)),
                        "reason": match now {
                            None => "FORGOT_TARGET",
                            Some(_) if now == hit_by => "TARGET_ATTACKED_ENTITY",
                            Some(_) => "CLOSEST_PLAYER",
                        },
                    })
                });
                match answer {
                    Some(answer) if answer.cancelled => {
                        if let Some(target) = now {
                            self.refused.insert(key, (target, REFUSED_TICKS));
                        }
                        before
                    }
                    Some(answer) => match answer.changes.get("target") {
                        Some(target) => target.as_str().and_then(|id| id.parse().ok()),
                        None => now,
                    },
                    None => now,
                }
            };
            if decided != now
                && let Some(mob) = mob::state_mut(entities, key)
            {
                mob.target = decided;
            }
            match decided {
                Some(target) => self.known.insert(key, target),
                None => self.known.remove(&key),
            };
        }
    }
}

/// `PotionSplashEvent`: how strongly each of `wet` gets the effects, and whether anybody does.
pub(super) fn splash(
    hooks: Option<Hooks>,
    entities: &EntityStore,
    world: WorldId,
    potion: Uuid,
    wet: &mut Vec<(Uuid, f64)>,
) -> bool {
    let Some((hooks, policy)) = hooks else {
        return true;
    };
    let answer = ask(Some(hooks.as_ref()), policy, "potion_splash", || {
        let affected: Vec<Value> = wet
            .iter()
            .map(|&(id, scale)| {
                json!({"entity": party_json(entities, id, world), "intensity": scale})
            })
            .collect();
        json!({
            "entity": party_json(entities, potion, world),
            "affected": affected,
        })
    });
    let Some(answer) = answer else {
        return true;
    };
    if let Some(left) = answer.changes.get("affected").and_then(Value::as_object) {
        wet.retain_mut(|(id, scale)| {
            if let Some(now) = left.get(&id.to_string()).and_then(Value::as_f64) {
                *scale = now.clamp(0.0, 1.0);
            }
            *scale > 0.0
        });
    }
    !answer.cancelled
}
