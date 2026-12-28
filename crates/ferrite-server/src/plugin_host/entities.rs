//! Entities and items as plugins read and write them.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use ferrite_item::ItemStack;
use ferrite_nbt::{Compound, Tag};
use ferrite_plugin_host::StateError;
use serde_json::{Value, json};
use uuid::Uuid;

use super::ops::{text, whole};
use super::state::{WorldStateProvider, decode_slot_patch, encode_slot_patch};
use crate::game::entity_index::{CommandEntity, EntityIndex};
use crate::game::plugin_events::{self, EntityChange};
use crate::game::plugin_types::{EntityOperation, MessageContent, PlayerCommand};
use crate::game::{WorldId, player_view, plugin_menus, ride};

type Answer = Result<Value, StateError>;

/// The number of an inventory a plugin made.
fn id(request: &Value) -> Result<i64, StateError> {
    (request.get("id").and_then(Value::as_i64))
        .ok_or_else(|| StateError::invalid("'id' is missing".to_owned()))
}

pub(super) fn call(provider: &WorldStateProvider, op: &str, request: &Value) -> Answer {
    match op {
        "player.view" => {
            let seen = request.get("inventory").and_then(Value::as_i64);
            Ok(player_view::read(uuid(request)?, seen))
        }
        "player.ender" => Ok(player_view::ender(uuid(request)?)),
        "player.change" => {
            provider.send(PlayerCommand::Change {
                player: uuid(request)?,
                change: request.clone(),
            })?;
            Ok(Value::Null)
        }
        "player.items" => {
            // Right away, so that what happens to the player next goes by the new items.
            let player = uuid(request)?;
            match player_view::change_soon(player, request.clone()) {
                Ok(number) => Ok(json!(number)),
                Err(change) => {
                    provider.send(PlayerCommand::Change { player, change })?;
                    Ok(Value::Null)
                }
            }
        }
        "menu.make" => {
            let size = usize::try_from(whole(request, "size")?).unwrap_or(0);
            plugin_menus::make(id(request)?, size, request.get("slots"));
            Ok(Value::Null)
        }
        "menu.items" => {
            let seen = request.get("revision").and_then(Value::as_i64);
            Ok(plugin_menus::made(id(request)?, seen))
        }
        "menu.change" => {
            plugin_menus::change_made(id(request)?, request.get("slots"));
            Ok(Value::Null)
        }
        "menu.forget" => {
            plugin_menus::forget(id(request)?);
            Ok(Value::Null)
        }
        "player.message" => {
            provider.send(PlayerCommand::Message {
                player: uuid(request)?,
                content: MessageContent::AdventureJson(text(request, "message")?.to_owned()),
            })?;
            Ok(Value::Null)
        }
        "entity.data" => data(provider, request),
        "entity.new" => new(provider, request),
        "world.entities" => all(provider, request),
        "entity.mount" => mount(provider, request),
        "entity.dismount" => dismount(provider, request),
        "entity.riding" => {
            let uuid = uuid(request)?;
            let names = |ids: Vec<Uuid>| ids.iter().map(Uuid::to_string).collect::<Vec<_>>();
            Ok(json!({
                "vehicle": names(ride::vehicle_of(uuid).into_iter().collect()),
                "riders": names(ride::passengers_of(uuid)),
            }))
        }
        "entity.change" => change(provider, request),
        "entity.place" => place(provider, request),
        "entity.spawn" => spawn(provider, request),
        "entity.velocity" => {
            let [x, y, z] = ["x", "y", "z"].map(|axis| number(request, axis));
            run(
                provider,
                request,
                EntityOperation::SetVelocity([x?, y?, z?]),
            )
        }
        "entity.damage" => {
            let amount = number(request, "amount")? as f32;
            let by = request.get("by").and_then(Value::as_str);
            let by = by.and_then(|by| Uuid::parse_str(by).ok());
            run(provider, request, EntityOperation::Damage { amount, by })
        }
        "entity.kill" => run(provider, request, EntityOperation::Kill),
        "entity.remove" => {
            let answer = run(provider, request, EntityOperation::Remove)?;
            let uuid = uuid(request)?;
            provider.with_entities(|index| index.forget(uuid))?;
            Ok(answer)
        }
        "entity.effect_add" => {
            let effect = EntityOperation::AddEffect(
                whole(request, "effect")?,
                whole(request, "ticks")?,
                whole(request, "amplifier")?,
            );
            run(provider, request, effect)
        }
        "entity.effect_remove" => {
            let effect = whole(request, "effect")?;
            run(provider, request, EntityOperation::RemoveEffect(effect))
        }
        _ => Err(StateError::unsupported(op)),
    }
}

pub(super) fn uuid(request: &Value) -> Result<Uuid, StateError> {
    Uuid::parse_str(text(request, "uuid")?)
        .map_err(|_| StateError::invalid("'uuid' is not a UUID".to_owned()))
}

fn number(request: &Value, name: &str) -> Result<f64, StateError> {
    request
        .get(name)
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
        .ok_or_else(|| StateError::invalid(format!("'{name}' is missing")))
}

fn position(request: &Value) -> Result<[f64; 3], StateError> {
    Ok([
        number(request, "x")?,
        number(request, "y")?,
        number(request, "z")?,
    ])
}

/// Hands the operation to the region that owns the entity.
fn run(provider: &WorldStateProvider, request: &Value, op: EntityOperation) -> Answer {
    let uuid = uuid(request)?;
    let place = provider.with_entities(|index| {
        let entity = index.get(uuid)?;
        Some((entity.dimension, entity.pos))
    })?;
    if let Some((dimension, pos)) = place {
        provider.send(PlayerCommand::EntityOp {
            uuid,
            dimension,
            pos,
            op,
        })?;
    }
    Ok(json!({"queued": place.is_some()}))
}

/// Everything about one entity, or `null` when there is none.
fn data(provider: &WorldStateProvider, request: &Value) -> Answer {
    let uuid = uuid(request)?;
    provider.with_entities(|index| described(index, uuid))
}

fn described(index: &EntityIndex, uuid: Uuid) -> Value {
    let (Some(entity), Some(nbt)) = (index.get(uuid), index.nbt_of(uuid)) else {
        return Value::Null;
    };
    let mut described = plugin_events::kind_json(entity.kind);
    described["uuid"] = json!(uuid.to_string());
    described["network_id"] = json!(entity.network_id);
    described["world"] = json!(entity.dimension.key());
    described["name"] = json!(entity.display_name());
    described["vehicle"] = json!(ride::vehicle_of(uuid).map(|id| id.to_string()));
    let riders = ride::passengers_of(uuid);
    let riders: Vec<_> = riders.iter().map(Uuid::to_string).collect();
    described["passengers"] = json!(riders);
    described["nbt"] = json!(write_nbt(nbt).ok());
    described
}

/// The entities of a world, or of a `box` in it: what and where they are, without their data.
fn all(provider: &WorldStateProvider, request: &Value) -> Answer {
    let dimension = WorldStateProvider::dimension(text(request, "world")?)?;
    let within: Option<[f64; 6]> = match request.get("box") {
        Some(corners) => Some(
            serde_json::from_value(corners.clone())
                .map_err(|_| StateError::invalid("'box' is not six numbers".to_owned()))?,
        ),
        None => None,
    };
    provider.with_entities(|index| {
        let inside = |entity: &&CommandEntity| {
            let Some([x0, y0, z0, x1, y1, z1]) = within else {
                return true;
            };
            let props = ferrite_data::entity_props::get(entity.kind);
            let (half, height) = (f64::from(props.width) / 2.0, f64::from(props.height));
            let [x, y, z] = entity.pos;
            x - half < x1
                && x + half > x0
                && y < y1
                && y + height > y0
                && z - half < z1
                && z + half > z0
        };
        let entities: Vec<_> = index
            .entries()
            .filter(|entity| entity.dimension == dimension)
            .filter(inside)
            .map(|entity| {
                json!({
                    "uuid": entity.uuid.to_string(),
                    "network_id": entity.network_id,
                    "type": entity.type_name(),
                    "world": dimension.key(),
                    "at": entity.pos,
                    "turn": [entity.yaw, entity.pitch],
                })
            })
            .collect();
        json!(entities)
    })
}

/// Describes the entity [`spawn`] would make, for the plugins to change before it is there.
fn new(provider: &WorldStateProvider, request: &Value) -> Answer {
    let dimension = WorldStateProvider::dimension(text(request, "world")?)?;
    let nbt = match request.get("nbt").and_then(Value::as_str) {
        Some(nbt) => read_nbt(nbt)?,
        None => Compound::new(),
    };
    let (entity, pos) = (text(request, "type")?, position(request)?);
    let hard = provider.clock().is_some_and(|clock| clock.difficulty == 3);
    let made = plugin_events::new_entity(entity, pos, &nbt, uuid(request)?, hard);
    let first = made.as_ref().and_then(|records| records.first());
    Ok(first.map_or(Value::Null, |record| {
        plugin_events::entity_json(record, WorldId::Vanilla(dimension))
    }))
}

/// Seats `rider` on an entity or a player.
fn mount(provider: &WorldStateProvider, request: &Value) -> Answer {
    let vehicle = uuid(request)?;
    let rider = Uuid::parse_str(text(request, "rider")?)
        .map_err(|_| StateError::invalid("'rider' is not a UUID".to_owned()))?;
    let done = ride::force_mount(rider, vehicle).is_ok();
    if done {
        provider.send(PlayerCommand::RideChanged { vehicle })?;
    }
    Ok(json!({"done": done}))
}

fn dismount(provider: &WorldStateProvider, request: &Value) -> Answer {
    let left = ride::dismount(uuid(request)?);
    if let Some(vehicle) = left {
        provider.send(PlayerCommand::RideChanged { vehicle })?;
    }
    Ok(json!({"done": left.is_some()}))
}

/// Changes the saved data of an entity; the next read sees it at once.
fn change(provider: &WorldStateProvider, request: &Value) -> Answer {
    let uuid = uuid(request)?;
    let change = EntityChange::read(request)
        .ok_or_else(|| StateError::invalid("the change has no data".to_owned()))?;
    let known = provider.with_entities(|index| {
        let Some(mut nbt) = index.nbt_of(uuid) else {
            return false;
        };
        change.apply(&mut nbt);
        index.set_nbt(uuid, nbt);
        true
    })?;
    if !known {
        return Ok(json!({"queued": false}));
    }
    run(provider, request, EntityOperation::Merge(change))
}

/// Moves an entity, also to another world.
fn place(provider: &WorldStateProvider, request: &Value) -> Answer {
    let pos = position(request)?;
    let (yaw, pitch) = (
        number(request, "yaw")? as f32,
        number(request, "pitch")? as f32,
    );
    if let Some(world) = request.get("world").and_then(Value::as_str) {
        let to = WorldStateProvider::dimension(world)?;
        let id = uuid(request)?;
        let leaving = provider.with_entities(|index| {
            let entity = index.get(id).filter(|entity| entity.dimension != to)?;
            Some((entity.type_name(), index.nbt_of(id)?))
        })?;
        if let Some((entity, mut nbt)) = leaving {
            nbt.insert(
                "Rotation".into(),
                Tag::List(ferrite_nbt::List::Float(vec![yaw, pitch])),
            );
            run(provider, request, EntityOperation::Remove)?;
            provider.with_entities(|index| index.forget(id))?;
            let mut arriving = request.clone();
            arriving["type"] = json!(entity);
            arriving["nbt"] = json!(write_nbt(nbt)?);
            spawn(provider, &arriving)?;
            return Ok(json!({"queued": true}));
        }
    }
    // Before the place changes: the entity still belongs to the region it is leaving.
    let answer = run(
        provider,
        request,
        EntityOperation::Place { pos, yaw, pitch },
    )?;
    let uuid = uuid(request)?;
    provider.with_entities(|index| {
        if let Some(dimension) = index.get(uuid).map(|entity| entity.dimension) {
            index.set_place(uuid, dimension, pos, yaw, pitch);
        }
    })?;
    Ok(answer)
}

/// Brings a new entity into a world and describes it; `null` when there is no such entity.
fn spawn(provider: &WorldStateProvider, request: &Value) -> Answer {
    let dimension = WorldStateProvider::dimension(text(request, "world")?)?;
    let uuid = uuid(request)?;
    let pos = position(request)?;
    let entity = text(request, "type")?.to_owned();
    let nbt = match request.get("nbt").and_then(Value::as_str) {
        Some(nbt) => read_nbt(nbt)?,
        None => Compound::new(),
    };
    let hard = provider.clock().is_some_and(|clock| clock.difficulty == 3);
    let Some(records) = plugin_events::new_entity(&entity, pos, &nbt, uuid, hard) else {
        return Ok(Value::Null);
    };
    let described = provider.with_entities(|index| {
        // A lightning bolt strikes at once and is no entity of a region.
        if entity == "minecraft:lightning_bolt" {
            return Value::Null;
        }
        for record in records {
            index.announce(record, dimension);
        }
        described(index, uuid)
    })?;
    provider.send(PlayerCommand::Summon {
        dimension,
        entity,
        pos,
        nbt,
        uuid,
    })?;
    Ok(described)
}

/// An item for a plugin; `null` for none.
pub(crate) fn item_json(stack: &ItemStack) -> Value {
    if stack.is_empty() {
        return Value::Null;
    }
    encode_slot_patch(stack)
        .ok()
        .and_then(|patch| serde_json::to_value(patch).ok())
        .unwrap_or(Value::Null)
}

/// The item a plugin sent; `None` when it is none that exists.
pub(crate) fn item_of(value: &Value) -> Option<ItemStack> {
    if value.is_null() {
        return Some(ItemStack::empty());
    }
    let patch = serde_json::from_value(value.clone()).ok()?;
    decode_slot_patch(&patch)
        .inspect_err(|error| tracing::warn!(?error, "a plugin sent an item that does not exist"))
        .ok()
}

pub(crate) fn write_nbt(data: Compound) -> Result<String, StateError> {
    ferrite_nbt::binary::write_named("", &Tag::Compound(data))
        .map(|bytes| BASE64.encode(bytes))
        .map_err(|error| StateError::invalid(format!("cannot write the data: {error}")))
}

pub(crate) fn read_nbt(encoded: &str) -> Result<Compound, StateError> {
    let bytes = BASE64
        .decode(encoded)
        .map_err(|error| StateError::invalid(format!("not base64: {error}")))?;
    match ferrite_nbt::binary::read_named(&bytes) {
        Ok((_, Tag::Compound(data))) => Ok(data),
        Ok(_) => Err(StateError::invalid("the data is not a compound")),
        Err(error) => Err(StateError::invalid(format!(
            "cannot read the data: {error}"
        ))),
    }
}
