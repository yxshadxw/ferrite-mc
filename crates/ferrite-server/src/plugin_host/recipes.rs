//! What plugins ask and change about recipes and advancements.

use ferrite_plugin_host::StateError;
use serde_json::{Value, json};

use super::entities::{self, item_json, item_of};
use super::ops::text;
use super::state::WorldStateProvider;
use crate::game::{commands_progress, plugin_recipes};

type Answer = Result<Value, StateError>;

fn list<'a>(request: &'a Value, name: &str) -> impl Iterator<Item = &'a Value> {
    let all = request.get(name).and_then(Value::as_array);
    all.into_iter().flatten()
}

fn names(request: &Value, name: &str) -> Vec<String> {
    list(request, name)
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

pub(super) fn call(op: &str, request: &Value) -> Answer {
    match op {
        "advancement.all" => Ok(commands_progress::described()),
        "recipe.all" => Ok(plugin_recipes::of_packs()),
        "recipe.change" => {
            let added = request.get("added").and_then(Value::as_object);
            let added = added.into_iter().flatten();
            plugin_recipes::change(
                added.map(|(id, file)| (id.clone(), file.clone())).collect(),
                names(request, "removed"),
                request.get("reset").and_then(Value::as_bool) == Some(true),
            );
            Ok(Value::Bool(true))
        }
        "recipe.match" => {
            let grid: Option<Vec<_>> = list(request, "grid").map(item_of).collect();
            let grid = grid.ok_or_else(|| StateError::invalid("an unknown item".to_owned()))?;
            let width = if grid.len() == 4 { 2 } else { 3 };
            let made = plugin_recipes::craft(&grid, width);
            Ok(made.map_or(Value::Null, |(id, result, kept)| {
                json!({ "id": id, "result": item_json(&result), "kept": kept })
            }))
        }
        _ => Err(StateError::invalid(format!("no operation '{op}'"))),
    }
}

/// What a player has of an advancement.
pub(super) fn progress(provider: &WorldStateProvider, op: &str, request: &Value) -> Answer {
    let player = entities::uuid(request)?;
    let id = text(request, "id")?;
    let Some(state) = provider.game_state() else {
        return Ok(Value::Null);
    };
    if op == "player.advancement" {
        return Ok(json!(commands_progress::criteria_met(&state, player, id)));
    }
    let criterion = text(request, "criterion")?;
    let take = request.get("take").and_then(Value::as_bool) == Some(true);
    let changed = commands_progress::set_criterion(&state, player, (id, criterion), take);
    Ok(Value::Bool(changed))
}

/// The recipe book of a player.
pub(super) fn of_player(provider: &WorldStateProvider, op: &str, request: &Value) -> Answer {
    let player = entities::uuid(request)?;
    let Some(state) = provider.game_state() else {
        return Ok(Value::Null);
    };
    if op == "player.recipes" {
        return Ok(json!(plugin_recipes::learned(&state, player)));
    }
    let take = request.get("take").and_then(Value::as_bool) == Some(true);
    let recipes = names(request, "recipes");
    Ok(json!(plugin_recipes::learn(&state, player, &recipes, take)))
}
