//! Scheduled ticks over a restart. Vanilla keeps `block_ticks` and `fluid_ticks` in each
//! chunk; here the regions' queues are written to one file per dimension at shutdown, and each
//! chunk's share goes back to the region that holds it once the chunk is loaded.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde::{Deserialize, Serialize};

use super::anvil::AnvilChunkSource;

/// Which region queue a tick waits in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Queue {
    Fluid,
    Fire,
    Button,
    Block,
    Redstone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub queue: Queue,
    pub pos: [i32; 3],
    /// The block or redstone behavior, as its queue numbers it.
    pub kind: u8,
    pub delay: u32,
    pub priority: i8,
}

/// Loaded ticks waiting for their chunk, by world and chunk.
type Waiting = HashMap<(usize, i32, i32), Vec<Saved>>;

static WAITING: Mutex<Option<Waiting>> = Mutex::new(None);
/// How many chunks wait, so that a region tick costs nothing once all are handed out.
static CHUNKS: AtomicUsize = AtomicUsize::new(0);

fn path(root: &Path) -> PathBuf {
    root.join("data").join("ferrite_ticks.json")
}

fn waiting<R>(with: impl FnOnce(&mut Waiting) -> R) -> R {
    let mut guard = WAITING.lock().unwrap_or_else(|e| e.into_inner());
    let map = guard.get_or_insert_with(HashMap::new);
    let result = with(map);
    CHUNKS.store(map.len(), Ordering::Relaxed);
    result
}

/// Reads the ticks saved for the dimension stored at `root`, which `source` serves.
pub fn load(root: &Path, source: &AnvilChunkSource) {
    let path = path(root);
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(error) => {
            tracing::warn!(path = %path.display(), %error, "ignoring unreadable scheduled ticks");
            return;
        }
    };
    let Ok(ticks) = serde_json::from_slice::<Vec<Saved>>(&bytes) else {
        tracing::warn!(path = %path.display(), "ignoring corrupt scheduled ticks");
        return;
    };
    let world = std::ptr::from_ref(source) as usize;
    waiting(|map| {
        for tick in ticks {
            let chunk = (
                world,
                tick.pos[0].div_euclid(16),
                tick.pos[2].div_euclid(16),
            );
            map.entry(chunk).or_default().push(tick);
        }
    });
}

/// Writes `ticks`, with those still waiting for their chunk, as the dimension's saved ticks.
pub fn save(root: &Path, source: &AnvilChunkSource, mut ticks: Vec<Saved>) -> std::io::Result<()> {
    let world = std::ptr::from_ref(source) as usize;
    waiting(|map| {
        for ((of, _, _), waiting) in map.iter() {
            if *of == world {
                ticks.extend_from_slice(waiting);
            }
        }
    });
    let path = path(root);
    if ticks.is_empty() {
        return match std::fs::remove_file(&path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let partial = path.with_extension("json.tmp");
    std::fs::write(&partial, serde_json::to_vec(&ticks)?)?;
    std::fs::rename(partial, path)
}

/// Takes the waiting ticks of the chunks of `source` that `ready` accepts.
pub fn take(source: &AnvilChunkSource, ready: impl Fn(i32, i32) -> bool) -> Vec<Saved> {
    if CHUNKS.load(Ordering::Relaxed) == 0 {
        return Vec::new();
    }
    let world = std::ptr::from_ref(source) as usize;
    waiting(|map| {
        let mut taken = Vec::new();
        map.retain(|&(of, x, z), ticks| {
            let ours = of == world && ready(x, z);
            if ours {
                taken.append(ticks);
            }
            !ours
        });
        taken
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_ticks_come_back_once_their_chunk_is_ready() {
        let root = std::env::temp_dir().join(format!("ferrite-ticks-{}", uuid::Uuid::new_v4()));
        let source = AnvilChunkSource::new_memory_dimension(None, super::super::Dimension::End);
        let tick = |x| Saved {
            queue: Queue::Redstone,
            pos: [x, 64, 0],
            kind: 1,
            delay: 4,
            priority: -1,
        };
        save(&root, &source, vec![tick(1), tick(40)]).expect("save");
        load(&root, &source);
        assert_eq!(take(&source, |x, _| x == 0), [tick(1)]);
        assert!(take(&source, |x, _| x == 0).is_empty());
        // The other one still waits, and is saved again.
        save(&root, &source, Vec::new()).expect("save");
        assert_eq!(take(&source, |_, _| true), [tick(40)]);
        save(&root, &source, Vec::new()).expect("save");
        assert!(!path(&root).exists());
        std::fs::remove_dir_all(root).ok();
    }
}
