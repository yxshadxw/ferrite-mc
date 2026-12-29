//! Asks somebody outside the entity code before a hit lands on a mob.

use std::fmt;
use std::sync::Arc;

use ferrite_item::ItemStack;
use uuid::Uuid;

use crate::{EntityKey, EntityStore};

/// What deals a hit: Bukkit's name of the cause, who did it, and what touched the mob when that
/// was something else, such as an arrow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blame {
    pub cause: &'static str,
    pub by: Option<Uuid>,
    pub direct: Option<Uuid>,
}

impl Blame {
    pub const fn of(cause: &'static str) -> Self {
        Self {
            cause,
            by: None,
            direct: None,
        }
    }

    pub const fn by(cause: &'static str, by: Option<Uuid>) -> Self {
        Self {
            cause,
            by,
            direct: None,
        }
    }
}

impl Default for Blame {
    fn default() -> Self {
        Self::of("CUSTOM")
    }
}

/// A hit that is about to land on a mob.
#[derive(Clone, Copy, Debug)]
pub struct Blow {
    pub key: EntityKey,
    pub blame: Blame,
    /// The damage before armor and effects soften it, and after.
    pub amount: f32,
    pub softened: f32,
}

/// What a projectile flies into.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Meets {
    Player(Uuid),
    Entity(EntityKey),
    /// A block, and the face of it when that is known.
    Block([i32; 3], Option<ferrite_math::Direction>),
}

/// Something an entity is about to do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Question<'a> {
    /// A projectile hits something. It flies on when it may not.
    Strikes { projectile: EntityKey, what: Meets },
    /// Somebody picks up an item, of which `left` stay on the ground.
    Picks {
        item: EntityKey,
        by: Uuid,
        left: i32,
    },
    /// A player picks up an arrow that landed, as `stack`.
    Collects {
        arrow: EntityKey,
        by: Uuid,
        stack: &'a ItemStack,
    },
    /// An item has lain around for too long.
    Expires { item: EntityKey },
}

type Ask = dyn Fn(&EntityStore, &Question<'_>) -> bool + Send + Sync;

/// Decides whether entities may do what they are about to do.
#[derive(Clone)]
pub struct EntityGuard(pub(crate) Arc<Ask>);

impl EntityGuard {
    pub fn new(ask: impl Fn(&EntityStore, &Question<'_>) -> bool + Send + Sync + 'static) -> Self {
        Self(Arc::new(ask))
    }
}

impl fmt::Debug for EntityGuard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("EntityGuard")
    }
}

type Judge = dyn Fn(&EntityStore, &Blow) -> Option<f32> + Send + Sync;

/// Decides about each hit: the damage it does before armor, or `None` to spare the mob.
#[derive(Clone)]
pub struct DamageGuard(Arc<Judge>);

impl DamageGuard {
    pub fn new(judge: impl Fn(&EntityStore, &Blow) -> Option<f32> + Send + Sync + 'static) -> Self {
        Self(Arc::new(judge))
    }

    pub fn judge(&self, store: &EntityStore, blow: &Blow) -> Option<f32> {
        (self.0)(store, blow).filter(|amount| amount.is_finite() && *amount >= 0.0)
    }
}

impl fmt::Debug for DamageGuard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DamageGuard")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Rng;
    use crate::mob::{self, MobKind};
    use ferrite_math::Vec3;

    fn cow(store: &mut EntityStore) -> EntityKey {
        store.insert(mob::new_mob(
            MobKind::Cow,
            Vec3::new(0.5, 64.0, 0.5),
            &mut Rng::new(1),
        ))
    }

    #[test]
    fn a_guard_changes_and_refuses_hits() {
        let mut store = EntityStore::new(2);
        let key = cow(&mut store);
        let by = Uuid::from_u128(7);
        store.set_guard(Some(DamageGuard::new(move |_, blow| {
            assert_eq!((blow.amount, blow.softened), (4.0, 4.0));
            (blow.blame == Blame::by("ENTITY_ATTACK", Some(by))).then_some(1.0)
        })));
        store.blame(Blame::of("FALL"));
        assert_eq!(mob::hurt(&mut store, key, 4.0, None), None);
        store.blame(Blame::by("ENTITY_ATTACK", Some(by)));
        let hurt = mob::hurt(&mut store, key, 4.0, None);
        assert_eq!(hurt, Some(mob::Hurt::Survived { health: 9.0 }));
        assert_eq!(store.last_blame(key).map(|blame| blame.by), Some(Some(by)));
        // The blame only counts for one hit.
        mob::state_mut(&mut store, key).unwrap().hurt_time = 0;
        assert_eq!(mob::hurt(&mut store, key, 4.0, None), None);
        store.set_guard(None);
        assert!(mob::hurt(&mut store, key, 4.0, None).is_some());
        assert_eq!(store.last_blame(key), None);
    }
}
