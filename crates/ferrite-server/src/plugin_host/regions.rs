//! The tasks of plugins that wait for the thread of a region.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use ferrite_plugin_host::{PluginHost, StateError};
use serde_json::{Value, json};

use super::ops::{text, whole};
use crate::game::plugin_types::RegionTask;

/// Like the plugin host itself, there is one of these in a process.
static DUE: Mutex<Vec<RegionTask>> = Mutex::new(Vec::new());
static ANY: AtomicBool = AtomicBool::new(false);

/// What became due since the last tick; costs nothing while no plugin uses regions.
pub(super) fn take() -> Vec<RegionTask> {
    if !ANY.swap(false, Ordering::Acquire) {
        return Vec::new();
    }
    std::mem::take(&mut *DUE.lock().unwrap_or_else(PoisonError::into_inner))
}

pub(super) fn call(op: &str, request: &Value) -> Result<Value, StateError> {
    let world = text(request, "world");
    match op {
        "region.run" => {
            let id = request.get("id").and_then(Value::as_i64);
            let task = RegionTask {
                id: id.ok_or_else(|| StateError::invalid("'id' is missing".to_owned()))?,
                world: world?.to_owned(),
                chunk_x: whole(request, "x")?,
                chunk_z: whole(request, "z")?,
                region_aware: true,
            };
            DUE.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(task);
            ANY.store(true, Ordering::Release);
            Ok(json!(true))
        }
        "region.owns" => {
            let from = [whole(request, "min_x")?, whole(request, "min_z")?];
            let to = [whole(request, "max_x")?, whole(request, "max_z")?];
            Ok(json!(crate::game::plugin_regions::owns(world?, from, to)))
        }
        "region.wake" => {
            if let Some(host) = PluginHost::get() {
                host.wake();
            }
            Ok(json!(true))
        }
        _ => Err(StateError::invalid(format!("unknown operation '{op}'"))),
    }
}
