//! What blocks do by themselves, as plugins hear of it: growth, spreading, fire, liquids, pistons,
//! dispensers and trees.

use std::sync::Arc;

use ferrite_entity::{EntityKey, EntityStore};
use ferrite_item::ItemStack;
use ferrite_math::Direction;
use serde_json::{Value, json};
use uuid::Uuid;

use super::plugin_events::{ask, stored_json};
use super::plugin_types::{EventAnswer, ServerHooks};
use super::region::plugin_world_name;
use super::{PluginEventPolicy, WorldId};
use crate::plugin_host::item_json;

type Hooks = (Arc<dyn ServerHooks>, PluginEventPolicy);
type Pos = [i32; 3];

const NATURAL: [&str; 21] = [
    "block_ignite",
    "block_spread",
    "block_grow",
    "block_form",
    "block_fade",
    "leaves_decay",
    "block_burn",
    "block_from_to",
    "piston_extend",
    "piston_retract",
    "structure_grow",
    "block_dispense",
    "block_pressed",
    "item_moves",
    "item_sucked",
    "block_fertilize",
    "portal_create",
    "chunk_loaded",
    "chunk_unloaded",
    "entities_loaded",
    "entities_unloaded",
];

/// The number of a direction in the protocol.
pub(super) fn face(to: Direction) -> i32 {
    match to {
        Direction::Down => 0,
        Direction::Up => 1,
        Direction::North => 2,
        Direction::South => 3,
        Direction::West => 4,
        Direction::East => 5,
    }
}

/// Asks plugins about the blocks of a region. A region only has one while a plugin listens.
#[derive(Clone)]
pub(super) struct BlockGuard {
    hooks: Arc<dyn ServerHooks>,
    policy: PluginEventPolicy,
    world: WorldId,
}

impl BlockGuard {
    pub(super) fn new(hooks: Option<Hooks>, world: WorldId) -> Option<Self> {
        let (hooks, policy) = hooks?;
        NATURAL
            .iter()
            .any(|event| hooks.listens(event))
            .then_some(Self {
                hooks,
                policy,
                world,
            })
    }

    pub(super) fn hears(&self, event: &str) -> bool {
        self.hooks.listens(event)
    }

    fn ask(
        &self,
        event: &'static str,
        at: Pos,
        data: impl FnOnce() -> Value,
    ) -> Option<EventAnswer> {
        ask(Some(self.hooks.as_ref()), self.policy, event, || {
            let mut all = json!({
                "world": plugin_world_name(self.world),
                "x": at[0],
                "y": at[1],
                "z": at[2],
            });
            if let (Some(all), Value::Object(data)) = (all.as_object_mut(), data()) {
                all.extend(data);
            }
            all
        })
    }

    fn may(&self, event: &'static str, at: Pos, data: impl FnOnce() -> Value) -> bool {
        self.ask(event, at, data)
            .is_none_or(|answer| !answer.cancelled)
    }

    /// The state a block turns into, or `None` when it stays as it is.
    pub(super) fn turns(&self, event: &'static str, at: Pos, from: Pos, state: u32) -> Option<u32> {
        match self.ask(event, at, || json!({"state": state, "from": from})) {
            Some(answer) if answer.cancelled => None,
            Some(answer) => Some(
                answer
                    .whole("state")
                    .and_then(|state| u32::try_from(state).ok())
                    .unwrap_or(state),
            ),
            None => Some(state),
        }
    }

    /// `BlockIgniteEvent`: `from` is the block and `by` the entity that lights the fire.
    pub(super) fn lights(
        &self,
        at: Pos,
        cause: &'static str,
        from: Option<Pos>,
        by: Value,
    ) -> bool {
        self.may(
            "block_ignite",
            at,
            || json!({"cause": cause, "from": from, "by": by}),
        )
    }

    pub(super) fn burns(&self, at: Pos, from: Pos) -> bool {
        self.may("block_burn", at, || json!({"from": from}))
    }

    pub(super) fn flows(&self, from: Pos, to: Pos) -> bool {
        self.may("block_from_to", from, || json!({"to": to}))
    }

    pub(super) fn piston(&self, at: Pos, facing: Direction, extends: bool, blocks: &[Pos]) -> bool {
        let to = if extends || blocks.is_empty() {
            facing
        } else {
            facing.opposite()
        };
        let face = face(to);
        let event = if extends {
            "piston_extend"
        } else {
            "piston_retract"
        };
        self.may(event, at, || json!({"face": face, "blocks": blocks}))
    }

    /// What leaves a dispenser: `None` for nothing, else what a plugin put in place of `item`.
    pub(super) fn dispenses(&self, at: Pos, item: &ItemStack) -> Option<Option<ItemStack>> {
        match self.ask("block_dispense", at, || json!({"item": item_json(item)})) {
            Some(answer) if answer.cancelled => None,
            Some(answer) => Some(answer.item("item")),
            None => Some(None),
        }
    }

    /// Whether a tree grows; plugins may take blocks out of it or make them other ones.
    pub(super) fn grows(
        &self,
        at: Pos,
        saplings: &[(Pos, u32)],
        blocks: &mut Vec<(Pos, u32, u16)>,
    ) -> bool {
        let sapling = saplings
            .first()
            .and_then(|&(_, state)| ferrite_data::blocks::state(u16::try_from(state).ok()?))
            .map(|(name, _)| name);
        let list: Vec<Value> = blocks
            .iter()
            .map(|&([x, y, z], _, state)| json!([x, y, z, state]))
            .collect();
        let Some(answer) = self.ask(
            "structure_grow",
            at,
            || json!({"sapling": sapling, "large": saplings.len() == 4, "blocks": list}),
        ) else {
            return true;
        };
        if answer.cancelled {
            return false;
        }
        if let Some(left) = answer.changes.get("blocks").and_then(Value::as_array) {
            let left: std::collections::HashMap<Pos, u16> = left
                .iter()
                .filter_map(|block| {
                    let at = |i: usize| i32::try_from(block.get(i)?.as_i64()?).ok();
                    Some(([at(0)?, at(1)?, at(2)?], u16::try_from(at(3)?).ok()?))
                })
                .collect();
            blocks.retain_mut(|(at, _, state)| left.get(at).map(|&now| *state = now).is_some());
        }
        true
    }
}

/// What a hopper takes items out of or puts them into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Holder {
    Block(Pos),
    Entity(Uuid),
}

impl Holder {
    fn json(self) -> Value {
        match self {
            Self::Block(at) => json!(at),
            Self::Entity(id) => json!(id.to_string()),
        }
    }
}

impl BlockGuard {
    /// Whether the entity `who` presses the plate at `at`.
    pub(super) fn presses(&self, at: Pos, who: Uuid) -> bool {
        self.may(
            "block_pressed",
            at,
            || json!({"entity": {"uuid": who.to_string()}}),
        )
    }

    /// `InventoryMoveItemEvent`: what goes from one container into the other, or `None`.
    pub(super) fn moves(
        &self,
        hopper: Pos,
        from: Holder,
        to: Holder,
        item: &ItemStack,
        gives: bool,
    ) -> Option<ItemStack> {
        let data = || json!({"from": from.json(), "to": to.json(), "item": item_json(item), "gives": gives});
        match self.ask("item_moves", hopper, data) {
            Some(answer) if answer.cancelled => None,
            Some(answer) => Some(answer.item("item").unwrap_or_else(|| item.clone())),
            None => Some(item.clone()),
        }
    }

    /// `InventoryPickupItemEvent`: whether a hopper takes an item that lies on it.
    pub(super) fn sucks(&self, entities: &EntityStore, item: EntityKey, to: Holder) -> bool {
        let at = entities.pos(item).map_or([0; 3], |pos| {
            [pos.x, pos.y, pos.z].map(|at| at.floor() as i32)
        });
        self.may(
            "item_sucked",
            at,
            || json!({"to": to.json(), "item": stored_json(entities, item, self.world)}),
        )
    }

    /// `BlockFertilizeEvent` for bone meal out of a dispenser.
    pub(super) fn fertilizes(&self, at: Pos, changes: &mut Vec<(Pos, u16)>) -> bool {
        let answer = self.ask(
            "block_fertilize",
            at,
            || json!({"blocks": blocks_json(changes)}),
        );
        keeps_blocks(answer, changes)
    }

    /// `PortalCreateEvent` for a frame nobody lights by hand.
    pub(super) fn lights_portal(&self, at: Pos, blocks: &[(Pos, u16)]) -> bool {
        let data = || json!({"blocks": blocks_json(blocks), "reason": "FIRE"});
        self.may("portal_create", at, data)
    }

    /// Tells plugins that a chunk came or went, and which entities with it.
    pub(super) fn chunk(
        &self,
        event: &'static str,
        chunk: (i32, i32),
        data: impl FnOnce() -> Value,
    ) {
        if !self.hears(event) {
            return;
        }
        let mut all = json!({
            "world": plugin_world_name(self.world),
            "x": chunk.0,
            "z": chunk.1,
        });
        if let (Some(all), Value::Object(data)) = (all.as_object_mut(), data()) {
            all.extend(data);
        }
        self.hooks.tell(event, all);
    }

    pub(super) fn world(&self) -> WorldId {
        self.world
    }
}

/// Blocks that are about to change, each with the state it gets.
pub(super) fn blocks_json(blocks: &[(Pos, u16)]) -> Value {
    let one = |&([x, y, z], state): &(Pos, u16)| json!([x, y, z, state]);
    blocks.iter().map(one).collect()
}

/// Leaves of `blocks` what plugins left, as they changed it; whether they change at all.
pub(super) fn keeps_blocks(answer: Option<EventAnswer>, blocks: &mut Vec<(Pos, u16)>) -> bool {
    let Some(answer) = answer else {
        return true;
    };
    if let Some(left) = answer.changes.get("blocks").and_then(Value::as_array) {
        *blocks = left
            .iter()
            .filter_map(|block| {
                let at = |i: usize| i32::try_from(block.get(i)?.as_i64()?).ok();
                Some(([at(0)?, at(1)?, at(2)?], u16::try_from(at(3)?).ok()?))
            })
            .collect();
    }
    !answer.cancelled
}

/// The event about a block at `at` that turns from `old` into `next` while the block at `origin`
/// has its random tick; without an origin it is the weather. `None` for a change nobody hears of.
pub(super) fn natural_event(
    origin: Option<(Pos, u32)>,
    at: Pos,
    next: u32,
) -> Option<&'static str> {
    let name = |state: u32| {
        u16::try_from(state)
            .ok()
            .and_then(ferrite_data::blocks::state)
            .map_or("", |(name, _)| name.trim_start_matches("minecraft:"))
    };
    let new = name(next);
    let Some((from, state)) = origin else {
        return Some(if matches!(new, "ice" | "snow") {
            "block_form"
        } else {
            "block_fade"
        });
    };
    let old = name(state);
    if new == "fire" || new == "soul_fire" || new.ends_with("cauldron") {
        return None;
    }
    if at == from {
        return match old {
            "grass_block" | "mycelium" | "ice" | "snow" => Some("block_fade"),
            _ if old.ends_with("_ore") => Some("block_fade"),
            _ if old.ends_with("_leaves") => Some("leaves_decay"),
            _ if old.contains("copper") => Some("block_form"),
            // Only the block above or beside these is growth.
            "sugar_cane" | "cactus" | "kelp" | "bamboo" | "turtle_egg" | "sniffer_egg" => None,
            _ if old.ends_with("_sapling") || old.ends_with("propagule") => None,
            _ => Some("block_grow"),
        };
    }
    Some(match old {
        "grass_block" | "mycelium" | "vine" | "kelp" | "bamboo" | "budding_amethyst"
        | "brown_mushroom" | "red_mushroom" => "block_spread",
        _ => "block_grow",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Takes the second block out of every tree and makes the first one gold.
    struct Pruner(u16);

    impl ServerHooks for Pruner {
        fn listens(&self, event: &str) -> bool {
            event == "structure_grow"
        }
        fn ask(
            &self,
            _: &'static str,
            data: Value,
        ) -> Result<EventAnswer, crate::game::plugin_types::Error> {
            assert_eq!(data["sapling"], "minecraft:oak_sapling");
            let first = &data["blocks"][0];
            let blocks = json!([[first[0], first[1], first[2], self.0]]);
            Ok(EventAnswer {
                cancelled: data["x"] == 7,
                changes: [("blocks".to_owned(), blocks)].into_iter().collect(),
            })
        }
    }

    #[test]
    fn plugins_change_the_blocks_of_a_tree() {
        let state = |name| ferrite_data::blocks::default_state(name).unwrap();
        let gold = state("gold_block");
        let guard = BlockGuard::new(
            Some((Arc::new(Pruner(gold)), PluginEventPolicy::Allow)),
            WorldId::Vanilla(crate::game::Dimension::Overworld),
        )
        .unwrap();
        let sapling = u32::from(state("oak_sapling"));
        let mut blocks = vec![
            ([0, 64, 0], sapling, state("oak_log")),
            ([0, 65, 0], 0, state("oak_leaves")),
        ];
        assert!(guard.grows([0, 64, 0], &[([0, 64, 0], sapling)], &mut blocks));
        assert_eq!(blocks, [([0, 64, 0], sapling, gold)]);
        assert!(!guard.grows([7, 64, 0], &[([7, 64, 0], sapling)], &mut blocks));
    }

    #[test]
    fn natural_changes_have_the_events_of_bukkit() {
        let state = |name| u32::from(ferrite_data::blocks::default_state(name).unwrap());
        let here = [0, 64, 0];
        let above = [0, 65, 0];
        for (origin, at, next, event) in [
            ("grass_block", here, "dirt", Some("block_fade")),
            ("grass_block", above, "grass_block", Some("block_spread")),
            ("oak_leaves", here, "air", Some("leaves_decay")),
            ("wheat", here, "wheat", Some("block_grow")),
            ("sugar_cane", here, "sugar_cane", None),
            ("sugar_cane", above, "sugar_cane", Some("block_grow")),
            ("pumpkin_stem", above, "pumpkin", Some("block_grow")),
            ("kelp", above, "kelp", Some("block_spread")),
            ("copper_block", here, "exposed_copper", Some("block_form")),
            ("oak_sapling", here, "oak_sapling", None),
            ("pointed_dripstone", above, "water_cauldron", None),
        ] {
            assert_eq!(
                natural_event(Some((here, state(origin))), at, state(next)),
                event,
                "{origin} to {next}"
            );
        }
        assert_eq!(natural_event(None, here, state("ice")), Some("block_form"));
        assert_eq!(natural_event(None, here, state("air")), Some("block_fade"));
    }
}
