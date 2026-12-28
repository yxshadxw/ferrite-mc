//! `/compute`, `/waypoint` and `/ride`.
//!
//! `/compute` evaluates the context int/float providers of the extracted vanilla data
//! (`context_int_provider`, `context_float_provider`, `predicate`). `/waypoint` keeps color and
//! style per entity in [`super::commands_more::MoreState`]; [`super::waypoints`] sends them.
//! `/ride` mounts a rider on a vehicle or dismounts it through [`super::ride`], and reports the
//! vanilla `commands.ride.*` messages (`CommandRuntime::run_ride` in `game/mod.rs`).

use std::path::Path;

use ferrite_command::{
    ArgumentType, ArgumentValue, CommandContext, CommandDispatcher, CommandError, NodeBuilder,
    argument, literal,
};
use serde_json::Value;

use super::commands::{Action, Feedback, Source, entity, failure, send};

fn namespaced(raw: &str) -> String {
    if raw.contains(':') {
        raw.to_owned()
    } else {
        format!("minecraft:{raw}")
    }
}

fn data_file(kind: &str, id: &str) -> Option<Value> {
    let id = id.strip_prefix("minecraft:").unwrap_or(id);
    if id.contains("..") {
        return None;
    }
    let path = ferrite_protocol::vanilla_generated_dir(Some(Path::new(env!("CARGO_MANIFEST_DIR"))))
        .join("data/minecraft")
        .join(kind)
        .join(format!("{id}.json"));
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
}

/// What a provider can look at about an entity: its type, position and dimension. The command
/// entity snapshot carries nothing else (no health, equipment or flags), so predicates that ask
/// for more never match.
#[derive(Clone, Debug, PartialEq)]
pub struct EntityFacts {
    /// Entity type id (`minecraft:pig`), `minecraft:player` for a player.
    pub kind: String,
    pub pos: [f64; 3],
    /// Dimension id (`minecraft:overworld`).
    pub dimension: String,
    /// A mob's current health (the NBT `Health` a `minecraft:nbt` predicate can match).
    pub health: Option<f32>,
}

/// What a provider can look at: the block it is evaluated for, if any, and the entity of the
/// `entity` source (vanilla's `TARGET_ENTITY`) or the executing entity of the `default` source
/// (`THIS_ENTITY`).
#[derive(Default, Clone)]
pub struct Context {
    pub block: Option<(String, Vec<(String, String)>)>,
    pub target_entity: Option<EntityFacts>,
    pub this_entity: Option<EntityFacts>,
}

fn in_range(range: &Value, value: f64) -> bool {
    match range {
        Value::Number(exact) => exact.as_f64() == Some(value),
        Value::Object(bounds) => {
            bounds
                .get("min")
                .and_then(Value::as_f64)
                .is_none_or(|min| value >= min)
                && bounds
                    .get("max")
                    .and_then(Value::as_f64)
                    .is_none_or(|max| value <= max)
        }
        _ => false,
    }
}

/// `entity_properties`: the `minecraft:entity_type` and `minecraft:location` (position and
/// dimension) entries are evaluated; any other entry fails because the data is not there.
fn entity_matches(facts: &EntityFacts, predicate: &Value) -> bool {
    let Some(entries) = predicate.as_object() else {
        return false;
    };
    entries.iter().all(|(key, wanted)| match key.as_str() {
        "minecraft:entity_type" => {
            let one = |name: &str| match name.strip_prefix('#') {
                Some(tag) => ferrite_data::tags::contains(
                    "entity_type",
                    tag.strip_prefix("minecraft:").unwrap_or(tag),
                    facts.kind.strip_prefix("minecraft:").unwrap_or(&facts.kind),
                ),
                None => namespaced(name) == facts.kind,
            };
            match wanted {
                Value::String(name) => one(name),
                Value::Array(names) => names.iter().filter_map(Value::as_str).any(one),
                _ => false,
            }
        }
        // `NbtPredicate`: the SNBT (a string, or a compound) must be contained in the entity's
        // data. Only the fields the command view has are there: `id`, `Pos` and `Health` (mobs).
        "minecraft:nbt" => {
            let expected = match wanted {
                Value::String(text) => ferrite_nbt::snbt::parse(text).ok(),
                _ => None,
            };
            expected.is_some_and(|expected| {
                super::selectors::nbt_matches(&expected, &entity_nbt(facts))
            })
        }
        "minecraft:location" => wanted.as_object().is_some_and(|location| {
            location.iter().all(|(field, value)| match field.as_str() {
                "dimension" => value.as_str().map(namespaced).as_deref() == Some(&facts.dimension),
                "position" => value.as_object().is_some_and(|axes| {
                    axes.iter().all(|(axis, range)| match axis.as_str() {
                        "x" => in_range(range, facts.pos[0]),
                        "y" => in_range(range, facts.pos[1]),
                        "z" => in_range(range, facts.pos[2]),
                        _ => false,
                    })
                }),
                _ => false,
            })
        }),
        _ => false,
    })
}

/// The NBT a `minecraft:nbt` entity predicate is matched against.
fn entity_nbt(facts: &EntityFacts) -> ferrite_nbt::Tag {
    use ferrite_nbt::{Compound, List, Tag};
    let mut nbt = Compound::new();
    nbt.insert("id".into(), Tag::String(facts.kind.clone()));
    nbt.insert("Pos".into(), Tag::List(List::Double(facts.pos.to_vec())));
    if let Some(health) = facts.health {
        nbt.insert("Health".into(), Tag::Float(health));
    }
    Tag::Compound(nbt)
}

fn blocks_match(blocks: &Value, name: &str) -> bool {
    match blocks {
        Value::String(one) => match one.strip_prefix('#') {
            Some(tag) => ferrite_data::tags::contains(
                "block",
                tag.strip_prefix("minecraft:").unwrap_or(tag),
                name.strip_prefix("minecraft:").unwrap_or(name),
            ),
            None => namespaced(one) == name,
        },
        Value::Array(many) => many.iter().any(|b| blocks_match(b, name)),
        _ => false,
    }
}

/// Evaluates the predicate `id` for `/execute if|unless predicate`. Datapack predicates win over
/// the extracted vanilla ones; `None` means no pack and no vanilla data defines it.
/// Condition types outside the supported set (`match_block`, `block_state_property`,
/// `entity_properties`, `location_check`, `value_check`, `reference`, `inverted`, `all_of`,
/// `any_of`) evaluate false, like a context that lacks the data they need.
pub(super) fn evaluate_predicate(
    store: &super::functions::FunctionStore,
    id: &str,
    ctx: &Context,
) -> Option<bool> {
    let id = namespaced(id);
    let value = store
        .predicate(&id)
        .cloned()
        .or_else(|| data_file("predicate", &id))?;
    Some(condition(&value, ctx, 0))
}

/// A predicate written out in the command.
pub(super) fn evaluate_inline(text: &str, ctx: &Context) -> Result<bool, String> {
    let tag = ferrite_nbt::snbt::parse(text).map_err(|error| error.message().to_owned())?;
    if let ferrite_nbt::Tag::Compound(map) = &tag {
        super::particle_options::typed(map, "minecraft:loot_condition_type")?;
    }
    Ok(condition(&tag_to_json(&tag), ctx, 0))
}

fn condition(value: &Value, ctx: &Context, depth: u8) -> bool {
    if depth > 16 {
        return false;
    }
    if let Some(id) = value.as_str() {
        return data_file("predicate", id).is_some_and(|v| condition(&v, ctx, depth + 1));
    }
    if let Some(list) = value.as_array() {
        return list.iter().all(|t| condition(t, ctx, depth + 1));
    }
    let kind = value.get("type").and_then(Value::as_str).map(namespaced);
    match kind.as_deref() {
        Some("minecraft:match_block") => {
            let Some((name, props)) = &ctx.block else {
                return false;
            };
            blocks_match(&value["blocks"], name)
                && value["state"].as_object().is_none_or(|wanted| {
                    wanted.iter().all(|(k, v)| {
                        props
                            .iter()
                            .any(|(pk, pv)| pk == k && Some(pv.as_str()) == v.as_str())
                    })
                })
        }
        Some("minecraft:block_state_property") => {
            let Some((name, props)) = &ctx.block else {
                return false;
            };
            value["block"]
                .as_str()
                .is_some_and(|b| namespaced(b) == *name)
                && value["properties"].as_object().is_none_or(|wanted| {
                    wanted.iter().all(|(k, v)| {
                        props
                            .iter()
                            .any(|(pk, pv)| pk == k && Some(pv.as_str()) == v.as_str())
                    })
                })
        }
        Some("minecraft:entity_properties") => {
            let facts = match value["entity"].as_str() {
                Some("this") => ctx.this_entity.as_ref(),
                Some("target_entity") => ctx.target_entity.as_ref(),
                _ => None,
            };
            facts.is_some_and(|facts| entity_matches(facts, &value["predicate"]))
        }
        Some("minecraft:location_check") => {
            let Some(predicate) = value.get("predicate").and_then(Value::as_object) else {
                return false;
            };
            predicate
                .iter()
                .all(|(field, expected)| match field.as_str() {
                    "dimension" => ctx.this_entity.as_ref().is_some_and(|facts| {
                        expected.as_str().map(namespaced).as_deref() == Some(&facts.dimension)
                    }),
                    "position" => ctx.this_entity.as_ref().is_some_and(|facts| {
                        expected.as_object().is_some_and(|axes| {
                            axes.iter().all(|(axis, range)| match axis.as_str() {
                                "x" => in_range(range, facts.pos[0]),
                                "y" => in_range(range, facts.pos[1]),
                                "z" => in_range(range, facts.pos[2]),
                                _ => false,
                            })
                        })
                    }),
                    "block" => ctx.block.as_ref().is_some_and(|(name, props)| {
                        expected.as_object().is_some_and(|b| {
                            b.get("blocks")
                                .is_none_or(|blocks| blocks_match(blocks, name))
                                && b.get("state")
                                    .and_then(Value::as_object)
                                    .is_none_or(|wanted| {
                                        wanted.iter().all(|(k, v)| {
                                            props.iter().any(|(pk, pv)| {
                                                pk == k && Some(pv.as_str()) == v.as_str()
                                            })
                                        })
                                    })
                        })
                    }),
                    _ => false,
                })
        }
        Some("minecraft:value_check") => {
            let val = value["value"]
                .as_f64()
                .or_else(|| value["value"]["value"].as_f64());
            val.is_some_and(|v| in_range(&value["range"], v))
        }
        Some("minecraft:random_chance") => {
            let Some(chance) = value["chance"]
                .as_f64()
                .or_else(|| value["chance"]["value"].as_f64())
            else {
                return false;
            };
            if chance <= 0.0 {
                return false;
            }
            if chance >= 1.0 {
                return true;
            }
            let bits = std::hash::BuildHasher::hash_one(
                &std::collections::hash_map::RandomState::new(),
                depth,
            );
            let roll = ((bits >> 11) as f64) / ((1u64 << 53) as f64);
            roll < chance
        }
        Some("minecraft:reference") => value["name"]
            .as_str()
            .and_then(|id| data_file("predicate", id))
            .is_some_and(|v| condition(&v, ctx, depth + 1)),
        Some("minecraft:inverted") => !condition(&value["term"], ctx, depth + 1),
        Some("minecraft:all_of") => value["terms"]
            .as_array()
            .is_some_and(|terms| terms.iter().all(|t| condition(t, ctx, depth + 1))),
        Some("minecraft:any_of") => value["terms"]
            .as_array()
            .is_some_and(|terms| terms.iter().any(|t| condition(t, ctx, depth + 1))),
        _ => false,
    }
}

/// Evaluates a provider JSON value; `kind` is `context_int_provider` or `context_float_provider`.
pub fn evaluate(
    value: &Value,
    kind: &str,
    ctx: &Context,
    rng: &mut dyn FnMut(u64) -> u64,
    depth: u8,
) -> Option<f64> {
    if depth > 16 {
        return None;
    }
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(id) => {
            let inner = data_file(kind, id)?;
            evaluate(&inner, kind, ctx, rng, depth + 1)
        }
        Value::Object(_) => match value["type"].as_str()? {
            "minecraft:conditional" => {
                let branch = if condition(&value["condition"], ctx, 0) {
                    &value["on_true"]
                } else {
                    &value["on_false"]
                };
                evaluate(branch, kind, ctx, rng, depth + 1)
            }
            "minecraft:div" => {
                let left = evaluate(&value["left"], kind, ctx, rng, depth + 1)?;
                let right = evaluate(&value["right"], kind, ctx, rng, depth + 1)?;
                Some(if right == 0.0 { 0.0 } else { left / right })
            }
            "minecraft:number_dispatcher" => {
                for case in value["cases"].as_array().into_iter().flatten() {
                    if condition(&case["condition"], ctx, 0) {
                        return evaluate(&case["value"], kind, ctx, rng, depth + 1);
                    }
                }
                evaluate(&value["default"], kind, ctx, rng, depth + 1)
            }
            "minecraft:weighted_list" => {
                let entries = value["distribution"].as_array()?;
                let total: u64 = entries.iter().filter_map(|e| e["weight"].as_u64()).sum();
                if total == 0 {
                    return None;
                }
                let mut roll = rng(total);
                for entry in entries {
                    let weight = entry["weight"].as_u64().unwrap_or(0);
                    if roll < weight {
                        return evaluate(&entry["data"], kind, ctx, rng, depth + 1);
                    }
                    roll -= weight;
                }
                None
            }
            "minecraft:constant" => evaluate(&value["value"], kind, ctx, rng, depth + 1),
            _ => None,
        },
        _ => None,
    }
}

fn facts_of(entity: &super::selectors::SelectedEntity) -> EntityFacts {
    EntityFacts {
        kind: entity
            .kind
            .map_or("minecraft:player", |kind| {
                ferrite_data::entity_props::get(kind).key
            })
            .to_owned(),
        pos: entity.pos,
        dimension: entity.dimension.key().to_owned(),
        health: entity.health,
    }
}

/// A provider argument as the JSON the evaluator reads: a registry id (`minecraft:brewing/x`)
/// or an inline SNBT/JSON compound.
fn provider_json(raw: &str, kind: &str) -> Result<Value, CommandError> {
    let raw = raw.trim();
    // A bare number is a constant provider (an int provider takes whole numbers only).
    if kind == "context_int_provider"
        && let Ok(value) = raw.parse::<i64>()
    {
        return Ok(Value::from(value));
    }
    if kind == "context_float_provider"
        && let Ok(value) = raw.parse::<f64>()
        && value.is_finite()
    {
        return Ok(Value::from(value));
    }
    if raw.starts_with('{') {
        let tag = ferrite_nbt::snbt::parse(raw)
            .map_err(|error| CommandError::failed(format!("Invalid provider: {error}")))?;
        return Ok(tag_to_json(&tag));
    }
    let id = namespaced(raw);
    data_file(kind, &id).ok_or_else(|| failure("argument.id.unknown", vec![id]))
}

/// An NBT value as the JSON the data-pack codecs read. SNBT's `true` and `false` are bytes.
pub(super) fn tag_to_json(tag: &ferrite_nbt::Tag) -> Value {
    use ferrite_nbt::{List, Tag};
    fn array<T: Clone>(items: &[T], tag: impl Fn(T) -> Tag) -> Value {
        Value::Array(items.iter().map(|v| tag_to_json(&tag(v.clone()))).collect())
    }
    match tag {
        Tag::Byte(v @ 0..=1) => Value::from(*v == 1),
        Tag::Byte(v) => Value::from(*v),
        Tag::Short(v) => Value::from(*v),
        Tag::Int(v) => Value::from(*v),
        Tag::Long(v) => Value::from(*v),
        Tag::Float(v) => Value::from(f64::from(*v)),
        Tag::Double(v) => Value::from(*v),
        Tag::String(v) => Value::from(v.clone()),
        Tag::Compound(map) => Value::Object(
            map.iter()
                .map(|(key, value)| (key.clone(), tag_to_json(value)))
                .collect(),
        ),
        Tag::ByteArray(items) => array(items, Tag::Byte),
        Tag::IntArray(items) => array(items, Tag::Int),
        Tag::LongArray(items) => array(items, Tag::Long),
        Tag::List(list) => match list {
            List::End => Value::Array(Vec::new()),
            List::Byte(items) => array(items, Tag::Byte),
            List::Short(items) => array(items, Tag::Short),
            List::Int(items) => array(items, Tag::Int),
            List::Long(items) => array(items, Tag::Long),
            List::Float(items) => array(items, Tag::Float),
            List::Double(items) => array(items, Tag::Double),
            List::String(items) => array(items, Tag::String),
            List::Compound(items) => array(items, Tag::Compound),
            List::List(items) => array(items, Tag::List),
            List::ByteArray(items) => array(items, Tag::ByteArray),
            List::IntArray(items) => array(items, Tag::IntArray),
            List::LongArray(items) => array(items, Tag::LongArray),
        },
    }
}

/// Evaluates the provider named by `raw` (`float` picks the float registry). The error is the
/// vanilla `commands.compute.failed` when the provider has no value in this context.
pub(super) fn provider_value(
    raw: &str,
    float: bool,
    context: &Context,
) -> Result<f64, CommandError> {
    let kind = if float {
        "context_float_provider"
    } else {
        "context_int_provider"
    };
    let json = provider_json(raw, kind)?;
    let mut seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| d.as_nanos() as u64)
        | 1;
    let mut roll = move |bound: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % bound
    };
    evaluate(&json, kind, context, &mut roll, 0)
        .ok_or_else(|| failure("commands.compute.failed", vec![raw.to_owned()]))
}

pub(super) fn block_context(ctx: &CommandContext<Source>) -> Result<Context, CommandError> {
    let Some(ArgumentValue::BlockPos(coords)) = ctx.argument("computePos") else {
        return Err(CommandError::failed("missing computePos"));
    };
    let source = ctx.source();
    let origin = super::commands_world::Origin {
        pos: source.origin,
        yaw: source.yaw,
        pitch: source.pitch,
    };
    let [x, y, z] = super::commands_world::resolve(coords, &origin);
    let block = source
        .world
        .as_ref()
        .and_then(|world| world.block(x, y, z))
        .and_then(|state| u16::try_from(state).ok())
        .and_then(ferrite_data::blocks::state)
        .map(|(name, props)| {
            (
                namespaced(name),
                props
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                    .collect(),
            )
        });
    Ok(Context {
        block,
        ..Context::default()
    })
}
pub(super) fn entity_context(ctx: &CommandContext<Source>) -> Result<Context, CommandError> {
    let target = entity(ctx, "computeTarget")?;
    let source = ctx.source();
    let found = {
        let state = source.state.lock().unwrap();
        super::selectors::resolve_selection(&state, &target, source.uuid, source.origin)?
    };
    let Some(first) = found.first() else {
        return Err(CommandError::failed(
            Feedback::new("argument.entity.notfound.entity", vec![]).text,
        ));
    };
    Ok(Context {
        target_entity: Some(facts_of(first)),
        ..Context::default()
    })
}
pub(super) fn default_context(ctx: &CommandContext<Source>) -> Result<Context, CommandError> {
    // `THIS_ENTITY` is the executing entity, when it is one the command view knows.
    let source = ctx.source();
    let this_entity = source.uuid.and_then(|uuid| {
        let state = source.state.lock().unwrap();
        super::selectors::resolve_selection(
            &state,
            &ferrite_command::arguments::EntityTarget::Uuid(uuid.to_string()),
            source.uuid,
            source.origin,
        )
        .ok()
        .and_then(|found| found.first().map(facts_of))
    });
    Ok(Context {
        this_entity,
        ..Context::default()
    })
}

fn compute(
    ctx: &CommandContext<Source>,
    float: bool,
    context: Context,
) -> Result<i32, CommandError> {
    let Some(ArgumentValue::Raw(raw)) = ctx.argument("provider") else {
        return Err(CommandError::failed("missing provider"));
    };
    let value = provider_value(raw, float, &context)?;
    let scale = match ctx.argument("scale") {
        Some(ArgumentValue::Float(scale)) => f64::from(*scale),
        _ => 1.0,
    };
    let result = if float {
        (value * scale).floor() as i32
    } else {
        value as i32
    };
    let text = if float {
        format!("{value}")
    } else {
        format!("{}", value as i64)
    };
    send(
        ctx.source(),
        Action::Feedback(Feedback::new(
            "commands.compute.success",
            vec![raw.clone(), text],
        )),
    )?;
    Ok(result)
}

fn compute_tree() -> NodeBuilder<Source> {
    fn provider(float: bool) -> NodeBuilder<Source> {
        argument::<Source>(
            "provider",
            ArgumentType::opaque(if float {
                "minecraft:context_float_provider"
            } else {
                "minecraft:context_int_provider"
            }),
        )
    }
    fn branches(
        context: impl Fn(&CommandContext<Source>) -> Result<Context, CommandError>
        + Clone
        + Send
        + Sync
        + 'static,
    ) -> (NodeBuilder<Source>, NodeBuilder<Source>) {
        let float_context = context.clone();
        let float = literal::<Source>("float").then(
            provider(true)
                .executes({
                    let context = float_context.clone();
                    move |ctx| compute(ctx, true, context(ctx)?)
                })
                .then(
                    argument::<Source>("scale", ArgumentType::float())
                        .executes(move |ctx| compute(ctx, true, float_context(ctx)?)),
                ),
        );
        let integer = literal::<Source>("integer")
            .then(provider(false).executes(move |ctx| compute(ctx, false, context(ctx)?)));
        (float, integer)
    }
    let (block_float, block_int) = branches(block_context);
    let (default_float, default_int) = branches(default_context);
    let (entity_float, entity_int) = branches(entity_context);
    literal::<Source>("compute")
        .requires(|s| s.permission >= 2)
        .then(
            literal::<Source>("block").then(
                argument::<Source>("computePos", ArgumentType::BlockPos)
                    .then(block_float)
                    .then(block_int),
            ),
        )
        .then(
            literal::<Source>("default")
                .then(default_float)
                .then(default_int),
        )
        .then(
            literal::<Source>("entity").then(
                argument::<Source>("computeTarget", ArgumentType::entity())
                    .then(entity_float)
                    .then(entity_int),
            ),
        )
}

// ---------------------------------------------------------------------------------------------
// /waypoint
// ---------------------------------------------------------------------------------------------

fn waypoint_target(ctx: &CommandContext<Source>) -> Result<uuid::Uuid, CommandError> {
    let target = entity(ctx, "waypoint")?;
    let source = ctx.source();
    let game = source.state.lock().unwrap();
    let found = super::selectors::resolve_selection(&game, &target, source.uuid, source.origin)?;
    let first = found
        .first()
        .ok_or_else(|| CommandError::failed("No entity was found"))?;
    Ok(first.uuid)
}

/// The waypoints of this dimension by the names of who sends them; clicking one goes there.
fn waypoint_names(ctx: &CommandContext<Source>) -> Vec<String> {
    let dimension = ctx.source().dimension;
    let game = ctx.source().state.lock().unwrap();
    let entities = game.entities.lock().unwrap();
    let players = game.players.iter().map(|p| (p.uuid, p.pos, p.dimension));
    let extras =
        super::waypoints::non_player_transmitters(&game.more.attributes, &entities, |uuid| {
            game.players.iter().any(|p| p.uuid == *uuid)
        });
    let extras = extras
        .iter()
        .filter_map(|extra| entities.get(extra.uuid))
        .map(|entity| (entity.uuid, entity.pos, entity.dimension));
    players
        .chain(extras)
        .filter(|(_, _, at)| *at == dimension)
        .filter_map(|(uuid, pos, _)| {
            let field =
                |key: &str, value: &str| (key.to_owned(), ferrite_nbt::Tag::String(value.into()));
            let name = super::names::of(&game, &entities, uuid)?;
            let mut name = super::text_components::of_argument(&name);
            let [x, y, z] = pos.map(|v| v.floor() as i32);
            let command = format!("/execute in {} run tp @s {x} {y} {z}", dimension.key());
            let click = [
                field("action", "suggest_command"),
                field("command", &command),
            ];
            let tooltip = [field("translate", "chat.coordinates.tooltip")];
            let hover = [
                field("action", "show_text"),
                (
                    "value".to_owned(),
                    ferrite_nbt::Tag::Compound(tooltip.into_iter().collect()),
                ),
            ];
            let compound = ferrite_nbt::Tag::Compound;
            name.insert("click_event".into(), compound(click.into_iter().collect()));
            name.insert("hover_event".into(), compound(hover.into_iter().collect()));
            let icon = game.more.waypoints.get(&uuid);
            let color = icon
                .and_then(|icon| icon.color.as_deref())
                .and_then(super::waypoints::color_of)
                .map_or_else(|| "#FFFFFF".to_owned(), |color| format!("#{color:06X}"));
            name.insert("color".into(), ferrite_nbt::Tag::String(color.into()));
            Some(super::text_components::argument(name))
        })
        .collect()
}

fn waypoint_tree() -> NodeBuilder<Source> {
    fn set(
        ctx: &CommandContext<Source>,
        update: impl FnOnce(&mut super::commands_more::WaypointStyle),
        key: &'static str,
        args: Vec<String>,
    ) -> Result<i32, CommandError> {
        let uuid = waypoint_target(ctx)?;
        {
            let mut game = ctx.source().state.lock().unwrap();
            update(game.more.waypoints.entry(uuid).or_default());
            game.more.waypoints_rev = game.more.waypoints_rev.wrapping_add(1);
        }
        send(ctx.source(), Action::Feedback(Feedback::new(key, args)))?;
        Ok(0)
    }
    let color_name = |ctx: &CommandContext<Source>, key: &str| match ctx.argument(key) {
        Some(ArgumentValue::Raw(text) | ArgumentValue::String(text)) => text.clone(),
        _ => String::new(),
    };
    literal::<Source>("waypoint")
        .requires(|s| s.permission >= 2)
        .then(literal::<Source>("list").executes(|ctx| {
            let names = waypoint_names(ctx);
            let dimension = ctx.source().dimension.key().to_owned();
            let key = if names.is_empty() {
                "commands.waypoint.list.empty"
            } else {
                "commands.waypoint.list.success"
            };
            send(
                ctx.source(),
                Action::Feedback(Feedback::new(
                    key,
                    if names.is_empty() {
                        vec![dimension]
                    } else {
                        vec![
                            names.len().to_string(),
                            dimension,
                            super::names::list(names.clone()),
                        ]
                    },
                )),
            )?;
            Ok(i32::try_from(names.len()).unwrap_or(i32::MAX))
        }))
        .then(
            literal::<Source>("modify").then(
                argument::<Source>("waypoint", ArgumentType::entity())
                    .then(
                        literal::<Source>("color")
                            .then(
                                argument::<Source>(
                                    "color",
                                    ArgumentType::opaque("minecraft:team_color"),
                                )
                                .executes(move |ctx| {
                                    let color = color_name(ctx, "color");
                                    let value = color.clone();
                                    set(
                                        ctx,
                                        move |s| s.color = Some(value),
                                        "commands.waypoint.modify.color",
                                        vec![color],
                                    )
                                }),
                            )
                            .then(
                                literal::<Source>("hex").then(
                                    argument::<Source>(
                                        "color",
                                        ArgumentType::opaque("minecraft:hex_color"),
                                    )
                                    .executes(move |ctx| {
                                        let color = color_name(ctx, "color");
                                        let value = color.clone();
                                        set(
                                            ctx,
                                            move |s| s.color = Some(value),
                                            "commands.waypoint.modify.color",
                                            vec![color],
                                        )
                                    }),
                                ),
                            )
                            .then(literal::<Source>("reset").executes(|ctx| {
                                set(
                                    ctx,
                                    |s| s.color = None,
                                    "commands.waypoint.modify.color.reset",
                                    vec![],
                                )
                            })),
                    )
                    .then(
                        literal::<Source>("style")
                            .then(literal::<Source>("reset").executes(|ctx| {
                                set(
                                    ctx,
                                    |s| s.style = None,
                                    "commands.waypoint.modify.style",
                                    vec![],
                                )
                            }))
                            .then(
                                literal::<Source>("set").then(
                                    argument::<Source>("style", ArgumentType::ResourceLocation)
                                        .executes(|ctx| {
                                            let Some(ArgumentValue::ResourceLocation(id)) =
                                                ctx.argument("style")
                                            else {
                                                return Err(CommandError::failed("missing style"));
                                            };
                                            let id = namespaced(id);
                                            let value = id.clone();
                                            set(
                                                ctx,
                                                move |s| s.style = Some(value),
                                                "commands.waypoint.modify.style",
                                                vec![],
                                            )
                                        }),
                                ),
                            ),
                    ),
            ),
        )
}

// ---------------------------------------------------------------------------------------------
// /ride
// ---------------------------------------------------------------------------------------------

fn ride_tree() -> NodeBuilder<Source> {
    literal::<Source>("ride")
        .requires(|s| s.permission >= 2)
        .then(
            argument::<Source>("target", ArgumentType::entity())
                .then(literal::<Source>("dismount").executes(super::entity_ops::dismount))
                .then(
                    literal::<Source>("mount").then(
                        argument::<Source>("vehicle", ArgumentType::entity())
                            .executes(super::entity_ops::mount),
                    ),
                ),
        )
}

pub fn register(tree: &mut CommandDispatcher<Source>) {
    tree.register(compute_tree());
    tree.register(waypoint_tree());
    tree.register(ride_tree());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(json: &str, kind: &str, block: Option<&str>) -> Option<f64> {
        let ctx = Context {
            block: block.map(|name| (name.to_owned(), vec![])),
            ..Context::default()
        };
        let mut rng = |_bound: u64| 0;
        evaluate(
            &serde_json::from_str(json).unwrap(),
            kind,
            &ctx,
            &mut rng,
            0,
        )
    }

    #[test]
    fn providers_evaluate_constants_div_and_conditions() {
        let kind = "context_int_provider";
        assert_eq!(run("7", kind, None), Some(7.0));
        assert_eq!(
            run(
                r#"{"type":"minecraft:div","left":100,"right":4}"#,
                kind,
                None
            ),
            Some(25.0)
        );
        let conditional = r#"{"type":"minecraft:number_dispatcher","cases":[
            {"condition":{"type":"minecraft:match_block","blocks":["minecraft:smoker"]},"value":9}],
            "default":3}"#;
        assert_eq!(run(conditional, kind, Some("minecraft:smoker")), Some(9.0));
        assert_eq!(run(conditional, kind, Some("minecraft:stone")), Some(3.0));
        assert_eq!(run(conditional, kind, None), Some(3.0));
        let weighted =
            r#"{"type":"minecraft:weighted_list","distribution":[{"data":1,"weight":1}]}"#;
        assert_eq!(run(weighted, kind, None), Some(1.0));
    }

    /// Every provider form `/compute` and `data modify ... compute` accept, int and float.
    #[test]
    fn every_provider_form_evaluates() {
        for kind in ["context_int_provider", "context_float_provider"] {
            // constant, with and without the wrapper object
            assert_eq!(run("3", kind, None), Some(3.0));
            assert_eq!(
                run(r#"{"type":"minecraft:constant","value":4}"#, kind, None),
                Some(4.0)
            );
            // conditional on a block, with the vanilla `state` property filter
            let conditional = r#"{"type":"minecraft:conditional","condition":{
                "type":"minecraft:match_block","blocks":"minecraft:furnace","state":{"lit":"true"}},
                "on_true":10,"on_false":20}"#;
            let lit = Context {
                block: Some((
                    "minecraft:furnace".into(),
                    vec![("lit".into(), "true".into())],
                )),
                ..Context::default()
            };
            let unlit = Context {
                block: Some((
                    "minecraft:furnace".into(),
                    vec![("lit".into(), "false".into())],
                )),
                ..Context::default()
            };
            let eval = |json: &str, ctx: &Context, roll: u64| {
                let mut rng = move |bound: u64| roll % bound;
                evaluate(&serde_json::from_str(json).unwrap(), kind, ctx, &mut rng, 0)
            };
            assert_eq!(eval(conditional, &lit, 0), Some(10.0));
            assert_eq!(eval(conditional, &unlit, 0), Some(20.0));
            assert_eq!(eval(conditional, &Context::default(), 0), Some(20.0));
            // div, including vanilla-style division by zero giving 0 rather than a failure
            let div =
                |l: &str, r: &str| format!(r#"{{"type":"minecraft:div","left":{l},"right":{r}}}"#);
            assert_eq!(eval(&div("9", "3"), &lit, 0), Some(3.0));
            assert_eq!(eval(&div("1", "0"), &lit, 0), Some(0.0));
            // number_dispatcher: the first matching case wins, `default` otherwise
            let dispatcher = r#"{"type":"minecraft:number_dispatcher","cases":[
                {"condition":{"type":"minecraft:match_block","blocks":["minecraft:stone"]},"value":1},
                {"condition":{"type":"minecraft:match_block","blocks":["minecraft:furnace"]},"value":2}],
                "default":9}"#;
            assert_eq!(eval(dispatcher, &lit, 0), Some(2.0));
            assert_eq!(eval(dispatcher, &Context::default(), 0), Some(9.0));
            // weighted_list: the roll picks the entry whose weight range holds it
            let weighted = r#"{"type":"minecraft:weighted_list","distribution":[
                {"data":5,"weight":1},{"data":6,"weight":3}]}"#;
            assert_eq!(eval(weighted, &lit, 0), Some(5.0));
            assert_eq!(eval(weighted, &lit, 1), Some(6.0));
            assert_eq!(eval(weighted, &lit, 3), Some(6.0));
            let empty = r#"{"type":"minecraft:weighted_list","distribution":[]}"#;
            assert_eq!(eval(empty, &lit, 0), None);
            // inverted, all_of and any_of nest and combine
            let combined = |condition: &str| {
                format!(
                    r#"{{"type":"minecraft:conditional","condition":{condition},"on_true":1,"on_false":0}}"#
                )
            };
            let furnace = r#"{"type":"minecraft:match_block","blocks":["minecraft:furnace"]}"#;
            let stone = r#"{"type":"minecraft:match_block","blocks":["minecraft:stone"]}"#;
            let inverted = combined(&format!(
                r#"{{"type":"minecraft:inverted","term":{stone}}}"#
            ));
            assert_eq!(eval(&inverted, &lit, 0), Some(1.0));
            let all = combined(&format!(
                r#"{{"type":"minecraft:all_of","terms":[{furnace},{stone}]}}"#
            ));
            assert_eq!(eval(&all, &lit, 0), Some(0.0));
            let any = combined(&format!(
                r#"{{"type":"minecraft:any_of","terms":[{stone},{furnace}]}}"#
            ));
            assert_eq!(eval(&any, &lit, 0), Some(1.0));
            // an unknown provider type has no value (the command reports compute.failed)
            assert_eq!(eval(r#"{"type":"minecraft:nope"}"#, &lit, 0), None);
        }
    }

    #[test]
    fn provider_references_read_extracted_data() {
        // Only meaningful where `vanilla/` was extracted.
        if data_file("context_int_provider", "minecraft:cooking/time_wool").is_none() {
            return;
        }
        let value = run(
            "\"minecraft:cooking/time_wool\"",
            "context_int_provider",
            Some("minecraft:stone"),
        );
        assert!(value.is_some());
    }

    fn with_target(json: &str, target: Option<EntityFacts>) -> Option<f64> {
        let ctx = Context {
            target_entity: target,
            ..Context::default()
        };
        let mut rng = |_bound: u64| 0;
        evaluate(
            &serde_json::from_str(json).unwrap(),
            "context_int_provider",
            &ctx,
            &mut rng,
            0,
        )
    }

    fn pig(pos: [f64; 3]) -> EntityFacts {
        EntityFacts {
            kind: "minecraft:pig".to_owned(),
            pos,
            dimension: "minecraft:overworld".to_owned(),
            health: Some(10.0),
        }
    }

    #[test]
    fn the_entity_context_gives_providers_type_and_position() {
        let by_type = r#"{"type":"minecraft:conditional","condition":{
            "type":"minecraft:entity_properties","entity":"target_entity",
            "predicate":{"minecraft:entity_type":"minecraft:pig"}},"on_true":5,"on_false":1}"#;
        assert_eq!(with_target(by_type, Some(pig([0.0; 3]))), Some(5.0));
        let cow = EntityFacts {
            kind: "minecraft:cow".to_owned(),
            ..pig([0.0; 3])
        };
        assert_eq!(with_target(by_type, Some(cow)), Some(1.0));
        // Without an entity (the `default` source) the condition cannot hold.
        assert_eq!(with_target(by_type, None), Some(1.0));

        let by_height = r#"{"type":"minecraft:conditional","condition":{
            "type":"minecraft:entity_properties","entity":"target_entity",
            "predicate":{"minecraft:location":{"position":{"y":{"min":64}},
            "dimension":"minecraft:overworld"}}},"on_true":8,"on_false":2}"#;
        assert_eq!(
            with_target(by_height, Some(pig([0.0, 70.0, 0.0]))),
            Some(8.0)
        );
        assert_eq!(
            with_target(by_height, Some(pig([0.0, 10.0, 0.0]))),
            Some(2.0)
        );
        // A predicate entry this server has no data for (equipment, flags, ...) never matches.
        let by_health = r#"{"type":"minecraft:conditional","condition":{
            "type":"minecraft:entity_properties","entity":"target_entity",
            "predicate":{"minecraft:health":{"min":1}}},"on_true":1,"on_false":0}"#;
        assert_eq!(with_target(by_health, Some(pig([0.0; 3]))), Some(0.0));
        // `minecraft:nbt` sees the mob's real `Health` (vanilla `NbtPredicate`, a partial match).
        let by_nbt = |nbt: &str| {
            format!(
                r#"{{"type":"minecraft:conditional","condition":{{
            "type":"minecraft:entity_properties","entity":"target_entity",
            "predicate":{{"minecraft:nbt":"{nbt}"}}}},"on_true":1,"on_false":0}}"#
            )
        };
        assert_eq!(
            with_target(&by_nbt("{Health:10f}"), Some(pig([0.0; 3]))),
            Some(1.0)
        );
        assert_eq!(
            with_target(&by_nbt("{Health:20f}"), Some(pig([0.0; 3]))),
            Some(0.0)
        );
        let unhurt = EntityFacts {
            health: None,
            ..pig([0.0; 3])
        };
        assert_eq!(
            with_target(&by_nbt("{Health:10f}"), Some(unhurt)),
            Some(0.0)
        );
        assert_eq!(
            with_target(&by_nbt("{oops"), Some(pig([0.0; 3]))),
            Some(0.0)
        );
        // `this` only exists in the `default` source, not in the `entity` one.
        let this = by_type.replace("target_entity", "this");
        assert_eq!(with_target(&this, Some(pig([0.0; 3]))), Some(1.0));
    }

    #[test]
    fn facts_name_players_and_region_entities() {
        let selected = |kind: Option<u16>| super::super::selectors::SelectedEntity {
            uuid: uuid::Uuid::nil(),
            name: String::new(),
            player: kind.is_none(),
            kind,
            dimension: super::super::Dimension::Nether,
            pos: [1.0, 2.0, 3.0],
            yaw: 0.0,
            pitch: 0.0,
            health: None,
        };
        assert_eq!(facts_of(&selected(None)).kind, "minecraft:player");
        assert_eq!(facts_of(&selected(None)).dimension, "minecraft:the_nether");
        let zombie = ferrite_data::entity_props::by_name("minecraft:zombie").unwrap();
        assert_eq!(
            facts_of(&selected(Some(zombie.id))).kind,
            "minecraft:zombie"
        );
    }

    #[test]
    fn waypoint_modify_and_list_include_non_player_entities() {
        let tree = super::super::commands::dispatcher();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let state = std::sync::Arc::new(std::sync::Mutex::new(
            super::super::commands::GameState::default(),
        ));
        let cow_uuid = uuid::Uuid::from_u128(0xC00);
        let cow_id = ferrite_data::entity_props::by_name("minecraft:cow")
            .unwrap()
            .id;
        {
            let mut game = state.lock().unwrap();
            let stored = super::super::attributes::Stored {
                base: Some(64.0),
                ..Default::default()
            };
            game.more
                .attributes
                .insert((cow_uuid, "waypoint_transmit_range".to_owned()), stored);
            game.entities
                .lock()
                .unwrap()
                .insert(super::super::entity_index::CommandEntity {
                    called: Default::default(),
                    uuid: cow_uuid,
                    network_id: 7,
                    kind: cow_id,
                    pos: [0.0, 64.0, 0.0],
                    yaw: 0.0,
                    pitch: 0.0,
                    dimension: super::super::Dimension::Overworld,
                    tags: Default::default(),
                    custom_name: Some("Bessie".to_owned()),
                    health: Some(10.0),
                    attacker: None,
                    owner: None,
                    leasher: None,
                    target: None,
                });
        }
        let source = Source {
            name: Some("Server".into()),
            uuid: None,
            permission: 4,
            dimension: super::super::Dimension::Overworld,
            origin: [0.0, 64.0, 0.0],
            yaw: 0.0,
            pitch: 0.0,
            anchor: ferrite_command::EntityAnchor::Feet,
            actions: tx,
            state: state.clone(),
            world: None,
            dimensions: None,
            admin: None,
            tree: None,
            function_depth: 0,
            silent: false,
            editor: None,
        };
        assert_eq!(
            tree.execute(
                &format!("waypoint modify {cow_uuid} color red"),
                source.clone()
            )
            .unwrap(),
            0
        );
        assert_eq!(
            state
                .lock()
                .unwrap()
                .more
                .waypoints
                .get(&cow_uuid)
                .and_then(|s| s.color.as_deref()),
            Some("red")
        );
        assert_eq!(tree.execute("waypoint list", source).unwrap(), 1);
        let actions: Vec<Action> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        assert!(
            actions
                .iter()
                .any(|a| matches!(a, Action::Feedback(f) if f.text.contains("Bessie"))),
            "{actions:?}"
        );
    }

    #[test]
    fn predicate_evaluates_block_tags_location_check_and_value_check() {
        let ctx = Context {
            block: Some((
                "minecraft:oak_log".to_owned(),
                vec![("axis".to_owned(), "y".to_owned())],
            )),
            this_entity: Some(EntityFacts {
                kind: "minecraft:player".to_owned(),
                pos: [10.0, 64.0, -5.0],
                dimension: "minecraft:overworld".to_owned(),
                health: Some(20.0),
            }),
            target_entity: None,
        };
        if ferrite_data::tags::contains("block", "logs", "oak_log") {
            let tag_match = serde_json::json!({
                "type": "minecraft:match_block",
                "blocks": "#minecraft:logs",
                "state": {"axis": "y"}
            });
            assert!(condition(&tag_match, &ctx, 0));
        }
        let prop_match = serde_json::json!({
            "type": "minecraft:block_state_property",
            "block": "minecraft:oak_log",
            "properties": {"axis": "y"}
        });
        assert!(condition(&prop_match, &ctx, 0));
        let loc_match = serde_json::json!({
            "type": "minecraft:location_check",
            "predicate": {
                "dimension": "minecraft:overworld",
                "position": {"y": {"min": 60.0, "max": 70.0}},
                "block": {"blocks": "minecraft:oak_log", "state": {"axis": "y"}}
            }
        });
        assert!(condition(&loc_match, &ctx, 0));
        let val_match = serde_json::json!({
            "type": "minecraft:value_check",
            "value": {"type": "minecraft:constant", "value": 5},
            "range": {"min": 3, "max": 7}
        });
        assert!(condition(&val_match, &ctx, 0));
        assert!(condition(
            &serde_json::json!({"type": "minecraft:random_chance", "chance": 1.0}),
            &ctx,
            0
        ));
        assert!(!condition(
            &serde_json::json!({"type": "minecraft:random_chance", "chance": 0.0}),
            &ctx,
            0
        ));
    }
}
