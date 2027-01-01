//! What happens in a level for others to hear (vanilla 26.3 `GameEvent`).
//!
//! A region runs its tick on one thread, so what players, mobs and blocks do is put on a queue
//! of that thread; the region hands it to its listeners (sculk sensors, shriekers, catalysts,
//! wardens, allays) and nothing is queued while there are none.

use crate::{
    EntityKey,
    mob::MobKind,
    store::{EntityData, EntityStore},
};
use ferrite_math::Vec3;
use std::cell::{Cell, RefCell};
use uuid::Uuid;

macro_rules! events {
    ($($variant:ident $name:literal $frequency:literal,)*) => {
        /// A `minecraft:game_event`. Those nothing can hear are left out.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Event {
            $($variant,)*
            /// `minecraft:resonate_1` to `resonate_15`.
            Resonate(u8),
        }

        impl Event {
            const PLAIN: &[Self] = &[$(Self::$variant,)*];

            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => concat!("minecraft:", $name),)*
                    Self::Resonate(frequency) => RESONATE[usize::from(frequency.clamp(1, 15)) - 1],
                }
            }

            /// `VibrationSystem.VIBRATION_FREQUENCY_FOR_EVENT`; 0 is no vibration.
            pub fn frequency(self) -> u8 {
                match self {
                    $(Self::$variant => $frequency,)*
                    Self::Resonate(frequency) => frequency,
                }
            }
        }
    };
}

events! {
    Step "step" 1,
    Swim "swim" 1,
    Flap "flap" 1,
    ProjectileLand "projectile_land" 2,
    HitGround "hit_ground" 2,
    Splash "splash" 2,
    Bounce "bounce" 2,
    ItemInteractFinish "item_interact_finish" 3,
    ProjectileShoot "projectile_shoot" 3,
    InstrumentPlay "instrument_play" 3,
    EntityAction "entity_action" 4,
    ElytraGlide "elytra_glide" 4,
    Unequip "unequip" 4,
    EntityDismount "entity_dismount" 5,
    Equip "equip" 5,
    EntityInteract "entity_interact" 6,
    Shear "shear" 6,
    EntityMount "entity_mount" 6,
    EntityDamage "entity_damage" 7,
    Drink "drink" 8,
    Eat "eat" 8,
    ContainerClose "container_close" 9,
    BlockClose "block_close" 9,
    BlockDeactivate "block_deactivate" 9,
    BlockDetach "block_detach" 9,
    ContainerOpen "container_open" 10,
    BlockOpen "block_open" 10,
    BlockActivate "block_activate" 10,
    BlockAttach "block_attach" 10,
    PrimeFuse "prime_fuse" 10,
    NoteBlockPlay "note_block_play" 10,
    BlockChange "block_change" 11,
    BlockDestroy "block_destroy" 12,
    FluidPickup "fluid_pickup" 12,
    BlockPlace "block_place" 13,
    FluidPlace "fluid_place" 13,
    EntityPlace "entity_place" 14,
    LightningStrike "lightning_strike" 14,
    Teleport "teleport" 14,
    EntityDie "entity_die" 15,
    Explode "explode" 15,
    ItemInteractStart "item_interact_start" 0,
    TendrilsClicking "sculk_sensor_tendrils_clicking" 0,
    Shriek "shriek" 0,
}

const RESONATE: [&str; 15] = [
    "minecraft:resonate_1",
    "minecraft:resonate_2",
    "minecraft:resonate_3",
    "minecraft:resonate_4",
    "minecraft:resonate_5",
    "minecraft:resonate_6",
    "minecraft:resonate_7",
    "minecraft:resonate_8",
    "minecraft:resonate_9",
    "minecraft:resonate_10",
    "minecraft:resonate_11",
    "minecraft:resonate_12",
    "minecraft:resonate_13",
    "minecraft:resonate_14",
    "minecraft:resonate_15",
];

impl Event {
    pub fn by_name(name: &str) -> Option<Self> {
        let known = Self::PLAIN.iter().copied();
        (known.chain((1..=15).map(Self::Resonate))).find(|event| event.name() == name)
    }
}

/// The entity behind an event (`GameEvent.Context.sourceEntity`), as it was at that moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Source {
    pub uuid: Uuid,
    /// `Entity.isSteppingCarefully`.
    pub careful: bool,
    /// `Entity.dampensVibrations`: wool items and wardens.
    pub muffled: bool,
    /// Who shot this projectile.
    pub shooter: Option<Uuid>,
}

impl Source {
    pub fn new(uuid: Uuid) -> Self {
        Self {
            uuid,
            careful: false,
            muffled: false,
            shooter: None,
        }
    }

    pub fn of(data: &EntityData) -> Self {
        let muffled = data
            .mob
            .as_ref()
            .is_some_and(|mob| mob.kind == MobKind::Warden)
            || data.item.is_some()
                && crate::item::full_stack(data).name().is_some_and(|name| {
                    ferrite_data::tags::contains("item", "minecraft:dampens_vibrations", name)
                });
        Self {
            uuid: data.uuid,
            careful: false,
            muffled,
            shooter: (data.arrow.as_ref()).and_then(|arrow| arrow.owner).or(data
                .origin_owner
                .filter(|_| data.mob.is_none() && data.fuse.is_none())),
        }
    }
}

/// One event as it was posted.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Posted {
    pub event: Event,
    pub at: Vec3,
    pub source: Option<Source>,
    /// `GameEvent.Context.affectedState`.
    pub state: Option<u16>,
}

thread_local! {
    static HEARD: Cell<bool> = const { Cell::new(false) };
    static QUEUE: RefCell<Vec<Posted>> = const { RefCell::new(Vec::new()) };
}

/// Whether the region this thread ticks has anyone to hear events, from now on.
pub fn listen(anyone: bool) {
    HEARD.set(anyone);
    QUEUE.with_borrow_mut(Vec::clear);
}

/// Whether posting is worth the work.
pub fn heard() -> bool {
    HEARD.get()
}

/// `Level.gameEvent`.
pub fn post(event: Event, at: Vec3, source: Option<Source>, state: Option<u16>) {
    if heard() {
        QUEUE.with_borrow_mut(|queue| {
            queue.push(Posted {
                event,
                at,
                source,
                state,
            });
        });
    }
}

/// `Level.gameEvent` at the centre of a block.
pub fn post_block(event: Event, pos: [i32; 3], source: Option<Source>, state: Option<u16>) {
    let [x, y, z] = pos.map(|axis| f64::from(axis) + 0.5);
    post(event, Vec3::new(x, y, z), source, state);
}

/// `Entity.gameEvent(event, source)`: at the feet of the entity, caused by itself.
pub fn post_from(event: Event, store: &EntityStore, key: EntityKey, state: Option<u16>) {
    if heard()
        && let (Some(at), Some(data)) = (store.pos(key), store.data(key))
    {
        post(event, at, Some(Source::of(data)), state);
    }
}

/// What was posted since the last call.
pub fn take() -> Vec<Posted> {
    QUEUE.with_borrow_mut(std::mem::take)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_have_registry_names_and_are_only_kept_for_listeners() {
        for event in Event::PLAIN {
            assert_eq!(Event::by_name(event.name()), Some(*event));
            let id = ferrite_data::registries::id("minecraft:game_event", event.name());
            assert!(id.is_some(), "{}", event.name());
        }
        assert_eq!(
            Event::by_name("minecraft:resonate_11"),
            Some(Event::Resonate(11))
        );
        assert_eq!(Event::Resonate(11).frequency(), 11);

        listen(false);
        post_block(Event::BlockPlace, [1, 2, -3], None, None);
        assert!(take().is_empty());
        listen(true);
        post_block(Event::BlockPlace, [1, 2, -3], None, None);
        let posted = take();
        assert_eq!(posted.len(), 1);
        assert_eq!(posted[0].at, Vec3::new(1.5, 2.5, -2.5));
        listen(false);
    }

    /// A mob that is hit and a throw are heard, each with what caused it.
    #[test]
    fn hits_and_throws_are_posted_with_their_cause() {
        use crate::{arrow, mob, rng::Rng};
        struct Air;
        impl crate::physics::BlockGetter for Air {
            fn block_state(&self, _: i32, _: i32, _: i32) -> Option<u16> {
                Some(0)
            }
        }
        listen(true);
        let mut store = EntityStore::new(4);
        let mut rng = Rng::new(1);
        let at = Vec3::new(0.5, 64.0, 0.5);
        let pig = store.insert(mob::new_mob(MobKind::Pig, at, &mut rng));
        let pig_uuid = store.data(pig).unwrap().uuid;
        mob::hurt(&mut store, pig, 1.0, None);
        let thrower = Uuid::from_u128(7);
        let far = Vec3::new(40.5, 64.0, 0.5);
        let ball = arrow::new_thrown(arrow::Kind::Snowball, far, Vec3::ZERO, Some(thrower));
        store.insert(ball);
        for _ in 0..3 {
            arrow::tick_thrown(&mut store, &Air, &[]);
        }
        let posted = take();
        listen(false);
        // A throw is told of after the first move.
        assert!(posted[1].at.y < far.y && posted[1].at.y > far.y - 0.1);
        let far = posted[1].at;
        let seen: Vec<_> = (posted.iter())
            .map(|p| (p.event, p.at, p.source.map(|source| source.uuid)))
            .collect();
        assert_eq!(
            seen,
            [
                (Event::EntityDamage, at, Some(pig_uuid)),
                (Event::ProjectileShoot, far, Some(thrower)),
            ]
        );
    }
}
