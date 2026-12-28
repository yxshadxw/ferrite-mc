//! Operations of the plugin API that need no request type of their own.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use ferrite_nbt::{Compound, Tag};
use ferrite_plugin_host::StateError;
use serde_json::{Value, json};

use super::state::WorldStateProvider;
use crate::game::Dimension;

type Answer = Result<Value, StateError>;

pub(super) fn call(provider: &WorldStateProvider, op: &str, request: &Value) -> Answer {
    match op {
        "world.list" => Ok(world_list()),
        "world.state" => world_state(provider, request),
        "block.light" => light(provider, request),
        "block.entity_get" => block_entity(provider, request),
        "block.entity_set" => set_block_entity(provider, request),
        _ => Err(StateError::unsupported(op)),
    }
}

pub(super) fn text<'a>(request: &'a Value, name: &str) -> Result<&'a str, StateError> {
    request
        .get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| StateError::invalid(format!("'{name}' is missing")))
}

pub(super) fn whole(request: &Value, name: &str) -> Result<i32, StateError> {
    request
        .get(name)
        .and_then(Value::as_i64)
        .and_then(|value| i32::try_from(value).ok())
        .ok_or_else(|| StateError::invalid(format!("'{name}' is missing")))
}

fn position(request: &Value) -> Result<[i32; 3], StateError> {
    Ok([
        whole(request, "x")?,
        whole(request, "y")?,
        whole(request, "z")?,
    ])
}

/// The dimensions of the game and of the data packs.
fn world_list() -> Value {
    Dimension::installed()
        .map(|dimension| {
            json!({
                "key": dimension.key(),
                "id": crate::game::plugin_types::vanilla_world_id(dimension).to_string(),
                "kind": match dimension.shape() {
                    Dimension::Nether => "NETHER",
                    Dimension::End => "THE_END",
                    _ => "NORMAL",
                },
                "min_y": dimension.min_y(),
                "height": dimension.height(),
            })
        })
        .collect()
}

fn world_state(provider: &WorldStateProvider, request: &Value) -> Answer {
    let dimension = WorldStateProvider::dimension(text(request, "world")?)?;
    let clock = provider.clock().ok_or_else(StateError::unavailable)?;
    let weather = dimension.has_weather();
    Ok(json!({
        "min_y": dimension.min_y(),
        "height": dimension.height(),
        "seed": clock.seed,
        "time": clock.time,
        "game_time": clock.game_time,
        "storm": weather && clock.storm,
        "thunder": weather && clock.thunder,
        "rain_duration": clock.rain_duration,
        "thunder_duration": clock.thunder_duration,
        "difficulty": clock.difficulty,
        "spawn": clock.spawn,
        "spawn_yaw": clock.spawn_angle[0],
        "spawn_pitch": clock.spawn_angle[1],
    }))
}

/// Sky and block light at a position; dark where the chunk is not loaded.
fn light(provider: &WorldStateProvider, request: &Value) -> Answer {
    let source = provider.source(text(request, "world")?)?;
    let [x, y, z] = position(request)?;
    Ok(json!({
        "sky": source.sky_light(x, y, z).unwrap_or(0),
        "block": source.block_light(x, y, z).unwrap_or(0),
    }))
}

/// The data of a block entity as vanilla saves it, or `null` where there is none.
fn block_entity(provider: &WorldStateProvider, request: &Value) -> Answer {
    let source = provider.source(text(request, "world")?)?;
    let [x, y, z] = position(request)?;
    source
        .block_entity(x, y, z)
        .map_or(Ok(Value::Null), |entity| Ok(json!(write_nbt(entity.data)?)))
}

/// Replaces the data of a block entity on the region that owns the block.
fn set_block_entity(provider: &WorldStateProvider, request: &Value) -> Answer {
    let data = read_nbt(text(request, "nbt")?)?;
    provider.queue_block_entity(text(request, "world")?, position(request)?, data)?;
    Ok(json!({"queued": true}))
}

pub(super) fn write_nbt(data: Compound) -> Result<String, StateError> {
    ferrite_nbt::binary::write_named("", &Tag::Compound(data))
        .map(|bytes| BASE64.encode(bytes))
        .map_err(|error| StateError::invalid(format!("cannot write the data: {error}")))
}

pub(super) fn read_nbt(encoded: &str) -> Result<Compound, StateError> {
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
