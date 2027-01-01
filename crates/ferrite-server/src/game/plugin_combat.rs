//! Hits, deaths and explosions as plugins hear of them.

use std::collections::HashSet;
use std::sync::Arc;

use ferrite_entity::guard::{Blame, Blow, DamageGuard};
use ferrite_entity::{EntityKey, EntityStore};
use ferrite_item::ItemStack;
use serde_json::{Value, json};
use uuid::Uuid;

use super::plugin_events::{ask, stored_json};
use super::plugin_types::ServerHooks;
use super::region::{Player, damage_cause, plugin_damage, plugin_world_name};
use super::survival::DamageKind;
use super::{PluginEventPolicy, WorldId};
use crate::plugin_host::item_json;

type Hooks = (Arc<dyn ServerHooks>, PluginEventPolicy);

/// An entity by its id: all of it when it is in this region, else plugins look it up.
pub(super) fn party_json(entities: &EntityStore, id: Uuid, world: WorldId) -> Value {
    entities
        .keys()
        .iter()
        .find(|&&key| entities.data(key).is_some_and(|data| data.uuid == id))
        .and_then(|&key| stored_json(entities, key, world))
        .unwrap_or_else(|| json!({"uuid": id.to_string()}))
}

fn blame_json(blame: &Blame, party: impl Fn(Uuid) -> Value) -> (Value, Value) {
    let party = |id: Option<Uuid>| id.map_or(Value::Null, &party);
    (party(blame.by), party(blame.direct))
}

/// Lets plugins decide about each hit on the mobs of a region.
pub(super) fn guard(hooks: Option<Hooks>, world: WorldId) -> Option<DamageGuard> {
    let (hooks, policy) = hooks?;
    Some(DamageGuard::new(move |entities, blow: &Blow| {
        let data = entities.data(blow.key)?;
        let name = data.mob.as_ref().map_or("", |mob| mob.kind.name());
        let id = data.uuid;
        let amount = plugin_damage(Some(hooks.as_ref()), policy, blow.amount, |plugins| {
            plugins.entity_damaged(id, name, blow.blame.cause, f64::from(blow.amount))
        })?;
        let answer = ask(Some(hooks.as_ref()), policy, "entity_damage", || {
            let (by, direct) = blame_json(&blow.blame, |id| party_json(entities, id, world));
            json!({
                "entity": stored_json(entities, blow.key, world),
                "cause": blow.blame.cause,
                "by": by,
                "direct": direct,
                "amount": amount,
                "final": blow.softened,
            })
        });
        match answer {
            Some(answer) if answer.cancelled => None,
            Some(answer) => Some(answer.number("amount").map_or(amount, |a| a as f32)),
            None => Some(amount),
        }
    }))
}

/// Bukkit's name for what hurt a player.
fn cause_of(kind: DamageKind, damage_type: Option<&str>) -> &'static str {
    match damage_type.map(|name| name.trim_start_matches("minecraft:")) {
        Some("cramming") => "CRAMMING",
        Some("fireworks") => "ENTITY_EXPLOSION",
        Some("wind_charge") => "PROJECTILE",
        Some("thorns") => "THORNS",
        Some("lightning_bolt") => "LIGHTNING",
        Some("on_fire") => "FIRE_TICK",
        Some("fly_into_wall") => "FLY_INTO_WALL",
        _ => damage_cause(kind),
    }
}

impl Player {
    /// `EntityDamageEvent` of a player: the damage before armor, or `None` when nothing hurts.
    pub(super) fn hit_lands(
        &mut self,
        kind: DamageKind,
        hit: &super::region::look::Hit,
        amount: f32,
        softened: impl Fn(&Self, f32) -> f32,
    ) -> Option<f32> {
        if self.plugins.is_none() {
            return Some(amount);
        }
        let mut blame = Blame {
            cause: cause_of(kind, hit.kind),
            by: hit.by,
            direct: hit.touched,
        };
        if kind == DamageKind::Explosion && hit.by.is_none() && hit.touched.is_none() {
            blame.cause = "BLOCK_EXPLOSION";
        }
        let amount = plugin_damage(
            self.plugins.as_deref(),
            self.plugin_event_errors,
            amount,
            |plugins| plugins.entity_damaged(self.uuid, &self.name, blame.cause, f64::from(amount)),
        )?;
        let answer = self.ask("entity_damage", || {
            let (by, direct) = blame_json(&blame, |id| json!({"uuid": id.to_string()}));
            json!({
                "entity": {"uuid": self.uuid.to_string()},
                "cause": blame.cause,
                "by": by,
                "direct": direct,
                "amount": amount,
                "final": softened(self, amount),
            })
        });
        let amount = match answer {
            Some(answer) if answer.cancelled => return None,
            Some(answer) => answer.number("amount").map_or(amount, |a| a as f32),
            None => amount,
        };
        self.look.blame = blame;
        Some(amount)
    }
}

/// What a dead mob leaves behind.
pub(super) struct Remains {
    pub drops: Vec<ItemStack>,
    pub experience: i32,
}

/// `EntityDeathEvent`: changes what the mob leaves. The health it comes back with when plugins
/// do not let it die.
pub(super) fn mob_dies(
    hooks: &Hooks,
    entities: &EntityStore,
    key: EntityKey,
    world: WorldId,
    killer: Option<Uuid>,
    remains: &mut Remains,
) -> Option<f32> {
    let (hooks, policy) = hooks;
    let answer = ask(Some(hooks.as_ref()), *policy, "entity_died", || {
        let blame = entities.last_blame(key).unwrap_or(Blame::of("KILL"));
        let (by, direct) = blame_json(&blame, |id| party_json(entities, id, world));
        json!({
            "entity": stored_json(entities, key, world),
            "cause": blame.cause,
            "by": by,
            "direct": direct,
            "killer": killer.map(|id| id.to_string()),
            "drops": remains.drops.iter().map(item_json).collect::<Vec<_>>(),
            "exp": remains.experience,
        })
    })?;
    if answer.cancelled {
        let health = answer.number("health").unwrap_or(1.0) as f32;
        return Some(if health > 0.0 { health } else { 1.0 });
    }
    if let Some(drops) = answer.items("drops") {
        remains.drops = drops;
    }
    if let Some(experience) = answer.whole("exp") {
        remains.experience = experience.max(0);
    }
    None
}

/// An explosion that is about to take blocks.
pub(super) struct Blast {
    pub world: WorldId,
    pub center: [f64; 3],
    pub source: Option<Uuid>,
    /// The part of the blocks that drop something.
    pub yields: f32,
}

/// `EntityExplodeEvent` or `BlockExplodeEvent`: takes the blocks that stay from `blocks`, and
/// says which part of the others drops something.
pub(super) fn explodes(
    hooks: &Hooks,
    entities: &EntityStore,
    blast: &Blast,
    blocks: &mut Vec<[i32; 3]>,
    is_air: impl Fn(&[i32; 3]) -> bool,
) -> f32 {
    let (hooks, policy) = hooks;
    let answer = ask(Some(hooks.as_ref()), *policy, "blocks_exploded", || {
        let solid: Vec<_> = blocks.iter().filter(|pos| !is_air(pos)).collect();
        json!({
            "world": plugin_world_name(blast.world),
            "x": blast.center[0], "y": blast.center[1], "z": blast.center[2],
            "entity": blast.source.map(|id| party_json(entities, id, blast.world)),
            "blocks": solid,
            "yield": blast.yields,
        })
    });
    let Some(answer) = answer else {
        return blast.yields;
    };
    if answer.cancelled {
        blocks.clear();
        return blast.yields;
    }
    if let Some(left) = answer.changes.get("blocks").and_then(Value::as_array) {
        let left: HashSet<[i32; 3]> = left
            .iter()
            .filter_map(|pos| serde_json::from_value(pos.clone()).ok())
            .collect();
        // Plugins may add blocks of their own.
        *blocks = left.into_iter().collect();
        blocks.sort_unstable();
    }
    answer
        .number("yield")
        .map_or(blast.yields, |part| part.clamp(0.0, 1.0) as f32)
}
