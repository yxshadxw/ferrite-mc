//! Entity identifiers: network ids, UUIDs and region-local store keys.

use std::sync::atomic::{AtomicI32, Ordering};
use uuid::Uuid;

/// Process-wide network id counter, like vanilla's static `Entity.ENTITY_COUNTER`.
///
/// Ids are never reused while the process runs. Players draw from the same counter so no two
/// entities, players included, ever share an id.
static NEXT_ID: AtomicI32 = AtomicI32::new(1);

thread_local! {
    static SKETCHING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Allocates a fresh network entity id.
pub fn allocate_id() -> i32 {
    if SKETCHING.get() {
        return 0;
    }
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

/// Runs `make`, whose entities never enter a world: they get the id 0 and use none up. Some
/// entities act every so many ticks by their id, so an id that is skipped can be seen.
pub fn sketch<T>(make: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            SKETCHING.set(self.0);
        }
    }
    let _restore = Restore(SKETCHING.replace(true));
    make()
}

/// A random (version 4) UUID for a newly created entity.
pub fn random_uuid() -> Uuid {
    Uuid::new_v4()
}

/// Key of an entity inside one [`crate::EntityStore`].
///
/// Keys are generational: a key of a removed entity never resolves to a later entity that
/// reuses the slot. They are local to the store that issued them and are invalidated when the
/// entity leaves it (removal, region merge or split, or a hand-off to another region); the
/// network id and the UUID are the stable identities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EntityKey {
    pub(crate) index: u32,
    pub(crate) generation: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sketched_entity_takes_no_id() {
        assert_eq!(sketch(|| sketch(allocate_id) + allocate_id()), 0);
        assert_ne!(allocate_id(), 0);
    }

    #[test]
    fn ids_are_unique_and_increasing() {
        let a = allocate_id();
        let b = allocate_id();
        assert!(b > a);
        assert_ne!(random_uuid(), random_uuid());
    }
}
