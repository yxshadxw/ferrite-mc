//! Loot predicates as commands use them (`/execute if predicate`, the conditions inside number
//! providers): `LootItemCondition`, `EntityPredicate` and `LocationPredicate`.
//!
//! A command only sees what the regions publish, so a condition about anything else (what a
//! player looks at, the keys they hold) does not hold.

use std::sync::{Arc, Mutex, MutexGuard};

use ferrite_nbt::{Compound, Tag};
use serde_json::{Map, Value};
use uuid::Uuid;

use super::commands::GameState;
use super::commands_exec_more::normalized;
use super::commands_late::{data_file, tag_to_json};
use super::context_numbers;
use super::item_match;

const DEEPEST: u8 = 32;

/// What a player is doing, as their region last reported it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stance {
    pub on_ground: bool,
    pub sneaking: bool,
    pub sprinting: bool,
    pub swimming: bool,
    pub flying: bool,
    pub gliding: bool,
    pub fall_distance: f32,
    /// How far the last tick moved the player; reported once a predicate has asked.
    pub moved: [f64; 3],
}

static MOVEMENT_WANTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether a predicate has asked how players move.
pub(super) fn movement_wanted() -> bool {
    MOVEMENT_WANTED.load(std::sync::atomic::Ordering::Relaxed)
}

/// What predicates look at of an entity.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EntityFacts {
    pub uuid: Uuid,
    /// Entity type id (`minecraft:pig`), `minecraft:player` for a player.
    pub kind: String,
    pub pos: [f64; 3],
    /// The name its scores are kept under: a player's name, any other entity's UUID.
    pub score_name: String,
    /// What `/data get entity` shows of it.
    pub nbt: Compound,
    pub team: Option<String>,
    /// The entity it wants to attack.
    pub target: Option<Uuid>,
    pub player: Option<PlayerFacts>,
}

/// What only players have.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayerFacts {
    pub stance: Stance,
    pub game_mode: i32,
    pub items: Vec<(i16, ferrite_item::ItemStack)>,
}

impl EntityFacts {
    /// The entity as the command view knows it.
    pub(super) fn of(state: &GameState, uuid: Uuid) -> Option<Self> {
        let index = state.entities.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(player) = state.players.iter().find(|player| player.uuid == uuid) {
            let Tag::Compound(nbt) = super::commands_data::player_tag(player, state.game_time)
            else {
                return None;
            };
            let items = match index.player_slots_of(uuid) {
                Some(items) => items.to_vec(),
                None => super::entity_slots::in_player_data(&player.inventory),
            };
            let held = i16::try_from(player.selected_slot).unwrap_or(0);
            let mut items = items;
            if !items.iter().any(|(slot, _)| *slot == -1)
                && let Some((_, stack)) = items.iter().find(|(slot, _)| *slot == held)
            {
                let stack = stack.clone();
                items.push((-1, stack));
            }
            return Some(Self {
                uuid,
                kind: "minecraft:player".into(),
                pos: player.pos,
                score_name: player.name.clone(),
                nbt,
                team: player.team.clone(),
                target: None,
                player: Some(PlayerFacts {
                    stance: player.stance,
                    game_mode: player.game_mode,
                    items,
                }),
            });
        }
        let entity = index.get(uuid)?;
        let nbt = (index.visible_nbt_of(uuid))
            .unwrap_or_else(|| super::commands_data::fallback_entity_nbt(entity));
        let score_name = uuid.to_string();
        let team = (state.teams.iter())
            .find(|(_, team)| team.members.contains(&score_name))
            .map(|(name, _)| name.clone());
        Some(Self {
            uuid,
            kind: entity.type_name().to_owned(),
            pos: entity.pos,
            score_name,
            nbt,
            team,
            target: entity.target,
            player: None,
        })
    }

    /// The first of `keys` the entity's data has as a number.
    fn number(&self, key: &str) -> Option<f64> {
        self.nbt.get(key).and_then(number)
    }

    fn is_set(&self, key: &str) -> bool {
        self.number(key).is_some_and(|value| value != 0.0)
    }

    /// The stack in slot `id` (`SlotProvider.getSlot`); `None` if there is no such slot.
    fn slot(&self, id: i32) -> Option<ferrite_item::ItemStack> {
        let Some(player) = &self.player else {
            return super::entity_slots::get(&self.kind, &self.nbt, id);
        };
        let slot = super::entity_slots::player_slot(id)?;
        let stack = player.items.iter().find(|(at, _)| *at == slot);
        Some(stack.map_or_else(ferrite_item::ItemStack::empty, |(_, stack)| stack.clone()))
    }
}

fn number(tag: &Tag) -> Option<f64> {
    Some(match tag {
        Tag::Byte(v) => f64::from(*v),
        Tag::Short(v) => f64::from(*v),
        Tag::Int(v) => f64::from(*v),
        Tag::Long(v) => *v as f64,
        Tag::Float(v) => f64::from(*v),
        Tag::Double(v) => *v,
        _ => return None,
    })
}

/// A block: its id, its properties and the data of its block entity.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BlockFacts {
    pub name: String,
    pub properties: Vec<(String, String)>,
    pub entity: Option<Compound>,
}

/// What a condition can look at (`LootContext`): a block when it is evaluated for one, the
/// entities, and where it is evaluated.
#[derive(Default, Clone)]
pub struct Context {
    pub block: Option<BlockFacts>,
    pub target_entity: Option<EntityFacts>,
    pub this_entity: Option<EntityFacts>,
    pub origin: Option<[f64; 3]>,
    pub dimension: super::Dimension,
    pub world: Option<Arc<super::anvil::AnvilChunkSource>>,
    /// The game whose scores, clocks and command storage it can read.
    pub state: Option<Arc<Mutex<GameState>>>,
}

impl Context {
    pub(super) fn game(&self) -> Option<MutexGuard<'_, GameState>> {
        (self.state.as_ref()).map(|state| state.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn entity(&self, target: Option<&str>) -> Option<&EntityFacts> {
        match target? {
            "this" => self.this_entity.as_ref(),
            "target_entity" => self.target_entity.as_ref(),
            _ => None,
        }
    }

    /// The predicate `id` of a datapack, or the game's own.
    fn predicate(&self, id: &str) -> Option<Value> {
        let id = normalized(id);
        let of_pack = (self.game()).and_then(|game| game.functions.predicate(&id).cloned());
        of_pack.or_else(|| data_file("predicate", &id))
    }

    /// The provider `value` as an int; one without a value counts as zero.
    fn int(&self, value: &Value) -> i32 {
        context_numbers::int(value, self, &mut super::commands_late::dice(), 0).unwrap_or(0)
    }

    fn float(&self, value: &Value) -> f32 {
        let value = context_numbers::float(value, self, &mut super::commands_late::dice(), 0);
        value.ok().filter(|value| value.is_finite()).unwrap_or(0.0)
    }
}

/// `MinMaxBounds`: a number, or `{min,max}`.
fn within(bounds: Option<&Value>, value: f64) -> bool {
    match bounds {
        None => true,
        Some(Value::Object(ends)) => {
            let end = |key: &str| ends.get(key).and_then(Value::as_f64);
            end("min").is_none_or(|min| value >= min) && end("max").is_none_or(|max| value <= max)
        }
        Some(exact) => exact.as_f64() == Some(value),
    }
}

/// `IntRangePredicate`: a provider, or `{min,max}` of them.
fn int_in(range: &Value, value: i32, context: &Context) -> bool {
    match range {
        Value::Object(ends) if !ends.contains_key("type") => {
            (ends.get("min")).is_none_or(|min| value >= context.int(min))
                && (ends.get("max")).is_none_or(|max| value <= context.int(max))
        }
        exact => value == context.int(exact),
    }
}

/// `FloatRangePredicate`.
fn float_in(range: &Value, value: f32, context: &Context) -> bool {
    match range {
        Value::Object(ends) if !ends.contains_key("type") => {
            (ends.get("min")).is_none_or(|min| value >= context.float(min))
                && (ends.get("max")).is_none_or(|max| value <= context.float(max))
        }
        exact => value == context.float(exact),
    }
}

/// Whether the holder set `set` (an id, a `#tag` or a list of ids) has `id`.
fn in_set(registry: &'static str, set: &Value, id: &str) -> bool {
    match set {
        Value::String(tag) if tag.starts_with('#') => super::block_tags::members_of(registry, tag)
            .is_some_and(|members| members.contains(&normalized(id))),
        Value::String(one) => normalized(one) == normalized(id),
        Value::Array(many) => many.iter().any(|one| in_set(registry, one, id)),
        _ => false,
    }
}

fn short(kind: &str) -> &str {
    kind.strip_prefix("minecraft:").unwrap_or(kind)
}

/// `LootItemCondition.test`.
pub(super) fn condition(value: &Value, context: &Context, depth: u8) -> bool {
    if depth > DEEPEST {
        return false;
    }
    let all = |terms: &[Value]| terms.iter().all(|term| condition(term, context, depth + 1));
    match value {
        Value::String(id) => {
            return (context.predicate(id))
                .is_some_and(|named| condition(&named, context, depth + 1));
        }
        Value::Array(terms) => return all(terms),
        _ => {}
    }
    let terms = || value["terms"].as_array().map_or(&[][..], Vec::as_slice);
    match short(value["type"].as_str().unwrap_or_default()) {
        "all_of" => all(terms()),
        "any_of" => (terms().iter()).any(|term| condition(term, context, depth + 1)),
        "inverted" => !condition(&value["term"], context, depth + 1),
        "match_block" => (value.as_object().zip(context.block.as_ref()))
            .is_some_and(|(wanted, block)| block_matches(wanted, block)),
        "entity_properties" => context
            .entity(value["entity"].as_str())
            .is_some_and(|entity| {
                (value.get("predicate"))
                    .is_none_or(|wanted| entity_matches(wanted, entity, context, depth + 1))
            }),
        "entity_scores" => {
            let Some(entity) = context.entity(value["entity"].as_str()) else {
                return false;
            };
            value["scores"].as_object().is_some_and(|scores| {
                scores.iter().all(|(objective, range)| {
                    let key = (entity.score_name.clone(), objective.clone());
                    let score = context
                        .game()
                        .and_then(|game| game.scores.get(&key).copied());
                    score.is_some_and(|score| int_in(range, score, context))
                })
            })
        }
        "location_check" => {
            let Some(origin) = context.origin else {
                return false;
            };
            let offset = |key: &str| value[key].as_f64().unwrap_or(0.0);
            let at = [
                origin[0] + offset("offsetX"),
                origin[1] + offset("offsetY"),
                origin[2] + offset("offsetZ"),
            ];
            (value.get("predicate")).is_none_or(|wanted| location_matches(wanted, at, context))
        }
        "int_value_check" => int_in(&value["test"], context.int(&value["value"]), context),
        "float_value_check" => float_in(&value["test"], context.float(&value["value"]), context),
        "random_chance" => {
            let roll = context_numbers::next_float(&mut super::commands_late::dice());
            roll < context.float(&value["chance"])
        }
        "time_check" => {
            let Some(mut time) = context.game().map(|game| {
                match normalized(value["clock"].as_str().unwrap_or_default()).as_str() {
                    "minecraft:the_end" => game.end_clock.time,
                    _ => game.clock_time,
                }
            }) else {
                return false;
            };
            if let Some(period) = value["period"].as_i64() {
                if period == 0 {
                    return false;
                }
                time %= period;
            }
            int_in(&value["value"], time as i32, context)
        }
        "weather_check" => {
            let Some((rain, thunder)) =
                (context.game()).map(|game| (game.rain_level, game.thunder_level))
            else {
                return false;
            };
            // `Level.isRaining` and `Level.isThundering`; only the overworld has weather.
            let has_weather = context.dimension.has_weather();
            let raining = has_weather && rain > 0.2;
            let thundering = has_weather && rain * thunder > 0.9;
            let is = |key: &str, now: bool| value[key].as_bool().is_none_or(|wanted| wanted == now);
            is("raining", raining) && is("thundering", thundering)
        }
        // There is no explosion to survive.
        "survives_explosion" => true,
        _ => false,
    }
}

/// `StatePropertiesPredicate`: `{name: value}`, or `{name: {min,max}}`.
fn state_matches(wanted: Option<&Value>, properties: &[(String, String)]) -> bool {
    let Some(wanted) = wanted else {
        return true;
    };
    let text = |value: &Value| match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    };
    wanted.as_object().is_some_and(|wanted| {
        wanted.iter().all(|(name, wanted)| {
            let Some((_, there)) = properties.iter().find(|(key, _)| key == name) else {
                return false;
            };
            let Value::Object(ends) = wanted else {
                return text(wanted) == *there;
            };
            // Numbers compare as such; the values of any other property only by name.
            let end = |key: &str| ends.get(key).map(text);
            let holds = |end: Option<String>, test: fn(i64, i64) -> bool| {
                end.is_none_or(|end| match (there.parse(), end.parse()) {
                    (Ok(there), Ok(end)) => test(there, end),
                    _ => *there == end,
                })
            };
            holds(end("min"), |there, min| there >= min)
                && holds(end("max"), |there, max| there <= max)
        })
    })
}

/// `NbtPredicate`: SNBT text, or the compound itself, contained in `there`.
fn nbt_matches(wanted: &Value, there: Option<&Compound>) -> bool {
    let wanted = match wanted {
        Value::String(text) => ferrite_nbt::snbt::parse(text).ok(),
        other => ferrite_loot::json_to_tag(other),
    };
    (wanted.zip(there)).is_some_and(|(wanted, there)| {
        super::selectors::nbt_matches(&wanted, &Tag::Compound(there.clone()))
    })
}

/// `BlockPredicate`, without the components of block entities.
fn block_matches(wanted: &Map<String, Value>, block: &BlockFacts) -> bool {
    (wanted.get("blocks")).is_none_or(|set| in_set("block", set, &block.name))
        && state_matches(wanted.get("state"), &block.properties)
        && (wanted.get("nbt")).is_none_or(|nbt| nbt_matches(nbt, block.entity.as_ref()))
        && !wanted.contains_key("components")
        && !wanted.contains_key("predicates")
}

/// The block at `pos`, `None` in a chunk that is not loaded.
pub(super) fn block_at(
    world: &super::anvil::AnvilChunkSource,
    [x, y, z]: [i32; 3],
) -> Option<BlockFacts> {
    let state = u16::try_from(world.block(x, y, z)?).ok()?;
    let (name, properties) = ferrite_data::blocks::state(state)?;
    Some(BlockFacts {
        name: normalized(name),
        properties: (properties.iter())
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect(),
        entity: world.block_entity(x, y, z).map(|entity| entity.data),
    })
}

/// `LocationPredicate.matches`.
fn location_matches(wanted: &Value, at: [f64; 3], context: &Context) -> bool {
    let Some(wanted) = wanted.as_object() else {
        return false;
    };
    let pos = at.map(|axis| axis.floor() as i32);
    let [x, y, z] = pos;
    let world = context.world.as_deref();
    let loaded = || world.filter(|world| world.block(x, y, z).is_some());
    let block = || loaded().and_then(|world| block_at(world, pos));
    wanted.iter().all(|(field, wanted)| match field.as_str() {
        "position" => {
            (["x", "y", "z"].iter().zip(at)).all(|(axis, value)| within(wanted.get(axis), value))
        }
        "dimension" => wanted.as_str().map(normalized).as_deref() == Some(context.dimension.key()),
        "biomes" => (loaded())
            .and_then(|world| world.biome_name(x, y, z))
            .is_some_and(|biome| match wanted.as_str() {
                Some(tag) if tag.starts_with('#') => {
                    super::commands_server::biome_tag_members(tag, 0).contains(&biome)
                }
                _ => in_set("worldgen/biome", wanted, &biome),
            }),
        "structures" => loaded().is_some_and(|world| {
            let named = match wanted {
                Value::String(tag) if tag.starts_with('#') => {
                    match super::block_tags::members_of("worldgen/structure", tag) {
                        Some(members) => members.iter().cloned().collect(),
                        None => Vec::new(),
                    }
                }
                Value::Array(many) => many
                    .iter()
                    .filter_map(Value::as_str)
                    .map(normalized)
                    .collect(),
                one => one.as_str().map(normalized).into_iter().collect(),
            };
            named
                .iter()
                .any(|id| matches!(world.structure_at(id, x, y, z), Some(Ok(true))))
        }),
        "smokey" => loaded().is_some_and(|world| {
            let smokey = (1..=5).any(|down| {
                block_at(world, [x, y - down, z]).is_some_and(|block| {
                    ferrite_data::tags::contains("block", "campfires", short(&block.name))
                        && block.properties.contains(&("lit".into(), "true".into()))
                })
            });
            wanted.as_bool() == Some(smokey)
        }),
        "light" => (loaded())
            .and_then(|world| world.local_brightness(x, y, z))
            .is_some_and(|light| within(wanted.get("light"), f64::from(light))),
        "block" => (wanted.as_object().zip(block()))
            .is_some_and(|(wanted, block)| block_matches(wanted, &block)),
        "fluid" => loaded()
            .is_some_and(|world| fluid_matches(wanted, world.block(x, y, z).and_then(fluid_of))),
        "can_see_sky" => loaded().is_some_and(|world| {
            let sees = world.sky_light(x, y, z).is_some_and(|light| light >= 15);
            wanted.as_bool() == Some(sees)
        }),
        _ => false,
    })
}

/// The fluid of a block state: whether it is water, its amount and whether it falls.
fn fluid_of(state: u32) -> Option<(bool, u8, bool)> {
    use ferrite_data::block_props::{FluidKind, get};
    let (kind, amount, falling) = get(u16::try_from(state).ok()?).fluid?;
    Some((kind == FluidKind::Water, amount, falling))
}

/// `FluidPredicate`.
fn fluid_matches(wanted: &Value, fluid: Option<(bool, u8, bool)>) -> bool {
    let (name, properties) = match fluid {
        None => ("minecraft:empty", Vec::new()),
        Some((water, amount, falling)) => {
            let source = amount == 8 && !falling;
            let mut properties = vec![("falling".to_owned(), falling.to_string())];
            if !source {
                properties.push(("level".to_owned(), amount.to_string()));
            }
            let name = match (water, source) {
                (true, true) => "minecraft:water",
                (true, false) => "minecraft:flowing_water",
                (false, true) => "minecraft:lava",
                (false, false) => "minecraft:flowing_lava",
            };
            (name, properties)
        }
    };
    (wanted.get("fluids")).is_none_or(|set| in_set("fluid", set, name))
        && state_matches(wanted.get("state"), &properties)
}

/// `EntityPredicate.matches`: every part holds.
pub(super) fn entity_matches(
    wanted: &Value,
    entity: &EntityFacts,
    context: &Context,
    depth: u8,
) -> bool {
    let Some(parts) = wanted.as_object().filter(|_| depth <= DEEPEST) else {
        return false;
    };
    parts
        .iter()
        .all(|(name, wanted)| part_matches(short(name), wanted, entity, context, depth))
}

fn part_matches(
    name: &str,
    wanted: &Value,
    entity: &EntityFacts,
    context: &Context,
    depth: u8,
) -> bool {
    let is = |key: &str, there: bool| wanted[key].as_bool().is_none_or(|wanted| wanted == there);
    // `Entity.getOnPos`.
    let below = |offset: f64| {
        let [x, y, z] = entity.pos;
        [x.floor() + 0.5, (y - offset).floor() + 0.5, z.floor() + 0.5]
    };
    let other = |uuid: Uuid| {
        let facts = context.game().and_then(|game| EntityFacts::of(&game, uuid));
        facts.is_some_and(|facts| entity_matches(wanted, &facts, context, depth + 1))
    };
    let item = |wanted: &Value, stack: &ferrite_item::ItemStack| {
        ferrite_loot::json_to_tag(wanted).is_some_and(|wanted| item_match::item(&wanted, stack))
    };
    match name {
        "entity_type" => in_set("entity_type", wanted, &entity.kind),
        "location" => location_matches(wanted, entity.pos, context),
        "stepping_on" => {
            on_ground(entity) && location_matches(wanted, below(f64::from(1.0e-5_f32)), context)
        }
        "movement_affected_by" => {
            location_matches(wanted, below(f64::from(0.500_001_f32)), context)
        }
        "distance" => context.origin.is_some_and(|origin| {
            let apart = [0, 1, 2].map(|axis| f64::from((origin[axis] - entity.pos[axis]) as f32));
            let [x, y, z] = apart;
            within(wanted.get("x"), x.abs())
                && within(wanted.get("y"), y.abs())
                && within(wanted.get("z"), z.abs())
                && within(wanted.get("horizontal"), x.hypot(z))
                && within(wanted.get("absolute"), (x * x + y * y + z * z).sqrt())
        }),
        "movement" => {
            let [x, y, z] = movement(entity).map(|axis| axis * 20.0);
            let fallen = match &entity.player {
                Some(player) => f64::from(player.stance.fall_distance),
                None => (entity.number("fall_distance"))
                    .or_else(|| entity.number("FallDistance"))
                    .unwrap_or(0.0),
            };
            within(wanted.get("x"), x)
                && within(wanted.get("y"), y)
                && within(wanted.get("z"), z)
                && within(wanted.get("speed"), (x * x + y * y + z * z).sqrt())
                && within(wanted.get("horizontal_speed"), x.hypot(z))
                && within(wanted.get("vertical_speed"), y.abs())
                && within(wanted.get("fall_distance"), fallen)
        }
        "effects" => wanted.as_object().is_some_and(|wanted| {
            wanted.iter().all(|(id, wanted)| {
                let id = normalized(id);
                (list(&entity.nbt, "active_effects").iter())
                    .find(|effect| matches!(effect.get("id"), Some(Tag::String(there)) if *there == id))
                    .is_some_and(|effect| {
                        let at = |key: &str, default: f64| {
                            effect.get(key).and_then(number).unwrap_or(default)
                        };
                        let is = |key: &str, there: bool| {
                            wanted[key].as_bool().is_none_or(|wanted| wanted == there)
                        };
                        within(wanted.get("amplifier"), at("amplifier", 0.0))
                            && within(wanted.get("duration"), at("duration", 0.0))
                            && is("ambient", at("ambient", 0.0) != 0.0)
                            && is("visible", at("show_particles", 1.0) != 0.0)
                    })
            })
        }),
        "nbt" => nbt_matches(wanted, Some(&entity.nbt)),
        "flags" => flags_match(&is, entity, context),
        "equipment" => {
            let slots = [
                ("head", "armor.head"),
                ("chest", "armor.chest"),
                ("legs", "armor.legs"),
                ("feet", "armor.feet"),
                ("body", "armor.body"),
                ("mainhand", "weapon.mainhand"),
                ("offhand", "weapon.offhand"),
            ];
            is_living(entity)
                && slots.iter().all(|(field, slot)| {
                    (wanted.get(field)).is_none_or(|wanted| {
                        let stack = super::entity_slots::single(slot).and_then(|id| entity.slot(id));
                        item(wanted, &stack.unwrap_or_else(ferrite_item::ItemStack::empty))
                    })
                })
        }
        "slots" => wanted.as_object().is_some_and(|slots| {
            slots.iter().all(|(range, wanted)| {
                let ids = super::entity_slots::ids(range).unwrap_or_default();
                (ids.into_iter())
                    .filter_map(|id| entity.slot(id))
                    .any(|stack| item(wanted, &stack))
            })
        }),
        "periodic_tick" => {
            let ticks = entity.number("TickCount").unwrap_or(0.0) as i64;
            wanted.as_i64().is_some_and(|every| every > 0 && ticks % every == 0)
        }
        "vehicle" => super::ride::vehicle_of(entity.uuid).is_some_and(other),
        "passenger" => (super::ride::passengers_of(entity.uuid).into_iter()).any(other),
        "targeted_entity" => entity.target.is_some_and(other),
        "team" => entity.team.is_some() && wanted.as_str() == entity.team.as_deref(),
        "entity_tags" => {
            let tags = match entity.nbt.get("Tags") {
                Some(Tag::List(ferrite_nbt::List::String(tags))) => tags.as_slice(),
                _ => &[],
            };
            let has = |tag: &Value| tag.as_str().is_some_and(|tag| tags.iter().any(|t| t == tag));
            let named = |key: &str| wanted[key].as_array();
            named("any_of").is_none_or(|any| any.iter().any(has))
                && named("none_of").is_none_or(|none| !none.iter().any(has))
                && named("all_of").is_none_or(|all| all.iter().all(has))
        }
        "components" => wanted.as_object().is_some_and(|wanted| {
            (wanted.iter()).all(|(name, wanted)| component_matches(short(name), wanted, entity))
        }),
        "type_specific/sheep" => {
            entity.kind == "minecraft:sheep" && is("sheared", entity.is_set("Sheared"))
        }
        "type_specific/cube_mob" => {
            // The size is saved one lower.
            (entity.number("Size"))
                .is_some_and(|size| within(wanted.get("size"), size + 1.0))
        }
        "type_specific/raider" => {
            let captain = entity.is_set("PatrolLeader");
            let raider = ferrite_data::tags::contains("entity_type", "raiders", short(&entity.kind));
            raider
                && entity.nbt.contains_key("RaidId")
                    == wanted["has_raid"].as_bool().unwrap_or(false)
                && captain == wanted["is_captain"].as_bool().unwrap_or(false)
        }
        "type_specific/player" => player_matches(wanted, entity, context),
        "type_specific/fishing_hook" => wanted.get("in_open_water").is_none(),
        _ => false,
    }
}

fn is_living(entity: &EntityFacts) -> bool {
    entity.player.is_some() || entity.nbt.contains_key("Health")
}

fn on_ground(entity: &EntityFacts) -> bool {
    match &entity.player {
        Some(player) => player.stance.on_ground,
        None => entity.is_set("OnGround"),
    }
}

/// `Entity.getKnownMovement`.
fn movement(entity: &EntityFacts) -> [f64; 3] {
    if let Some(player) = &entity.player {
        MOVEMENT_WANTED.store(true, std::sync::atomic::Ordering::Relaxed);
        return player.stance.moved;
    }
    match entity.nbt.get("Motion") {
        Some(Tag::List(ferrite_nbt::List::Double(motion))) => {
            <[f64; 3]>::try_from(motion.as_slice()).unwrap_or_default()
        }
        _ => [0.0; 3],
    }
}

fn list<'a>(nbt: &'a Compound, key: &str) -> &'a [Compound] {
    match nbt.get(key) {
        Some(Tag::List(ferrite_nbt::List::Compound(list))) => list,
        _ => &[],
    }
}

/// `EntityFlagsPredicate.matches`.
fn flags_match(is: &dyn Fn(&str, bool) -> bool, entity: &EntityFacts, context: &Context) -> bool {
    let stance = (entity.player.as_ref()).map_or_else(Stance::default, |player| player.stance);
    let gliding = stance.gliding || entity.is_set("FallFlying");
    let baby = entity.is_set("IsBaby") || entity.number("Age").is_some_and(|age| age < 0.0);
    let in_water = || {
        let [x, y, z] = entity.pos.map(|axis| axis.floor() as i32);
        (context.world.as_ref())
            .and_then(|world| world.block(x, y, z))
            .and_then(fluid_of)
            .is_some_and(|(water, ..)| water)
    };
    is("is_on_ground", on_ground(entity))
        && is("is_on_fire", entity.number("Fire").unwrap_or(0.0) > 0.0)
        && is("is_sneaking", stance.sneaking)
        && is("is_sprinting", stance.sprinting)
        && is("is_swimming", stance.swimming)
        && is("is_flying", gliding || stance.flying)
        && is("is_fall_flying", gliding)
        && (!is_living(entity) || is("is_baby", baby))
        // Asked last: only this one looks at the world.
        && (is("is_in_water", true) && is("is_in_water", false) || is("is_in_water", in_water()))
}

/// The component `name` of an entity is exactly `wanted`.
fn component_matches(name: &str, wanted: &Value, entity: &EntityFacts) -> bool {
    let field = match name {
        "custom_name" => "CustomName",
        "custom_data" => "data",
        "sheep/color" => {
            let color = entity.number("Color").unwrap_or(0.0) as i32;
            let color = usize::try_from(color).ok();
            let color = color.and_then(|color| super::entity_layout::DYES.get(color).copied());
            return entity.kind == "minecraft:sheep" && wanted.as_str() == color;
        }
        _ => match name.split_once('/') {
            Some((kind, "variant")) if short(&entity.kind) == kind => {
                if entity.nbt.contains_key("variant") {
                    "variant"
                } else {
                    "Type"
                }
            }
            _ => return false,
        },
    };
    let Some(there) = entity.nbt.get(field) else {
        return false;
    };
    match (tag_to_json(there), wanted) {
        (Value::String(there), Value::String(wanted)) if field != "CustomName" => {
            normalized(&there) == normalized(wanted)
        }
        (there, wanted) => there == *wanted,
    }
}

/// `PlayerPredicate.matches`; statistics, looks and inputs are not known here.
fn player_matches(wanted: &Value, entity: &EntityFacts, context: &Context) -> bool {
    let (Some(player), Some(fields)) = (&entity.player, wanted.as_object()) else {
        return false;
    };
    let at = |key: &str| entity.number(key).unwrap_or(0.0);
    fields.iter().all(|(field, wanted)| match field.as_str() {
        "level" => within(Some(wanted), at("XpLevel")),
        "food" => {
            within(wanted.get("level"), at("foodLevel"))
                && within(wanted.get("saturation"), at("foodSaturationLevel"))
        }
        "gamemode" => {
            let mode = match player.game_mode {
                0 => "survival",
                1 => "creative",
                2 => "adventure",
                _ => "spectator",
            };
            wanted
                .as_array()
                .is_some_and(|modes| modes.iter().any(|m| m.as_str() == Some(mode)))
        }
        "advancements" => {
            let done = (context.game())
                .and_then(|game| game.more.advancements.get(&entity.uuid).cloned())
                .unwrap_or_default();
            wanted.as_object().is_some_and(|wanted| {
                wanted.iter().all(|(id, wanted)| {
                    let id = normalized(id);
                    let finished = super::advancement_packets::finished(&id, &done);
                    match wanted {
                        // One criterion after the other.
                        Value::Object(criteria) => criteria.iter().all(|(name, wanted)| {
                            let done = done.contains(&format!("{id}#{name}"));
                            wanted.as_bool() == Some(done)
                        }),
                        wanted => finished.is_some() && wanted.as_bool() == finished,
                    }
                })
            })
        }
        "recipes" => {
            let known = (context.game())
                .and_then(|game| game.more.recipes.get(&entity.uuid).cloned())
                .unwrap_or_default();
            wanted.as_object().is_some_and(|wanted| {
                wanted
                    .iter()
                    .all(|(id, wanted)| wanted.as_bool() == Some(known.contains(&normalized(id))))
            })
        }
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn cow() -> EntityFacts {
        let Ok(Tag::Compound(nbt)) = ferrite_nbt::snbt::parse(
            "{Health:5f,OnGround:1b,Fire:-1s,Age:-20,Motion:[0.0d,0.5d,0.0d],Tags:[\"a\",\"b\"],\
             TickCount:40,active_effects:[{id:\"minecraft:speed\",amplifier:1b,duration:30}],\
             equipment:{mainhand:{id:\"minecraft:stick\",count:2}}}",
        ) else {
            panic!("not a compound")
        };
        EntityFacts {
            kind: "minecraft:cow".into(),
            pos: [1.5, 64.0, 2.5],
            team: Some("red".into()),
            nbt,
            ..EntityFacts::default()
        }
    }

    fn holds(predicate: Value) -> bool {
        let context = Context {
            origin: Some([1.5, 64.0, 5.5]),
            ..Context::default()
        };
        entity_matches(&predicate, &cow(), &context, 0)
    }

    #[test]
    fn the_parts_of_an_entity_predicate_read_its_data() {
        for (predicate, expected) in [
            (
                json!({"minecraft:entity_type": ["minecraft:pig", "minecraft:cow"]}),
                true,
            ),
            (json!({"entity_type": "pig"}), false),
            (
                json!({"flags": {"is_baby": true, "is_on_ground": true}}),
                true,
            ),
            (json!({"flags": {"is_on_fire": true}}), false),
            (json!({"flags": {"is_in_water": false}}), true),
            (json!({"movement": {"vertical_speed": 10.0}}), true),
            (json!({"movement": {"horizontal_speed": {"min": 1}}}), false),
            (json!({"effects": {"speed": {"amplifier": 1}}}), true),
            (json!({"effects": {"speed": {"amplifier": 0}}}), false),
            (json!({"effects": {"poison": {}}}), false),
            (
                json!({"equipment": {"mainhand": {"items": "minecraft:stick"}}}),
                true,
            ),
            (json!({"equipment": {"mainhand": {"count": 1}}}), false),
            (
                json!({"slots": {"weapon.*": {"items": "minecraft:stick"}}}),
                true,
            ),
            (json!({"distance": {"absolute": {"max": 3.0}}}), true),
            (json!({"distance": {"z": {"max": 2.0}}}), false),
            (
                json!({"entity_tags": {"all_of": ["a", "b"], "none_of": ["c"]}}),
                true,
            ),
            (json!({"entity_tags": {"any_of": ["c"]}}), false),
            (json!({"team": "red"}), true),
            (json!({"team": "blue"}), false),
            (json!({"periodic_tick": 20}), true),
            (json!({"periodic_tick": 7}), false),
            (json!({"nbt": "{Health:5f}"}), true),
            (json!({"nbt": {"Age": -19}}), false),
            (json!({"location": {"position": {"y": {"min": 60}}}}), true),
            (json!({"type_specific/player": {}}), false),
            (json!({"nope": {}}), false),
        ] {
            assert_eq!(holds(predicate.clone()), expected, "{predicate}");
        }
    }

    #[test]
    fn players_are_matched_by_what_they_do() {
        let player = EntityFacts {
            kind: "minecraft:player".into(),
            player: Some(PlayerFacts {
                stance: Stance {
                    sneaking: true,
                    ..Stance::default()
                },
                game_mode: 1,
                items: Vec::new(),
            }),
            ..EntityFacts::default()
        };
        let holds = |wanted: Value| entity_matches(&wanted, &player, &Context::default(), 0);
        assert!(holds(
            json!({"flags": {"is_sneaking": true, "is_sprinting": false}})
        ));
        assert!(holds(
            json!({"type_specific/player": {"gamemode": ["creative"]}})
        ));
        assert!(!holds(
            json!({"type_specific/player": {"gamemode": ["survival"]}})
        ));
    }

    #[test]
    fn conditions_read_the_game() {
        let mut game = GameState::new(0, 0, 10);
        game.clock_time = 25_000;
        game.rain_level = 1.0;
        game.scores.insert(("#x".into(), "o".into()), 5);
        let context = Context {
            state: Some(Arc::new(Mutex::new(game))),
            this_entity: Some(EntityFacts {
                score_name: "#x".into(),
                ..EntityFacts::default()
            }),
            origin: Some([0.0, 70.0, 0.0]),
            ..Context::default()
        };
        for (wanted, expected) in [
            (
                json!({"type": "time_check", "clock": "overworld", "period": 24000, "value": {"max": 2000}}),
                true,
            ),
            (
                json!({"type": "time_check", "clock": "overworld", "value": {"max": 2000}}),
                false,
            ),
            (
                json!({"type": "weather_check", "raining": true, "thundering": false}),
                true,
            ),
            (
                json!({"type": "entity_scores", "entity": "this", "scores": {"o": {"min": 5}}}),
                true,
            ),
            (
                json!({"type": "entity_scores", "entity": "this", "scores": {"p": 5}}),
                false,
            ),
            (
                json!({"type": "int_value_check", "value": 3, "test": {"min": 1, "max": 3}}),
                true,
            ),
            (
                json!({"type": "float_value_check", "value": 0.5, "test": 0.25}),
                false,
            ),
            (
                json!({"type": "location_check", "offsetY": 10, "predicate": {"position": {"y": 80}}}),
                true,
            ),
            (json!({"type": "random_chance", "chance": 1.0}), true),
            (json!({"type": "random_chance", "chance": 0.0}), false),
            (
                json!({"type": "value_check", "value": 1, "range": 1}),
                false,
            ),
        ] {
            assert_eq!(condition(&wanted, &context, 0), expected, "{wanted}");
        }
    }
}
