//! The creaking (vanilla 26.3 `Creaking`): it wakes when a player within 12 blocks looks at it,
//! stands still while watched, and, when a creaking heart keeps it, takes no damage at all.

use crate::ai::{MobEvent, Target};
use crate::mob;
use crate::physics::BlockGetter;
use crate::{EntityKey, EntityStore};
use ferrite_math::Vec3;
use ferrite_protocol::packets::play::MetaValue;
use uuid::Uuid;

/// `Creaking.INVULNERABILITY_ANIMATION_DURATION`.
pub const SHRUG_TICKS: u8 = 8;
/// How long one twitches after its heart was broken (`TEARING_DOWN` in `tickDeath`).
pub const TEAR_DOWN_TICKS: u8 = 45;
/// A sleeping one wakes for a gaze from within 12 blocks.
const ACTIVATION_RANGE_SQR: f64 = 144.0;
/// `NEAREST_PLAYERS` reaches as far as the mob's follow range.
const SIGHT_RANGE: f64 = 32.0;

fn flag(store: &EntityStore, key: EntityKey, index: u8, default: bool) -> bool {
    match store.data(key).and_then(|d| d.metadata.get(index)) {
        Some(MetaValue::Boolean(on)) => *on,
        _ => default,
    }
}

/// `Creaking.isActive`.
pub fn is_active(store: &EntityStore, key: EntityKey) -> bool {
    flag(store, key, crate::metadata::creaking::IS_ACTIVE, false)
}

/// `Creaking.checkCanMove` with the sounds of `aiStep`, `activate` and `deactivate`. `players`
/// are those it may attack; `gaze` is where one looks and whether it wears a carved pumpkin.
pub fn check_can_move(
    store: &mut EntityStore,
    key: EntityKey,
    start: Vec3,
    players: &[Target],
    gaze: impl Fn(Uuid) -> Option<crate::enderman::Gaze>,
    blocks: &impl BlockGetter,
    events: &mut Vec<MobEvent>,
) -> bool {
    let eye_height = mob::state(store, key).map_or(2.3, |s| f64::from(s.kind.props().eye_height));
    let was_active = is_active(store, key);
    let mut active = was_active;
    let mut can_move = true;
    let mut seen_by = false;
    for player in players {
        let distance_sqr = player.pos.distance_to_sqr(start);
        if distance_sqr > SIGHT_RANGE * SIGHT_RANGE {
            continue;
        }
        let gaze = gaze(player.uuid);
        // A pumpkin hides the gaze from an active one only.
        seen_by = true;
        let Some(gaze) = gaze.filter(|g| !(was_active && g.pumpkin)) else {
            continue;
        };
        let eye = crate::combat::eye_position(player.pos);
        let look = gaze.look.normalize();
        let watched = [eye_height, 0.5, eye_height / 2.0].into_iter().any(|up| {
            let to = Vec3::new(start.x, start.y + up, start.z) - eye;
            to.length_sqr() > 1.0e-6
                && look.dot(to.normalize()) > 0.5
                && crate::ai::has_line_of_sight(blocks, player.pos, 1.62, start)
        });
        if !watched {
            continue;
        }
        if was_active {
            can_move = false;
            break;
        }
        if distance_sqr < ACTIVATION_RANGE_SQR {
            active = true;
            can_move = false;
            break;
        }
    }
    if !seen_by {
        active = false;
    }
    let mut sound = |sound: &'static str| {
        events.push(MobEvent::Sound {
            at: start,
            sound,
            volume: 1.0,
            pitch: 1.0,
        });
    };
    if active != was_active {
        sound(if active {
            "minecraft:entity.creaking.activate"
        } else {
            "minecraft:entity.creaking.deactivate"
        });
    }
    let could_move = flag(store, key, crate::metadata::creaking::CAN_MOVE, true);
    if can_move != could_move {
        sound(if can_move {
            "minecraft:entity.creaking.unfreeze"
        } else {
            "minecraft:entity.creaking.freeze"
        });
    }
    if let Some(data) = store.data_mut(key) {
        data.metadata.set(
            crate::metadata::creaking::CAN_MOVE,
            MetaValue::Boolean(can_move),
        );
        data.metadata.set(
            crate::metadata::creaking::IS_ACTIVE,
            MetaValue::Boolean(active),
        );
    }
    can_move
}
