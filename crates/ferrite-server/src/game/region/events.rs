//! What players, blocks and vehicles of a region do for others to hear (vanilla 26.3
//! `Level.gameEvent` and its callers); `ears.rs` holds those who listen.
use super::{Player, Region};
use crate::game::{blocks::property, dispenser::Action, fx::FxMap, redstone::BlockCue, ride};
use ferrite_entity::{
    EntityKey, Flags,
    game_event::{self, Event, Source},
};
use ferrite_item::ItemStack;
use ferrite_math::Vec3;
use uuid::Uuid;

type Pos = [i32; 3];

fn short(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

fn is_liquid(name: &str) -> bool {
    matches!(name, "water" | "lava")
}

/// Which event a player who used `item` on a block that went from `old` to `new` causes.
pub(super) fn of_use(item: &str, old: u16, new: u16) -> Option<Event> {
    let name = |state: u16| Some(short(ferrite_data::blocks::state(state)?.0));
    let (before, after, item) = (name(old)?, name(new)?, short(item));
    let changed = |key: &str| {
        let value = property(new, key);
        (value != property(old, key)).then_some(value?)
    };
    if old == new {
        return None;
    }
    if after == "carved_pumpkin" && before == "pumpkin" {
        return Some(Event::Shear);
    }
    if item == "bone_meal" {
        return Some(Event::ItemInteractFinish);
    }
    if before.ends_with("cauldron") && after.ends_with("cauldron") {
        let level = |state| match property(state, "level") {
            Some(level) => level.parse().unwrap_or(0),
            None if name(state) == Some("cauldron") => 0,
            None => 3,
        };
        return match level(new).cmp(&level(old)) {
            std::cmp::Ordering::Greater => Some(Event::FluidPlace),
            std::cmp::Ordering::Less if matches!(item, "bucket" | "glass_bottle") => {
                Some(Event::FluidPickup)
            }
            // `LayeredCauldronBlock.lowerFillLevel`: something was washed.
            std::cmp::Ordering::Less => Some(Event::BlockChange),
            std::cmp::Ordering::Equal => None,
        };
    }
    if before != after {
        let props = ferrite_data::block_props::get(old);
        return Some(if ferrite_data::block_props::get(new).is_air {
            match before {
                "tnt" => Event::PrimeFuse,
                "powder_snow" if item == "bucket" => Event::FluidPickup,
                _ if is_liquid(before) => Event::FluidPickup,
                _ => Event::BlockDestroy,
            }
        } else if is_liquid(after) {
            Event::FluidPlace
        } else if props.is_air || props.fluid.is_some() || item == after || replaced(before) {
            Event::BlockPlace
        } else {
            Event::BlockChange
        });
    }
    if matches!(
        after,
        "repeater" | "comparator" | "redstone_wire" | "note_block" | "end_portal_frame"
    ) || after.ends_with("_bed")
    {
        return None;
    }
    if let Some(open) = changed("open") {
        return Some(if open == "true" {
            Event::BlockOpen
        } else {
            Event::BlockClose
        });
    }
    if let Some(powered) = changed("powered") {
        return Some(if powered == "true" {
            Event::BlockActivate
        } else {
            Event::BlockDeactivate
        });
    }
    if let Some(wet) = changed("waterlogged") {
        return Some(if wet == "true" {
            Event::FluidPlace
        } else {
            Event::FluidPickup
        });
    }
    if changed("bites").is_some() {
        return Some(Event::Eat);
    }
    if changed("honey_level") == Some("0") {
        return Some(if item == "shears" {
            Event::Shear
        } else {
            Event::FluidPickup
        });
    }
    // One more candle, slab, layer, egg or vine on the block.
    Some(if item == after {
        Event::BlockPlace
    } else {
        Event::BlockChange
    })
}

/// Plants and layers a block may be set in.
fn replaced(name: &str) -> bool {
    ferrite_data::tags::contains("block", "minecraft:replaceable", name)
}

/// The event that goes with the sound of a block that redstone or a mob moved.
fn of_sound(sound: &str) -> Option<Event> {
    let (_, last) = sound.rsplit_once('.')?;
    Some(match last {
        "open" => Event::BlockOpen,
        "close" => Event::BlockClose,
        "click_on" | "activate" | "extend" => Event::BlockActivate,
        "click_off" | "deactivate" | "contract" => Event::BlockDeactivate,
        "attach" => Event::BlockAttach,
        "detach" => Event::BlockDetach,
        "use" => Event::BlockChange,
        _ => return None,
    })
}

/// A sound of a block as an event of it.
pub(super) fn post_sound(pos: Pos, sound: &str, state: Option<u16>) {
    if let Some(event) = of_sound(sound) {
        game_event::post_block(event, pos, None, state);
    }
}

/// What a dispenser did with its item (`DispenseItemBehavior`).
pub(super) fn post_dispensed(action: &Action, dispenser: Pos) {
    let (event, at, state) = match action {
        Action::Many(list) => {
            for each in list {
                post_dispensed(each, dispenser);
            }
            return;
        }
        Action::Fallback(inner) | Action::Overflow(inner) => {
            return post_dispensed(inner, dispenser);
        }
        Action::PlaceBlock { pos, state }
        | Action::PlaceShulker { pos, state, .. }
        | Action::ReplaceBlock { pos, state, .. } => {
            let placed = ferrite_data::blocks::state(*state).map_or("air", |(name, _)| short(name));
            if placed == "air" {
                (Event::FluidPickup, *pos, None)
            } else if is_liquid(placed) || placed == "powder_snow" {
                (Event::FluidPlace, *pos, None)
            } else {
                (Event::BlockPlace, *pos, Some(*state))
            }
        }
        Action::Ignite { at, place, tnt, .. } => match place {
            Some(state) => (Event::BlockPlace, *at, Some(*state)),
            None if *tnt => (Event::PrimeFuse, *at, None),
            None => return,
        },
        Action::Tnt { at, .. } | Action::ReleaseMob { at, .. } => (Event::EntityPlace, *at, None),
        Action::SpawnMob { .. } => (Event::EntityPlace, dispenser, None),
        Action::Shear { at, .. } | Action::HarvestHive { at, comb: true, .. } => {
            (Event::Shear, *at, None)
        }
        Action::HarvestHive { .. } => (Event::FluidPickup, dispenser, None),
        _ => return,
    };
    game_event::post_block(event, at, None, state);
}

/// `Entity.moveDist` and `nextStep` of a player, and what the last tick saw of them.
#[derive(Debug, Default)]
pub(in super::super) struct Pace {
    walked: f32,
    stepped: f32,
    in_water: bool,
    using: bool,
    glided: u32,
    /// Moved over the ground since the listeners last looked (`Block.stepOn`).
    trod: bool,
}

impl Pace {
    pub(super) fn take_tread(&mut self) -> bool {
        std::mem::take(&mut self.trod)
    }
}

impl Player {
    pub(super) fn event_source(&self) -> Source {
        Source {
            careful: self.sneaking,
            ..Source::new(self.uuid)
        }
    }

    pub(super) fn feet(&self) -> Vec3 {
        let [x, y, z] = self.pos;
        Vec3::new(x, y, z)
    }

    /// `Entity.gameEvent` of this player.
    pub(in super::super) fn post(&self, event: Event) {
        game_event::post(event, self.feet(), Some(self.event_source()), None);
    }

    /// `Level.gameEvent(player, event, pos)`.
    pub(in super::super) fn post_at(&self, event: Event, pos: Pos, state: Option<u16>) {
        game_event::post_block(event, pos, Some(self.event_source()), state);
    }

    /// `Player.applyMovementEmissionAndPlaySound` after a move from `from`.
    pub(super) fn emit_steps(&mut self, from: [f64; 3], ground: bool) {
        if !game_event::heard()
            || self.gamemode == 3
            || self.survival.dead
            || ride::vehicle_of(self.uuid).is_some()
        {
            return;
        }
        self.look.pace.trod |= ground;
        if self.flying || ground && self.sneaking {
            return;
        }
        let [x, y, z] = self.pos;
        let delta = [x - from[0], y - from[1], z - from[2]];
        let block = |height: f64| {
            let at = [x, height, z].map(|axis| axis.floor() as i32);
            (self.source.as_ref())
                .and_then(|source| source.block(at[0], at[1], at[2]))
                .and_then(|state| u16::try_from(state).ok())
                .filter(|state| !ferrite_data::block_props::get(*state).is_air)
        };
        // A fence reaches half a block above its own cell.
        let support = block(y - 1.0e-5).or_else(|| block(y - 0.5).filter(|_| ground));
        let climbs = support
            .and_then(ferrite_data::blocks::state)
            .is_some_and(|(name, _)| {
                ferrite_data::tags::contains("block", "minecraft:climbable", name)
            });
        let flat = delta[0].hypot(delta[2]);
        let moved = if climbs { flat.hypot(delta[1]) } else { flat };
        let pace = &mut self.look.pace;
        pace.walked += (moved * 0.6) as f32;
        if pace.walked <= pace.stepped + 1.0 || support.is_none() && !ground {
            return;
        }
        let event = if (ground || climbs || self.sneaking && delta[1] == 0.0) && !self.swimming {
            Event::Step
        } else if pace.in_water {
            Event::Swim
        } else {
            return;
        };
        pace.stepped = pace.walked.floor();
        let state = support.filter(|_| event == Event::Step);
        game_event::post(event, self.feet(), Some(self.event_source()), state);
    }

    /// What is heard of a player once a tick: a landing, a splash, gliding and an item that is
    /// no longer in use.
    pub(super) fn emit_tick(&mut self, in_water: bool, landed_on: Option<u16>) {
        let using = self.using_bow
            || self.blocking
            || self.using_kinetic
            || self.survival.eating.is_some()
            || self.survival.using_spyglass;
        let pace = &mut self.look.pace;
        let splashed = in_water && !std::mem::replace(&mut pace.in_water, in_water);
        pace.in_water = in_water;
        let finished = !using && pace.using;
        pace.using = using;
        pace.glided = if self.gliding { pace.glided + 1 } else { 0 };
        let glides = pace.glided > 0 && pace.glided.is_multiple_of(10);
        if !game_event::heard() {
            return;
        }
        if landed_on.is_some() && !in_water && !self.flying {
            let source = Some(self.event_source());
            game_event::post(Event::HitGround, self.feet(), source, landed_on);
        }
        for (happened, event) in [
            (splashed, Event::Splash),
            (glides, Event::ElytraGlide),
            (finished, Event::ItemInteractFinish),
        ] {
            if happened {
                self.post(event);
            }
        }
    }

    /// What using an item on a block did, for whoever hears it.
    pub(super) fn emit_use(&self, item: &ItemStack, at: Pos, old: u16, new: u16) {
        let name = item.name().unwrap_or("minecraft:air");
        let Some(event) = of_use(name, old, new) else {
            return;
        };
        match event {
            // `ItemStack.causeUseVibration`: the last one of a stack is gone by then.
            Event::ItemInteractFinish if item.count <= 1 => {}
            Event::ItemInteractFinish => self.post(event),
            Event::BlockDestroy => self.post_at(event, at, Some(old)),
            _ => self.post_at(event, at, Some(new)),
        }
    }

    /// Something went into or out of a block that looks the same afterwards.
    pub(super) fn emit_unseen_use(&self, at: Pos, state: Option<u32>) {
        let name = (state.and_then(|state| u16::try_from(state).ok()))
            .and_then(ferrite_data::blocks::state)
            .map_or("", |(name, _)| short(name));
        if matches!(name, "decorated_pot" | "jukebox" | "lectern") {
            self.post_at(Event::BlockChange, at, None);
        } else if name.ends_with("_shelf") {
            self.post_at(Event::ItemInteractFinish, at, None);
        }
    }
}

/// A vehicle's way since it was last heard.
#[derive(Debug, Clone, Copy)]
pub(super) struct Ride {
    at: Vec3,
    moved: f32,
    stepped: f32,
    afloat: bool,
}

impl Region {
    /// What redstone did to a block, with whoever stands on a pressure plate as its cause.
    pub(super) fn emit_cue(&self, cue: &BlockCue, state: Option<u16>) {
        if !game_event::heard() {
            return;
        }
        let Some(event) = of_sound(&cue.sound) else {
            return;
        };
        let presser = (cue.sound.ends_with("pressure_plate.click_on"))
            .then(|| self.presser(cue.pos))
            .flatten();
        game_event::post_block(event, cue.pos, presser, state);
    }

    fn presser(&self, pos: Pos) -> Option<Source> {
        let [x, y, z] = pos.map(f64::from);
        let plate = ferrite_math::AABB::new(x, y, z, x + 1.0, y + 0.25, z + 1.0);
        let player = self.players.values().find(|player| {
            let [px, py, pz] = player.pos;
            player.gamemode != 3
                && px + 0.3 > x
                && px - 0.3 < x + 1.0
                && pz + 0.3 > z
                && pz - 0.3 < z + 1.0
                && py < y + 0.25
                && py + 1.8 > y
        });
        player.map(Player::event_source).or_else(|| {
            let key = *self.entities.query_vec(plate).first()?;
            self.entities.data(key).map(Source::of)
        })
    }

    /// `ServerGamePacketListenerImpl.handleInteract` of `uuid` on the entity `id` did something.
    pub(super) fn emit_interaction(&self, uuid: Uuid, id: i32, held: Option<&str>, opened: bool) {
        if !game_event::heard() {
            return;
        }
        let (Some(player), Some(key)) = (self.players.get(&uuid), self.entities.key_of(id)) else {
            return;
        };
        let (Some(at), Some(data)) = (self.entities.pos(key), self.entities.data(key)) else {
            return;
        };
        let source = Some(player.event_source());
        let kind = short(ferrite_data::entity_props::get(data.kind).key);
        let event = if data.mob.is_some() {
            if held == Some("minecraft:shears") {
                Event::Shear
            } else {
                Event::EntityInteract
            }
        } else if opened {
            Event::ContainerOpen
        } else if kind.ends_with("item_frame") {
            Event::BlockChange
        } else if kind == "armor_stand" {
            game_event::post(Event::Equip, at, Some(Source::of(data)), None);
            return;
        } else {
            return;
        };
        game_event::post(event, at, source, None);
    }

    /// `Entity.startRiding` and `stopRiding`.
    pub(super) fn emit_rides(&self) {
        let here = |uuid: Uuid| {
            self.players.contains_key(&uuid)
                || self.entities.data_slice().iter().any(|e| e.uuid == uuid)
        };
        let mut rides = ride::take_heard();
        rides.extend(ride::take_elsewhere(here));
        for (rider, vehicle, on) in rides {
            let place = |uuid: Uuid| {
                self.players.get(&uuid).map(Player::feet).or_else(|| {
                    let all = self.entities.data_slice();
                    let index = all.iter().position(|data| data.uuid == uuid)?;
                    self.entities.positions().get(index).copied()
                })
            };
            let Some(at) = place(vehicle).or_else(|| place(rider)) else {
                continue;
            };
            let event = if on {
                Event::EntityMount
            } else {
                Event::EntityDismount
            };
            game_event::post(event, at, Some(Source::new(rider)), None);
        }
    }

    /// Carts on rails and boats, and everyone who got on or off something.
    pub(super) fn emit_vehicles(&mut self, rides: &mut FxMap<Uuid, Ride>) {
        if !game_event::heard() {
            rides.clear();
            return;
        }
        self.emit_rides();
        let keys: Vec<EntityKey> = (self.entities.keys().iter().copied())
            .filter(|&key| {
                (self.entities.data(key))
                    .is_some_and(|data| data.minecart.is_some() || data.boat.is_some())
            })
            .collect();
        let mut seen = FxMap::default();
        for key in keys {
            let (Some(at), Some(data), Some(flags)) = (
                self.entities.pos(key),
                self.entities.data(key),
                self.entities.flags(key),
            ) else {
                continue;
            };
            let afloat = data.boat.is_some_and(|boat| boat.afloat);
            let mut ride = rides.get(&data.uuid).copied().unwrap_or(Ride {
                at,
                moved: 0.0,
                stepped: 0.0,
                afloat,
            });
            ride.moved += ((at.x - ride.at.x).hypot(at.z - ride.at.z) * 0.6) as f32;
            ride.at = at;
            if ride.moved > ride.stepped + 1.0 {
                ride.stepped = ride.moved.floor();
                let event = if afloat {
                    Some(Event::Swim)
                } else if data.minecart.is_some() || flags.has(Flags::ON_GROUND) {
                    Some(Event::Step)
                } else {
                    None
                };
                if let Some(event) = event {
                    game_event::post_from(event, &self.entities, key, None);
                }
            }
            if afloat && !ride.afloat {
                game_event::post_from(Event::Splash, &self.entities, key, None);
            }
            ride.afloat = afloat;
            seen.insert(data.uuid, ride);
        }
        *rides = seen;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn using_an_item_on_a_block_causes_vanillas_event() {
        let state = |name: &str, props: &[(&str, &str)]| {
            let first = ferrite_data::blocks::default_state(name).unwrap();
            if props.is_empty() {
                first
            } else {
                crate::game::blocks::with_props(first, props).unwrap()
            }
        };
        let plain = |name: &str| state(name, &[]);
        let open = |open| state("oak_door", &[("open", open)]);
        let lever = |on| state("lever", &[("powered", on)]);
        for (item, old, new, event) in [
            ("stone", 0, plain("stone"), Some(Event::BlockPlace)),
            (
                "stone",
                plain("short_grass"),
                plain("stone"),
                Some(Event::BlockPlace),
            ),
            ("water_bucket", 0, plain("water"), Some(Event::FluidPlace)),
            ("bucket", plain("lava"), 0, Some(Event::FluidPickup)),
            ("flint_and_steel", plain("tnt"), 0, Some(Event::PrimeFuse)),
            (
                "stone_hoe",
                plain("dirt"),
                plain("farmland"),
                Some(Event::BlockChange),
            ),
            (
                "shears",
                plain("pumpkin"),
                plain("carved_pumpkin"),
                Some(Event::Shear),
            ),
            ("air", open("false"), open("true"), Some(Event::BlockOpen)),
            ("air", open("true"), open("false"), Some(Event::BlockClose)),
            (
                "air",
                lever("false"),
                lever("true"),
                Some(Event::BlockActivate),
            ),
            (
                "air",
                plain("repeater"),
                state("repeater", &[("delay", "2")]),
                None,
            ),
            (
                "water_bucket",
                plain("cauldron"),
                state("water_cauldron", &[("level", "3")]),
                Some(Event::FluidPlace),
            ),
            (
                "glass_bottle",
                state("water_cauldron", &[("level", "3")]),
                state("water_cauldron", &[("level", "2")]),
                Some(Event::FluidPickup),
            ),
            (
                "air",
                plain("cake"),
                state("cake", &[("bites", "1")]),
                Some(Event::Eat),
            ),
            (
                "candle",
                plain("candle"),
                state("candle", &[("candles", "2")]),
                Some(Event::BlockPlace),
            ),
            (
                "bone_meal",
                plain("short_grass"),
                plain("tall_grass"),
                Some(Event::ItemInteractFinish),
            ),
        ] {
            assert_eq!(of_use(item, old, new), event, "{item} {old} {new}");
        }
    }

    #[test]
    fn redstone_sounds_name_their_events() {
        for (sound, event) in [
            ("minecraft:block.iron_door.open", Some(Event::BlockOpen)),
            (
                "minecraft:block.stone_button.click_off",
                Some(Event::BlockDeactivate),
            ),
            ("minecraft:block.tripwire.detach", Some(Event::BlockDetach)),
            ("minecraft:block.piston.extend", Some(Event::BlockActivate)),
            ("minecraft:block.lava.pop", None),
        ] {
            assert_eq!(of_sound(sound), event);
        }
    }
}
