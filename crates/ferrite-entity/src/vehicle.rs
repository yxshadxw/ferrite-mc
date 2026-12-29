//! Boats and minecarts (vanilla `AbstractBoat` / `AbstractMinecart`).
//!
//! These are non-living vehicles: they use the ordinary entity store and the shared block
//! collision physics, and `/ride` already steers any vehicle without a mob state through the
//! rider's `move_vehicle` packets. This module supplies the entity records, the verified 26.3
//! synched-data defaults, and the minimal server-side motion when nobody is steering.

use crate::metadata::{boat as boat_meta, minecart as minecart_meta, vehicle as vehicle_meta};
use crate::physics::{self, BlockGetter};
use crate::push::{self, Riders};
use crate::store::{EntityData, EntityRecord, EntityStore, Flags};
use crate::{allocate_id, random_uuid};
use ferrite_math::Vec3;
use ferrite_protocol::packets::play::MetaValue;

/// Vanilla boat box.
pub const BOAT_WIDTH: f64 = 1.375;
pub const BOAT_HEIGHT: f64 = 0.5625;
/// Vanilla minecart box.
pub const MINECART_WIDTH: f64 = 0.98;
pub const MINECART_HEIGHT: f64 = 0.7;

/// The bare path of a namespaced entity key.
fn bare(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

/// All 22 vanilla 26.3 boat, chest-boat, and bamboo-raft entity keys.
pub const ALL_BOAT_TYPES: [&str; 22] = [
    "oak_boat",
    "oak_chest_boat",
    "spruce_boat",
    "spruce_chest_boat",
    "birch_boat",
    "birch_chest_boat",
    "jungle_boat",
    "jungle_chest_boat",
    "acacia_boat",
    "acacia_chest_boat",
    "dark_oak_boat",
    "dark_oak_chest_boat",
    "mangrove_boat",
    "mangrove_chest_boat",
    "cherry_boat",
    "cherry_chest_boat",
    "pale_oak_boat",
    "pale_oak_chest_boat",
    "poplar_boat",
    "poplar_chest_boat",
    "bamboo_raft",
    "bamboo_chest_raft",
];

/// All 7 vanilla 26.3 minecart entity keys.
pub const ALL_MINECART_TYPES: [&str; 7] = [
    "minecart",
    "chest_minecart",
    "hopper_minecart",
    "furnace_minecart",
    "tnt_minecart",
    "command_block_minecart",
    "spawner_minecart",
];

/// Vanilla `MinecartFurnace.FUEL_TICKS_PER_ITEM`: one coal or charcoal burns for 3600 ticks.
pub const FUEL_TICKS_PER_ITEM: i32 = 3600;
/// Vanilla `MinecartFurnace.MAX_FUEL_TICKS`.
pub const MAX_FUEL_TICKS: i32 = 32000;

/// The last paddle input a client sent for a boat (`ServerboundPaddleBoatPacket`).
/// Vanilla stores this on `AbstractBoat` and mirrors it into the paddle metadata.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BoatState {
    pub left: bool,
    pub right: bool,
    /// Whether the hull was in water last tick.
    pub afloat: bool,
    /// Where the hull was last tick (`AbstractBoat.status`), `None` before the first.
    pub status: Option<BoatStatus>,
    /// `AbstractBoat.lastYd`: the vertical speed of the last move.
    pub last_fall: f64,
    /// Ticks with water over the whole hull (`AbstractBoat.outOfControlTicks`).
    pub out_of_control: u8,
}

/// `AbstractBoat.Status`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BoatStatus {
    /// The surface is at this height.
    InWater(f64),
    UnderWater,
    UnderFlowingWater,
    /// The mean friction of the ground.
    OnLand(f32),
    InAir,
}

/// `AbstractBoat.outOfControlTicks` from which a sunken boat throws its riders out.
pub const OUT_OF_CONTROL_TICKS: u8 = 60;

/// Persistent per-type minecart state (vanilla `MinecartFurnace`, `MinecartSpawner` and
/// `MinecartCommandBlock`). Ordinary carts carry the default value so `/data` and the sidecar
/// save can round-trip the vanilla keys.
#[derive(Debug, Clone, Default)]
pub struct MinecartState {
    /// `MinecartFurnace.Fuel`, in ticks.
    pub fuel: i32,
    /// `MinecartFurnace.PushX`/`PushZ`: the horizontal direction the furnace pushes while lit.
    pub push: Vec3,
    /// `MinecartCommandBlock.lastActivated`, compared with `tickCount` for the 4-tick throttle.
    pub last_activated: u32,
    /// `BaseSpawner` NBT (`SpawnData`, `Delay`, ...) carried by a `spawner_minecart`.
    pub spawner: Option<ferrite_nbt::Compound>,
    /// `BaseCommandBlock` NBT (`Command`, `LastOutput`, ...) carried by a `command_block_minecart`.
    pub command: Option<ferrite_nbt::Compound>,
    /// `MinecartTNT.fuse`: ticks until a lit cart blows up, `None` while it is not lit.
    pub fuse: Option<i32>,
    /// `MinecartTNT.explosion_power` and `explosion_speed_factor` when they are not the defaults.
    pub explosion_power: Option<f32>,
    pub explosion_speed_factor: Option<f32>,
    /// The opposite of `MinecartHopper.Enabled`.
    pub hopper_off: bool,
    /// `Entity.fallDistance`; only a TNT cart cares.
    pub fall_distance: f64,
    /// `Entity.wasTouchingWater`: water slows a cart from the next tick on.
    pub in_water: bool,
    /// `AbstractMinecart.flipped`: the cart looks against the way it rolls.
    pub flipped: bool,
}

impl MinecartState {
    /// Vanilla `MinecartFurnace.addFuel`: accepts one item while the cart stays at or below the
    /// 32000-tick cap, and a lit one is pushed away from the player.
    pub fn add_furnace_fuel(&mut self, cart: Vec3, from: Vec3) -> bool {
        if self.fuel + FUEL_TICKS_PER_ITEM > MAX_FUEL_TICKS {
            return false;
        }
        self.fuel += FUEL_TICKS_PER_ITEM;
        self.push = Vec3::new(cart.x - from.x, 0.0, cart.z - from.z);
        true
    }
}

/// Side effects emitted by functional minecarts during [`tick_vehicles_full`].
#[derive(Debug, Clone, PartialEq)]
pub enum VehicleEvent {
    /// A `tnt_minecart` is due to blow up (`MinecartTNT.explode`): the squared speed adds to its
    /// power. The cart itself is removed by the region when the `tnt_explodes` rule allows it.
    TntExplode {
        cart: crate::EntityKey,
        speed_sqr: f64,
    },
    /// A powered activator rail lit a `tnt_minecart` (`MinecartTNT.primeFuse`).
    TntPrime { cart: crate::EntityKey },
    /// A `hopper_minecart` looks for items this tick (`MinecartHopper.tryConsumeItems`).
    HopperSuck { cart: crate::EntityKey },
    /// Lava, fire, a cactus or its own flames hurt the vehicle.
    Hurt {
        vehicle: crate::EntityKey,
        damage: f32,
        /// `#minecraft:is_fire`, which lights a TNT cart.
        fire: bool,
        /// `Entity.lavaHurt` hisses.
        hiss: bool,
    },
    /// A powered activator rail throws the riders out of a plain minecart.
    Eject { vehicle: uuid::Uuid },
    /// A `command_block_minecart` on a powered activator rail is due to run its command; the
    /// owning region executes it and writes `LastOutput`/`SuccessCount` back.
    CommandBlockActivate { entity: i32, pos: Vec3 },
}

/// Whether a vehicle key has a 27-slot chest/hopper container.
pub fn is_chest_vehicle(name: &str) -> bool {
    let n = bare(name);
    n.ends_with("_chest_boat")
        || n == "bamboo_chest_raft"
        || matches!(n, "chest_minecart" | "hopper_minecart")
}

/// Whether an entity key is a boat or raft type.
pub fn is_boat_name(name: &str) -> bool {
    let name = bare(name);
    name.ends_with("_boat") || name.ends_with("_raft")
}

/// Whether an entity key is a minecart type.
pub fn is_minecart_name(name: &str) -> bool {
    bare(name).ends_with("minecart")
}

/// Whether `/summon` should construct this key as a vehicle.
pub fn is_vehicle_name(name: &str) -> bool {
    is_boat_name(name) || is_minecart_name(name)
}

/// A new boat at `pos` facing `yaw`.
pub fn new_boat(name: &str, pos: Vec3, yaw: f32) -> Option<EntityRecord> {
    if !is_boat_name(name) {
        return None;
    }
    let props = ferrite_data::entity_props::by_name(name)?;
    let mut data = EntityData::new(
        allocate_id(),
        random_uuid(),
        props.id,
        f64::from(props.width),
        f64::from(props.height),
    );
    data.yaw = yaw;
    data.head_yaw = yaw;
    apply_metadata(&mut data);
    data.boat = Some(BoatState::default());
    Some(EntityRecord {
        pos,
        vel: Vec3::ZERO,
        flags: Flags::default(),
        data,
    })
}

/// Defines the verified synched-data defaults for a loaded vehicle. Used by both `new_*` and the
/// NBT loader so a restart does not strip the vehicle metadata.
pub fn apply_metadata(data: &mut EntityData) {
    data.metadata.define(vehicle_meta::HURT, MetaValue::Int(0));
    data.metadata
        .define(vehicle_meta::HURT_DIR, MetaValue::Int(1));
    data.metadata
        .define(vehicle_meta::DAMAGE, MetaValue::Float(0.0));
    let key = ferrite_data::entity_props::get(data.kind).key;
    if is_boat_name(key) {
        data.metadata
            .define(boat_meta::PADDLE_LEFT, MetaValue::Boolean(false));
        data.metadata
            .define(boat_meta::PADDLE_RIGHT, MetaValue::Boolean(false));
        data.metadata
            .define(boat_meta::BUBBLE_TIME, MetaValue::Int(0));
    } else if is_minecart_name(key) {
        data.metadata
            .define(minecart_meta::DISPLAY_OFFSET, MetaValue::Int(0));
        if bare(key) == "furnace_minecart" {
            data.metadata
                .define(minecart_meta::FURNACE_FUEL, MetaValue::Boolean(false));
        }
    }
}

/// A new minecart at `pos`.
pub fn new_minecart(name: &str, pos: Vec3) -> Option<EntityRecord> {
    if !is_minecart_name(name) {
        return None;
    }
    let props = ferrite_data::entity_props::by_name(name)?;
    let mut data = EntityData::new(
        allocate_id(),
        random_uuid(),
        props.id,
        f64::from(props.width),
        f64::from(props.height),
    );
    apply_metadata(&mut data);
    data.minecart = Some(MinecartState::default());
    Some(EntityRecord {
        pos,
        vel: Vec3::ZERO,
        flags: Flags::default(),
        data,
    })
}

/// The vehicle record for a `/summon` key.
pub fn new_vehicle(name: &str, pos: Vec3, yaw: f32) -> Option<EntityRecord> {
    if is_boat_name(name) {
        new_boat(name, pos, yaw)
    } else {
        new_minecart(name, pos)
    }
}

/// Ticks every boat and minecart when no rider steers anything (tests and callers without a
/// ride table).
pub fn tick_vehicles(store: &mut EntityStore, blocks: &impl BlockGetter) {
    tick_vehicles_with_riders(store, blocks, &|_| false);
}

/// Ticks every boat and minecart. A boat with a rider is already moved by the rider's
/// `move_vehicle` packet earlier in the region tick, so its physics is skipped and only the
/// paddle animation is updated; minecarts keep rolling under their own physics.
pub fn tick_vehicles_with_riders(
    store: &mut EntityStore,
    blocks: &impl BlockGetter,
    riders: &impl Riders,
) {
    let _ = tick_vehicles_full(store, blocks, riders);
}

/// [`tick_vehicles_with_riders`] plus functional minecart side effects (`tnt_minecart`
/// detonation on powered activator rails, `hopper_minecart` item pickup, `furnace_minecart`
/// coal propulsion).
pub fn tick_vehicles_full(
    store: &mut EntityStore,
    blocks: &impl BlockGetter,
    riders: &impl Riders,
) -> Vec<VehicleEvent> {
    tick_vehicles_full_with_speed(store, blocks, riders, 8.0)
}

/// [`tick_vehicles_full`] with the `max_minecart_speed` game rule. The rule is in blocks per
/// second; physics works in blocks per tick.
pub fn tick_vehicles_full_with_speed(
    store: &mut EntityStore,
    blocks: &impl BlockGetter,
    riders: &impl Riders,
    max_minecart_speed: f64,
) -> Vec<VehicleEvent> {
    let mut events = Vec::new();
    if !store.has_vehicles() {
        return events;
    }
    let keys = store.keys().to_vec();
    for key in keys {
        let Some(data) = store.data(key) else {
            continue;
        };
        if data.mob.is_some() || store.flags(key).is_some_and(|f| f.has(Flags::REMOVED)) {
            continue;
        }
        let uuid = data.uuid;
        let key_name = ferrite_data::entity_props::get(data.kind).key;
        if is_vehicle_name(key_name)
            && let Some(data) = store.data_mut(key)
        {
            recover(data);
        }
        if is_boat_name(key_name) {
            let from = store.pos(key).unwrap_or_default();
            tick_boat(store, key, blocks, riders);
            hold(store, key, from, blocks);
            touch_blocks(store, key, blocks, &mut events);
            push::boat_meets(store, key, riders);
        } else if is_minecart_name(key_name) {
            let short_name = bare(key_name);
            let ridden = riders.crew(uuid) > 0;
            let activator = tick_minecart(
                store,
                key,
                blocks,
                short_name,
                max_minecart_speed,
                riders,
                &mut events,
            );
            if short_name == "minecart" && activator == Some(true) {
                // `Minecart.activateMinecart`: riders get off and the cart shakes.
                if ridden {
                    events.push(VehicleEvent::Eject { vehicle: uuid });
                }
                if let Some(data) = store.data_mut(key)
                    && int_meta(data, vehicle_meta::HURT) == 0
                {
                    shake(data);
                    data.metadata
                        .set(vehicle_meta::DAMAGE, MetaValue::Float(50.0));
                }
            } else if short_name == "tnt_minecart" {
                tick_tnt(store, key, activator == Some(true), &mut events);
            } else if short_name == "hopper_minecart" {
                // `MinecartHopper.activateMinecart`: a powered activator rail locks the hopper.
                let off = store
                    .data_mut(key)
                    .and_then(|data| data.minecart.as_mut())
                    .is_some_and(|state| {
                        if let Some(powered) = activator {
                            state.hopper_off = powered;
                        }
                        state.hopper_off
                    });
                if !off {
                    events.push(VehicleEvent::HopperSuck { cart: key });
                }
            } else if short_name == "command_block_minecart"
                && activator == Some(true)
                && let Some(pos) = store.pos(key)
            {
                // Vanilla `MinecartCommandBlock.activateMinecart`: a powered activator rail
                // runs the command at most once every four ticks.
                let tick_count = store.data(key).map_or(0, |data| data.tick_count);
                let due = store
                    .data(key)
                    .and_then(|data| data.minecart.as_ref())
                    .is_some_and(|state| tick_count.saturating_sub(state.last_activated) >= 4);
                if due {
                    if let Some(state) = store.data_mut(key).and_then(|data| data.minecart.as_mut())
                    {
                        state.last_activated = tick_count;
                    }
                    events.push(VehicleEvent::CommandBlockActivate {
                        entity: store.data(key).map_or(0, |data| data.id),
                        pos,
                    });
                }
            }
        }
    }
    events
}

fn int_meta(data: &EntityData, index: u8) -> i32 {
    match data.metadata.get(index) {
        Some(MetaValue::Int(value)) => *value,
        _ => 0,
    }
}

/// `VehicleEntity.getDamage`: what the vehicle has taken; it breaks above 40.
pub fn damage_taken(data: &EntityData) -> f32 {
    match data.metadata.get(vehicle_meta::DAMAGE) {
        Some(MetaValue::Float(value)) => *value,
        _ => 0.0,
    }
}

/// `setHurtDir(-getHurtDir())` and `setHurtTime(10)`: the wobble clients draw.
fn shake(data: &mut EntityData) {
    let direction = if int_meta(data, vehicle_meta::HURT_DIR) < 0 {
        1
    } else {
        -1
    };
    data.metadata
        .set(vehicle_meta::HURT_DIR, MetaValue::Int(direction));
    data.metadata.set(vehicle_meta::HURT, MetaValue::Int(10));
}

/// What a hit did to a vehicle (`VehicleEntity.hurtServer`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VehicleHit {
    /// Not a vehicle, already gone or invulnerable.
    None,
    /// It shakes and stays.
    Shaken,
    /// It broke and drops its item (`destroy`).
    Destroyed,
    /// A player in creative mode removed it without a drop (`discard`).
    Discarded,
}

/// `VehicleEntity.hurtServer`. The caller removes a broken vehicle and drops its item.
pub fn hurt(
    store: &mut EntityStore,
    key: crate::EntityKey,
    amount: f32,
    instabuild: bool,
    ignites: bool,
) -> VehicleHit {
    if store
        .flags(key)
        .is_none_or(|flags| flags.has(Flags::REMOVED))
    {
        return VehicleHit::None;
    }
    let Some(data) = store.data_mut(key) else {
        return VehicleHit::None;
    };
    let name = ferrite_data::entity_props::get(data.kind).key;
    if !is_vehicle_name(name) {
        return VehicleHit::None;
    }
    shake(data);
    let total = damage_taken(data) + amount * 10.0;
    data.metadata
        .set(vehicle_meta::DAMAGE, MetaValue::Float(total));
    if instabuild {
        VehicleHit::Discarded
    } else if total > 40.0 || ignites && bare(name) == "tnt_minecart" {
        VehicleHit::Destroyed
    } else {
        VehicleHit::Shaken
    }
}

/// Keeps a vehicle whole after a hit that would have destroyed it.
pub fn spare(store: &mut EntityStore, key: crate::EntityKey) {
    if let Some(data) = store.data_mut(key) {
        data.metadata
            .set(vehicle_meta::DAMAGE, MetaValue::Float(40.0));
    }
}

/// `VehicleEntity.getDropItem`: boats and carts drop themselves; a command block or spawner cart
/// only the plain minecart.
pub fn drop_item(name: &str) -> Option<ferrite_item::ItemStack> {
    let name = match bare(name) {
        "command_block_minecart" | "spawner_minecart" => "minecart",
        other => other,
    };
    ferrite_item::ItemStack::from_name(&format!("minecraft:{name}"))
}

/// The start of `AbstractBoat.tick` and `AbstractMinecart.tick`: hurt time and damage wear off.
fn recover(data: &mut EntityData) {
    let hurt = int_meta(data, vehicle_meta::HURT);
    if hurt > 0 {
        data.metadata
            .set(vehicle_meta::HURT, MetaValue::Int(hurt - 1));
    }
    let damage = damage_taken(data);
    if damage > 0.0 {
        data.metadata
            .set(vehicle_meta::DAMAGE, MetaValue::Float(damage - 1.0));
    }
}

/// Webs, honey and the like act twice a tick on a vehicle.
fn hold(store: &mut EntityStore, key: crate::EntityKey, from: Vec3, blocks: &impl BlockGetter) {
    for _ in 0..2 {
        physics::touch_blocks(store, key, from, blocks);
    }
}

/// `Entity.baseTick` and the `entityInside` of the blocks the vehicle stands in: it burns, and
/// lava, fire and cacti hurt it.
fn touch_blocks(
    store: &mut EntityStore,
    key: crate::EntityKey,
    blocks: &impl BlockGetter,
    events: &mut Vec<VehicleEvent>,
) {
    let Some(area) = store.bbox(key) else {
        return;
    };
    let area = area.inflate(-1.0e-5, -1.0e-5, -1.0e-5);
    let (water, lava) = physics::fluid_heights(blocks, area);
    let (mut flames, mut cactus) = (0.0_f32, false);
    let min = [area.min.x, area.min.y, area.min.z].map(|axis| axis.floor() as i32);
    let max = [area.max.x, area.max.y, area.max.z].map(|axis| axis.floor() as i32);
    for x in min[0]..=max[0] {
        for y in min[1]..=max[1] {
            for z in min[2]..=max[2] {
                match blocks
                    .block_state(x, y, z)
                    .filter(|&state| state != 0)
                    .and_then(ferrite_data::blocks::state)
                    .map(|(name, _)| name)
                {
                    Some("minecraft:fire") => flames = flames.max(1.0),
                    Some("minecraft:soul_fire") => flames = flames.max(2.0),
                    Some("minecraft:cactus") => cactus = true,
                    _ => {}
                }
            }
        }
    }
    let Some(data) = store.data_mut(key) else {
        return;
    };
    let mut hurt = |damage, fire, hiss| {
        events.push(VehicleEvent::Hurt {
            vehicle: key,
            damage,
            fire,
            hiss,
        });
    };
    if data.burning > 0 {
        if data.burning % 20 == 0 && lava <= 0.0 {
            hurt(1.0, true, false);
        }
        data.burning -= 1;
    }
    if lava > 0.0 {
        data.burning = data.burning.max(300);
        hurt(4.0, true, true);
    } else if water > 0.0 {
        data.burning = 0;
    } else if flames > 0.0 {
        data.burning = data.burning.max(160);
        hurt(flames, true, false);
    }
    if cactus {
        hurt(1.0, false, false);
    }
    // The client draws the flames.
    let flags = match data.metadata.get(crate::metadata::base::SHARED_FLAGS) {
        Some(MetaValue::Byte(flags)) => *flags,
        _ => 0,
    };
    let lit = if data.burning > 0 {
        flags | 1
    } else {
        flags & !1
    };
    if lit != flags {
        data.metadata
            .set(crate::metadata::base::SHARED_FLAGS, MetaValue::Byte(lit));
    }
    if let Some(cart) = &mut data.minecart {
        if water > 0.0 {
            cart.fall_distance = 0.0;
        } else if lava > 0.0 {
            cart.fall_distance *= 0.5;
        }
    }
}

/// `MinecartTNT.tick` and `activateMinecart`.
fn tick_tnt(
    store: &mut EntityStore,
    key: crate::EntityKey,
    activated: bool,
    events: &mut Vec<VehicleEvent>,
) {
    let speed_sqr = store.vel(key).unwrap_or_default().horizontal_distance_sqr();
    let collided = store
        .flags(key)
        .is_some_and(|flags| flags.has(Flags::HORIZONTAL_COLLISION));
    let Some(state) = store.data_mut(key).and_then(|data| data.minecart.as_mut()) else {
        return;
    };
    if activated && state.fuse.is_none() {
        events.push(VehicleEvent::TntPrime { cart: key });
    }
    let due = match state.fuse.as_mut() {
        Some(fuse) if *fuse > 0 => {
            *fuse -= 1;
            false
        }
        Some(_) => true,
        None => false,
    };
    if due || collided && speed_sqr >= 0.01 {
        events.push(VehicleEvent::TntExplode {
            cart: key,
            speed_sqr,
        });
    }
}

/// Alternates a steered boat's paddle metadata, as `AbstractBoat` does while rowing.
fn animate_paddles(store: &mut EntityStore, key: crate::EntityKey) {
    let Some(data) = store.data_mut(key) else {
        return;
    };
    let input = data.boat.unwrap_or_default();
    data.metadata
        .set(boat_meta::PADDLE_LEFT, MetaValue::Boolean(input.left));
    data.metadata
        .set(boat_meta::PADDLE_RIGHT, MetaValue::Boolean(input.right));
}

fn clear_paddles(store: &mut EntityStore, key: crate::EntityKey) {
    if let Some(data) = store.data_mut(key) {
        data.metadata
            .set(boat_meta::PADDLE_LEFT, MetaValue::Boolean(false));
        data.metadata
            .set(boat_meta::PADDLE_RIGHT, MetaValue::Boolean(false));
        let boat = data.boat.get_or_insert_default();
        boat.left = false;
        boat.right = false;
    }
}

/// `AbstractBoat.tick` up to its move.
fn tick_boat(
    store: &mut EntityStore,
    key: crate::EntityKey,
    blocks: &impl BlockGetter,
    riders: &impl Riders,
) {
    let (Some(bbox), Some(uuid)) = (store.bbox(key), store.data(key).map(|data| data.uuid)) else {
        return;
    };
    let mut boat = store
        .data(key)
        .and_then(|data| data.boat)
        .unwrap_or_default();
    let before = boat.status;
    let status = boat_status(blocks, bbox);
    boat.status = Some(status);
    boat.out_of_control = match status {
        BoatStatus::UnderWater | BoatStatus::UnderFlowingWater => {
            boat.out_of_control.saturating_add(1)
        }
        _ => 0,
    };
    boat.afloat = matches!(
        status,
        BoatStatus::InWater(_) | BoatStatus::UnderWater | BoatStatus::UnderFlowingWater
    );
    // `Entity.baseTick`: the current takes the boat along.
    let vel = physics::drift(blocks, bbox, store.vel(key).unwrap_or_default());
    store.set_vel(key, vel);
    if let Some(data) = store.data_mut(key) {
        data.tick_count += 1;
    }
    if riders.steered(uuid) {
        // The rider's client moves it.
        store.set_vel(key, Vec3::ZERO);
        store.data_mut(key).unwrap().boat = Some(boat);
        animate_paddles(store, key);
        return;
    }
    float_boat(store, key, blocks, &mut boat, before);
    let vel = store.vel(key).unwrap_or_default();
    boat.last_fall = vel.y;
    let among = push::Among::new(store, key, vel, blocks, riders);
    physics::move_entity(store, key, vel, &among);
    store.data_mut(key).unwrap().boat = Some(boat);
    clear_paddles(store, key);
}

/// The blocks from the one `low` is in to the last below `high`.
fn cells(low: f64, high: f64) -> std::ops::Range<i32> {
    low.floor() as i32..high.ceil() as i32
}

/// `AbstractBoat.getStatus`.
fn boat_status(blocks: &impl BlockGetter, hull: ferrite_math::AABB) -> BoatStatus {
    // `isUnderwater`
    let top = hull.max.y + 0.001;
    let mut under = false;
    for x in cells(hull.min.x, hull.max.x) {
        for y in cells(hull.max.y, top) {
            for z in cells(hull.min.z, hull.max.z) {
                if let Some((height, source)) = physics::water_in(blocks, x, y, z)
                    && top < f64::from(y as f32 + height)
                {
                    if !source {
                        return BoatStatus::UnderFlowingWater;
                    }
                    under = true;
                }
            }
        }
    }
    if under {
        return BoatStatus::UnderWater;
    }
    // `checkInWater`
    let (mut level, mut inside) = (f64::MIN, false);
    for x in cells(hull.min.x, hull.max.x) {
        for y in cells(hull.min.y, hull.min.y + 0.001) {
            for z in cells(hull.min.z, hull.max.z) {
                if let Some((height, _)) = physics::water_in(blocks, x, y, z) {
                    let surface = f64::from(y as f32 + height);
                    level = level.max(surface);
                    inside |= hull.min.y < surface;
                }
            }
        }
    }
    if inside {
        return BoatStatus::InWater(level);
    }
    let friction = ground_friction(blocks, hull);
    if friction > 0.0 {
        BoatStatus::OnLand(friction)
    } else {
        BoatStatus::InAir
    }
}

/// `AbstractBoat.getGroundFriction`: the mean of the blocks right under the hull, not a number
/// without any.
fn ground_friction(blocks: &impl BlockGetter, hull: ferrite_math::AABB) -> f32 {
    let sole = ferrite_math::AABB::new(
        hull.min.x,
        hull.min.y - 0.001,
        hull.min.z,
        hull.max.x,
        hull.min.y,
        hull.max.z,
    );
    let wide = |low: f64, high: f64| low.floor() as i32 - 1..high.ceil() as i32 + 1;
    let (xs, ys, zs) = (
        wide(sole.min.x, sole.max.x),
        wide(sole.min.y, sole.max.y),
        wide(sole.min.z, sole.max.z),
    );
    let (mut sum, mut count) = (0.0_f32, 0_u32);
    for x in xs.clone() {
        for z in zs.clone() {
            let edges = u8::from(x == xs.start || x == xs.end - 1)
                + u8::from(z == zs.start || z == zs.end - 1);
            if edges == 2 {
                continue;
            }
            for y in ys.clone() {
                if edges > 0 && (y == ys.start || y == ys.end - 1) {
                    continue;
                }
                let state = blocks.block_state(x, y, z);
                let offset = Vec3::new(f64::from(x), f64::from(y), f64::from(z));
                let touches = physics::shape(state).iter().any(|b| {
                    let b = ferrite_math::AABB::new(b[0], b[1], b[2], b[3], b[4], b[5])
                        .move_by(offset)
                        .deflate_all(1.0E-7);
                    b.intersects(sole)
                });
                let lily = || {
                    state
                        .and_then(ferrite_data::blocks::state)
                        .is_some_and(|(name, _)| name == "minecraft:lily_pad")
                };
                if touches && !lily() {
                    sum += physics::friction(blocks, (x, y, z)) as f32;
                    count += 1;
                }
            }
        }
    }
    sum / count as f32
}

/// `AbstractBoat.getWaterLevelAbove`: the surface over a hull that fell into the water.
fn water_level_above(blocks: &impl BlockGetter, hull: ferrite_math::AABB, last_fall: f64) -> f32 {
    let rows = cells(hull.max.y, hull.max.y - last_fall);
    let end = rows.end;
    for y in rows {
        let mut level = 0.0_f32;
        'row: for x in cells(hull.min.x, hull.max.x) {
            for z in cells(hull.min.z, hull.max.z) {
                if let Some((height, _)) = physics::water_in(blocks, x, y, z) {
                    level = level.max(height);
                }
                if level >= 1.0 {
                    break 'row;
                }
            }
        }
        if level < 1.0 {
            return y as f32 + level;
        }
    }
    (end + 1) as f32
}

/// `AbstractBoat.floatBoat`.
fn float_boat(
    store: &mut EntityStore,
    key: crate::EntityKey,
    blocks: &impl BlockGetter,
    boat: &mut BoatState,
    before: Option<BoatStatus>,
) {
    let (Some(hull), Some(pos), Some(status)) = (store.bbox(key), store.pos(key), boat.status)
    else {
        return;
    };
    let mut vel = store.vel(key).unwrap_or_default();
    if before == Some(BoatStatus::InAir)
        && !matches!(status, BoatStatus::InAir | BoatStatus::OnLand(_))
    {
        // A hull that comes from the air is set on the surface at once.
        let level = water_level_above(blocks, hull, boat.last_fall);
        let y = f64::from(level - BOAT_HEIGHT as f32) + 0.101;
        if physics::no_collision(blocks, hull.move_by(Vec3::new(0.0, y - pos.y, 0.0))) {
            store.set_pos(key, Vec3::new(pos.x, y, pos.z));
            store.set_vel(key, Vec3::new(vel.x, 0.0, vel.z));
            boat.last_fall = 0.0;
        }
        boat.status = Some(BoatStatus::InWater(pos.y + BOAT_HEIGHT));
        return;
    }
    let mut gravity = store.gravity(key, GRAVITY);
    let (drag, buoyancy) = match status {
        BoatStatus::InWater(level) => (0.9_f32, (level - pos.y) / BOAT_HEIGHT),
        BoatStatus::UnderFlowingWater => {
            gravity = 7.0E-4;
            (0.9, 0.0)
        }
        BoatStatus::UnderWater => (0.45, f64::from(0.01_f32)),
        BoatStatus::InAir => (0.9, 0.0),
        BoatStatus::OnLand(friction) => (friction, 0.0),
    };
    vel.x *= f64::from(drag);
    vel.z *= f64::from(drag);
    vel.y -= gravity;
    if buoyancy > 0.0 {
        vel.y = (vel.y + buoyancy * (GRAVITY / 0.65)) * 0.75;
    }
    store.set_vel(key, vel);
}

/// Applies a client's paddle input to the boat with this UUID. Returns `false` when the UUID is
/// not a boat in this store (for example after a region transfer).
pub fn set_boat_input(store: &mut EntityStore, uuid: uuid::Uuid, left: bool, right: bool) -> bool {
    let Some(key) = store
        .keys()
        .iter()
        .copied()
        .find(|key| store.data(*key).is_some_and(|data| data.uuid == uuid))
    else {
        return false;
    };
    let Some(data) = store.data_mut(key) else {
        return false;
    };
    if !is_boat_name(ferrite_data::entity_props::get(data.kind).key) {
        return false;
    }
    let boat = data.boat.get_or_insert_default();
    boat.left = left;
    boat.right = right;
    true
}

/// `AbstractMinecart.getDefaultGravity` and `AbstractBoat.getDefaultGravity`.
const GRAVITY: f64 = 0.04;

/// `AbstractMinecart.tick` and `OldMinecartBehavior.tick`. Returns whether the activator rail the
/// cart was on is powered, `None` without one.
fn tick_minecart(
    store: &mut EntityStore,
    key: crate::EntityKey,
    blocks: &impl BlockGetter,
    name: &str,
    max_minecart_speed: f64,
    riders: &impl Riders,
    events: &mut Vec<VehicleEvent>,
) -> Option<bool> {
    let pos = store.pos(key).unwrap_or(Vec3::ZERO);
    let mut vel = store.vel(key).unwrap_or_default();
    let furnace = name == "furnace_minecart";
    let (uuid, yaw, state) = {
        let data = store.data(key)?;
        (data.uuid, data.yaw, data.minecart.as_ref())
    };
    let (mut fuel, push, in_water, mut flipped) = state
        .map_or((0, Vec3::ZERO, false, false), |state| {
            (state.fuel, state.push, state.in_water, state.flipped)
        });
    let mut roll = Roll {
        push: if furnace { push } else { Vec3::ZERO },
        furnace,
        in_water,
        ridden: riders.crew(uuid) > 0,
        // Blocks per tick (`max_minecart_speed` is in blocks per second, 8 by default).
        max: (max_minecart_speed.max(0.0) / 20.0)
            * if in_water { 0.5 } else { 1.0 }
            * match (furnace, in_water) {
                (true, true) => 0.75,
                (true, false) => 0.5,
                (false, _) => 1.0,
            },
    };
    vel.y -= store.gravity(key, if in_water { 0.005 } else { GRAVITY });
    let rail = rail_at(blocks, pos);
    if let Some(rail) = &rail {
        roll_on_rail(store, key, blocks, rail, pos, vel, &mut roll, riders);
        if let Some(cart) = store.data_mut(key).and_then(|data| data.minecart.as_mut()) {
            cart.fall_distance = 0.0;
        }
    } else {
        // `AbstractMinecart.comeOffTrack`.
        let on_ground = store
            .flags(key)
            .is_some_and(|flags| flags.has(Flags::ON_GROUND));
        vel.x = vel.x.clamp(-roll.max, roll.max);
        vel.z = vel.z.clamp(-roll.max, roll.max);
        if on_ground {
            vel = vel * 0.5;
        }
        store.set_vel(key, vel);
        let among = push::Among::new(store, key, vel, blocks, riders);
        physics::move_entity(store, key, vel, &among);
        let on_ground = store
            .flags(key)
            .is_some_and(|flags| flags.has(Flags::ON_GROUND));
        let dropped = pos.y - store.pos(key).unwrap_or(pos).y;
        if let Some(cart) = store.data_mut(key).and_then(|data| data.minecart.as_mut()) {
            // `Entity.checkFallDamage`, `MinecartTNT.causeFallDamage`.
            cart.fall_distance = (cart.fall_distance + dropped).max(0.0);
            if on_ground {
                let fallen = std::mem::take(&mut cart.fall_distance);
                if name == "tnt_minecart" && fallen >= 3.0 {
                    events.push(VehicleEvent::TntExplode {
                        cart: key,
                        speed_sqr: (fallen / 10.0).powi(2),
                    });
                }
            }
        }
        if !on_ground {
            let vel = store.vel(key).unwrap_or_default() * f64::from(0.95_f32);
            store.set_vel(key, vel);
        }
    }
    hold(store, key, pos, blocks);
    touch_blocks(store, key, blocks, events);
    // The cart looks along its way, never turning around on the spot.
    let now = store.pos(key).unwrap_or(pos);
    let (dx, dz) = (pos.x - now.x, pos.z - now.z);
    let mut turned = yaw % 360.0;
    if dx * dx + dz * dz > 0.001 {
        turned = (dz.atan2(dx) * 180.0 / std::f64::consts::PI) as f32;
        if flipped {
            turned += 180.0;
        }
    }
    let change = wrap_degrees(turned - yaw);
    if !(-170.0..170.0).contains(&change) {
        turned += 180.0;
        flipped = !flipped;
    }
    if let Some(data) = store.data_mut(key) {
        data.pitch = 0.0;
        data.yaw = turned % 360.0;
        data.head_yaw = data.yaw;
    }
    push::cart_meets(store, key, riders);
    // `Entity.updateFluidInteraction`: the current takes the cart along.
    let (mut water, mut vel) = (0.0, store.vel(key).unwrap_or_default());
    if let Some(bounds) = store.bbox(key) {
        let lava;
        (water, lava) = physics::fluid_heights(blocks, bounds);
        vel = physics::drift_at(blocks, bounds, vel, water, lava);
    }
    store.set_vel(key, vel);
    if let Some(data) = store.data_mut(key) {
        data.tick_count += 1;
        if furnace {
            fuel = (fuel - 1).max(0);
            if fuel == 0 {
                roll.push = Vec3::ZERO;
            }
            data.metadata
                .set(minecart_meta::FURNACE_FUEL, MetaValue::Boolean(fuel > 0));
        }
        if let Some(state) = &mut data.minecart {
            state.in_water = water > 0.0;
            state.flipped = flipped;
            if furnace {
                state.fuel = fuel;
                state.push = roll.push;
            }
        }
    }
    rail.filter(|rail| rail.name == "activator_rail")
        .map(|rail| rail.powered)
}

/// `Mth.wrapDegrees`.
fn wrap_degrees(angle: f32) -> f32 {
    let angle = angle % 360.0;
    if angle >= 180.0 {
        angle - 360.0
    } else if angle < -180.0 {
        angle + 360.0
    } else {
        angle
    }
}

/// What besides the track decides how a cart rolls.
struct Roll {
    /// The push of a furnace.
    push: Vec3,
    furnace: bool,
    in_water: bool,
    ridden: bool,
    max: f64,
}

/// `MinecartFurnace.calculateNewPushAlong`: keep the push's length but turn it onto the cart's
/// heading.
fn calculate_furnace_push(push: Vec3, vel: Vec3) -> Vec3 {
    if push.horizontal_distance_sqr() > 1.0e-4 && vel.horizontal_distance_sqr() > 0.001 {
        (vel * (push.dot(vel) / vel.length_sqr())).normalize() * push.length()
    } else {
        push
    }
}

/// The rail a cart is on: the block below its feet, or the one it stands in.
struct Rail {
    at: [i32; 3],
    name: &'static str,
    shape: &'static str,
    powered: bool,
}

fn rail_at(blocks: &impl BlockGetter, pos: Vec3) -> Option<Rail> {
    let (x, z) = (pos.x.floor() as i32, pos.z.floor() as i32);
    let y = pos.y.floor() as i32;
    [y - 1, y].into_iter().find_map(|y| {
        let (name, props) = ferrite_data::blocks::state(blocks.block_state(x, y, z)?)?;
        let name = name.strip_prefix("minecraft:").unwrap_or(name);
        let value = |key: &str| props.iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
        name.ends_with("rail").then(|| Rail {
            at: [x, y, z],
            name,
            shape: value("shape").unwrap_or("north_south"),
            powered: value("powered") == Some("true"),
        })
    })
}

/// `AbstractMinecart.EXITS`: the two neighbours a rail shape connects.
fn exits(shape: &str) -> [[i32; 3]; 2] {
    const WEST: [i32; 3] = [-1, 0, 0];
    const EAST: [i32; 3] = [1, 0, 0];
    const NORTH: [i32; 3] = [0, 0, -1];
    const SOUTH: [i32; 3] = [0, 0, 1];
    let below = |[x, _, z]: [i32; 3]| [x, -1, z];
    match shape {
        "east_west" => [WEST, EAST],
        "ascending_east" => [below(WEST), EAST],
        "ascending_west" => [WEST, below(EAST)],
        "ascending_north" => [NORTH, below(SOUTH)],
        "ascending_south" => [below(NORTH), SOUTH],
        "south_east" => [SOUTH, EAST],
        "south_west" => [SOUTH, WEST],
        "north_west" => [NORTH, WEST],
        "north_east" => [NORTH, EAST],
        _ => [NORTH, SOUTH],
    }
}

/// `OldMinecartBehavior.getPos`: the point of the track nearest to `pos`.
fn on_track(blocks: &impl BlockGetter, pos: Vec3) -> Option<Vec3> {
    let rail = rail_at(blocks, pos)?;
    let [a, b] = exits(rail.shape);
    let [x, y, z] = rail.at.map(f64::from);
    let end = |exit: [i32; 3]| {
        Vec3::new(
            x + 0.5 + f64::from(exit[0]) * 0.5,
            y + 0.0625 + f64::from(exit[1]) * 0.5,
            z + 0.5 + f64::from(exit[2]) * 0.5,
        )
    };
    let (from, to) = (end(a), end(b));
    let (dx, dy, dz) = (to.x - from.x, (to.y - from.y) * 2.0, to.z - from.z);
    let along = if dx == 0.0 {
        pos.z - z
    } else if dz == 0.0 {
        pos.x - x
    } else {
        ((pos.x - from.x) * dx + (pos.z - from.z) * dz) * 2.0
    };
    let lift = if dy < 0.0 {
        1.0
    } else if dy > 0.0 {
        0.5
    } else {
        0.0
    };
    Some(Vec3::new(
        from.x + dx * along,
        from.y + dy * along + lift,
        from.z + dz * along,
    ))
}

/// `OldMinecartBehavior.moveAlongTrack`.
#[allow(clippy::too_many_arguments)]
fn roll_on_rail(
    store: &mut EntityStore,
    key: crate::EntityKey,
    blocks: &impl BlockGetter,
    rail: &Rail,
    pos: Vec3,
    mut vel: Vec3,
    roll: &mut Roll,
    riders: &impl Riders,
) {
    let slope = 0.007_812_5 * if roll.in_water { 0.2 } else { 1.0 };
    let [bx, by, bz] = rail.at;
    let before = on_track(blocks, pos);
    let mut y = f64::from(by);
    match rail.shape {
        "ascending_east" => vel.x -= slope,
        "ascending_west" => vel.x += slope,
        "ascending_north" => vel.z += slope,
        "ascending_south" => vel.z -= slope,
        _ => {}
    }
    if rail.shape.starts_with("ascending_") {
        y += 1.0;
    }
    let [a, b] = exits(rail.shape);
    let (mut dx, mut dz) = (f64::from(b[0] - a[0]), f64::from(b[2] - a[2]));
    let length = dx.hypot(dz);
    if vel.x * dx + vel.z * dz < 0.0 {
        (dx, dz) = (-dx, -dz);
    }
    let speed = vel.horizontal_distance().min(2.0);
    vel.x = speed * dx / length;
    vel.z = speed * dz / length;
    let powered_rail = rail.name == "powered_rail";
    let mut brakes = powered_rail && !rail.powered;
    if roll.ridden
        && let Some(uuid) = store.data(key).map(|data| data.uuid)
    {
        // A player that walks against a slow cart sets it off.
        let intent = riders.intent(uuid);
        if intent.length_sqr() > 0.0 {
            let way = intent.normalize();
            if way.length_sqr() > 0.0 && vel.horizontal_distance_sqr() < 0.01 {
                vel.x += intent.x * 0.001;
                vel.z += intent.z * 0.001;
                brakes = false;
            }
        }
    }
    if brakes {
        let speed = vel.horizontal_distance();
        if speed < 0.03 {
            vel = Vec3::ZERO;
        } else {
            vel.x *= 0.5;
            vel.y = 0.0;
            vel.z *= 0.5;
        }
    }
    let (cx, cz) = (f64::from(bx) + 0.5, f64::from(bz) + 0.5);
    let (x0, z0) = (cx + f64::from(a[0]) * 0.5, cz + f64::from(a[2]) * 0.5);
    let (x1, z1) = (cx + f64::from(b[0]) * 0.5, cz + f64::from(b[2]) * 0.5);
    let (tx, tz) = (x1 - x0, z1 - z0);
    let along = if tx == 0.0 {
        pos.z - f64::from(bz)
    } else if tz == 0.0 {
        pos.x - f64::from(bx)
    } else {
        ((pos.x - x0) * tx + (pos.z - z0) * tz) * 2.0
    };
    store.set_pos(key, Vec3::new(x0 + tx * along, y, z0 + tz * along));
    store.set_vel(key, vel);
    let scale = if roll.ridden { 0.75 } else { 1.0 };
    let step = Vec3::new(
        (vel.x * scale).clamp(-roll.max, roll.max),
        0.0,
        (vel.z * scale).clamp(-roll.max, roll.max),
    );
    let among = push::Among::new(store, key, step, blocks, riders);
    physics::move_entity(store, key, step, &among);
    let mut at = store.pos(key).unwrap_or(pos);
    for exit in [a, b] {
        if exit[1] != 0
            && at.x.floor() as i32 - bx == exit[0]
            && at.z.floor() as i32 - bz == exit[2]
        {
            at.y += f64::from(exit[1]);
            break;
        }
    }
    let mut vel = store.vel(key).unwrap_or_default();
    if roll.furnace {
        // `MinecartFurnace.applyNaturalSlowdown`: while burning, the push drives the cart.
        if roll.push.length_sqr() > 1.0e-7 {
            roll.push = calculate_furnace_push(roll.push, vel);
            vel = Vec3::new(vel.x * 0.8, 0.0, vel.z * 0.8) + roll.push;
            if roll.in_water {
                vel = vel * 0.1;
            }
        } else {
            vel = Vec3::new(vel.x * 0.98, 0.0, vel.z * 0.98);
        }
    }
    let slowdown = if roll.ridden { 0.997 } else { 0.96 };
    vel = Vec3::new(vel.x * slowdown, 0.0, vel.z * slowdown);
    if roll.in_water {
        vel = vel * f64::from(0.95_f32);
    }
    if let (Some(before), Some(after)) = (before, on_track(blocks, at)) {
        // Height turns into speed and back.
        let gained = (before.y - after.y) * 0.05;
        let speed = vel.horizontal_distance();
        if speed > 0.0 {
            let factor = (speed + gained) / speed;
            vel.x *= factor;
            vel.z *= factor;
        }
        at.y = after.y;
    }
    store.set_pos(key, at);
    let (mx, mz) = (at.x.floor() as i32 - bx, at.z.floor() as i32 - bz);
    if mx != 0 || mz != 0 {
        let speed = vel.horizontal_distance();
        vel.x = speed * f64::from(mx);
        vel.z = speed * f64::from(mz);
    }
    if powered_rail && rail.powered {
        let speed = vel.horizontal_distance();
        if speed > 0.01 {
            vel.x += vel.x / speed * 0.06;
            vel.z += vel.z / speed * 0.06;
        } else {
            // A solid block at one end starts a resting cart towards the other.
            let solid = |x: i32, z: i32| {
                blocks.block_state(x, by, z).is_some_and(|state| {
                    ferrite_data::block_props::get(state).is_redstone_conductor
                })
            };
            match rail.shape {
                "east_west" if solid(bx - 1, bz) => vel.x = 0.02,
                "east_west" if solid(bx + 1, bz) => vel.x = -0.02,
                "north_south" if solid(bx, bz - 1) => vel.z = 0.02,
                "north_south" if solid(bx, bz + 1) => vel.z = -0.02,
                _ => {}
            }
        }
    }
    store.set_vel(key, vel);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::tests::TestWorld;

    #[test]
    fn boat_and_minecart_keys_are_recognised() {
        assert!(is_boat_name("minecraft:oak_boat"));
        assert!(is_boat_name("minecraft:oak_chest_boat"));
        assert!(is_boat_name("minecraft:bamboo_raft"));
        assert!(is_minecart_name("minecraft:minecart"));
        assert!(is_minecart_name("minecraft:chest_minecart"));
        assert!(is_vehicle_name("oak_boat"));
        assert!(!is_vehicle_name("minecraft:pig"));
    }

    #[test]
    fn a_boat_floats_and_a_minecart_falls() {
        let mut world = TestWorld::flat(64);
        let water = ferrite_data::blocks::default_state("water").unwrap();
        world.blocks.insert((0, 64, 0), water);
        let mut store = EntityStore::default();
        let boat =
            store.insert(new_boat("minecraft:oak_boat", Vec3::new(0.5, 66.0, 0.5), 0.0).unwrap());
        let cart =
            store.insert(new_minecart("minecraft:minecart", Vec3::new(4.5, 70.0, 0.5)).unwrap());
        for _ in 0..80 {
            tick_vehicles(&mut store, &world);
        }
        // The surface of a water source is at 64.889; a hull settles 0.366 blocks deep.
        let y = store.pos(boat).unwrap().y;
        assert!((y - 64.523).abs() < 0.01, "the boat floats: {y}");
        assert!(
            (store.pos(cart).unwrap().y - 64.0).abs() < 1e-6,
            "the minecart falls to the floor: {:?}",
            store.pos(cart)
        );
    }

    #[test]
    fn a_minecart_rides_a_powered_rail() {
        let mut world = TestWorld::flat(64);
        let rail = ferrite_data::blocks::state_id(
            "minecraft:powered_rail",
            &[("powered", "true"), ("shape", "east_west")],
        )
        .unwrap();
        for x in 0..12 {
            world.blocks.insert((x, 64, 0), rail);
        }
        let mut store = EntityStore::default();
        let cart =
            store.insert(new_minecart("minecraft:minecart", Vec3::new(0.5, 64.0, 0.5)).unwrap());
        store.set_vel(cart, Vec3::new(0.1, 0.0, 0.0));
        for _ in 0..10 {
            tick_vehicles(&mut store, &world);
        }
        assert!(
            store.pos(cart).unwrap().y >= 64.0 - 1.0e-6,
            "the rail supports the cart: {:?}",
            store.pos(cart)
        );
        assert!(
            store.vel(cart).unwrap().x > 0.1,
            "the powered rail accelerates the cart: {:?}",
            store.vel(cart)
        );
    }

    #[test]
    fn an_ascending_rail_lifts_a_moving_minecart() {
        let mut world = TestWorld::flat(64);
        let rail = ferrite_data::blocks::state_id("minecraft:rail", &[("shape", "ascending_east")])
            .unwrap();
        world.blocks.insert((0, 64, 0), rail);
        let mut store = EntityStore::default();
        let cart =
            store.insert(new_minecart("minecraft:minecart", Vec3::new(0.5, 64.0, 0.5)).unwrap());
        store.set_vel(cart, Vec3::new(0.1, 0.0, 0.0));
        for _ in 0..5 {
            tick_vehicles(&mut store, &world);
        }
        assert!(
            store.pos(cart).unwrap().y > 64.0,
            "the ascending rail lifts the cart: {:?}",
            store.pos(cart)
        );
    }

    #[test]
    fn a_minecart_is_centred_on_a_straight_rail() {
        let mut world = TestWorld::flat(64);
        let rail =
            ferrite_data::blocks::state_id("minecraft:rail", &[("shape", "east_west")]).unwrap();
        world.blocks.insert((0, 64, 0), rail);
        let mut store = EntityStore::default();
        let cart =
            store.insert(new_minecart("minecraft:minecart", Vec3::new(0.2, 64.0, 0.9)).unwrap());
        tick_vehicles(&mut store, &world);
        assert!((store.pos(cart).unwrap().z - 0.5).abs() < 1e-9);
        assert!((store.pos(cart).unwrap().x - 0.2).abs() < 1e-9);
    }

    #[test]
    fn a_boat_dropped_into_deep_water_stays_on_the_surface() {
        let mut world = TestWorld::flat(64);
        let water = ferrite_data::blocks::default_state("water").unwrap();
        for y in 64..70 {
            world.blocks.insert((0, y, 0), water);
        }
        let mut store = EntityStore::default();
        let boat =
            store.insert(new_boat("minecraft:oak_boat", Vec3::new(0.5, 80.0, 0.5), 0.0).unwrap());
        for _ in 0..120 {
            tick_vehicles(&mut store, &world);
        }
        let y = store.pos(boat).unwrap().y;
        assert!((y - 69.523).abs() < 0.01, "the boat floats: {y}");
        // `BUBBLE_TIME` is for bubble columns only; anything above zero shakes the boat.
        assert_eq!(
            store
                .data(boat)
                .unwrap()
                .metadata
                .get(boat_meta::BUBBLE_TIME),
            Some(&MetaValue::Int(0))
        );
    }

    #[test]
    fn a_boat_under_water_sinks_and_one_on_ice_glides() {
        let mut world = TestWorld::flat(64);
        let block = |name| ferrite_data::blocks::default_state(name).unwrap();
        for x in -2..3 {
            for z in -2..3 {
                for y in 64..68 {
                    world.blocks.insert((x, y, z), block("water"));
                }
            }
        }
        for x in 19..29 {
            world.blocks.insert((x, 64, 0), block("ice"));
        }
        let mut store = EntityStore::default();
        let mut boat = |x: f64, y| {
            store.insert(new_boat("minecraft:oak_boat", Vec3::new(x, y, 0.5), 0.0).unwrap())
        };
        let (sunk, glides) = (boat(0.5, 64.5), boat(21.5, 65.0));
        store.set_vel(glides, Vec3::new(0.3, 0.0, 0.0));
        tick_vehicles(&mut store, &world);
        // Both numbers come from a 26.3 server.
        assert!((store.vel(sunk).unwrap().y + 0.029_538_461_5).abs() < 1e-9);
        assert_eq!(store.vel(glides).unwrap().x, 0.294_000_005_722_045_9);
    }

    #[test]
    fn vehicles_that_touch_push_each_other() {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        let mut boat = |x: f64, z| {
            store.insert(new_boat("minecraft:oak_boat", Vec3::new(x, 64.0, z), 0.0).unwrap())
        };
        let (left, right) = (boat(0.5, 0.5), boat(1.3, 0.8));
        tick_vehicles(&mut store, &world);
        let (left, right) = (store.vel(left).unwrap(), store.vel(right).unwrap());
        assert!(left.x < -0.05 && left.z < 0.0, "{left:?}");
        assert!(right.x > 0.05 && right.z > 0.0, "{right:?}");
    }

    #[test]
    fn a_rolling_minecart_takes_in_an_animal_but_pushes_a_player() {
        struct Track {
            seated: std::cell::RefCell<Vec<(uuid::Uuid, uuid::Uuid)>>,
            people: Vec<push::Person>,
        }
        impl Riders for Track {
            fn crew(&self, vehicle: uuid::Uuid) -> usize {
                let seated = self.seated.borrow();
                seated.iter().filter(|(_, on)| *on == vehicle).count()
            }
            fn vehicle_of(&self, rider: uuid::Uuid) -> Option<uuid::Uuid> {
                let seated = self.seated.borrow();
                seated.iter().find(|(who, _)| *who == rider).map(|s| s.1)
            }
            fn board(&self, rider: uuid::Uuid, vehicle: uuid::Uuid, _: &str) -> bool {
                self.seated.borrow_mut().push((rider, vehicle));
                true
            }
            fn people(&self) -> &[push::Person] {
                &self.people
            }
        }
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        let mut track = Track {
            seated: Default::default(),
            people: Vec::new(),
        };
        let cart =
            store.insert(new_minecart("minecraft:minecart", Vec3::new(0.5, 64.0, 0.5)).unwrap());
        let cow = crate::mob::new_mob(
            crate::mob::MobKind::Cow,
            Vec3::new(1.95, 64.0, 0.5),
            &mut crate::Rng::new(1),
        );
        let cow = store.insert(cow);
        // The cart stops 0.11 blocks short of the cow.
        store.set_vel(cart, Vec3::new(0.5, 0.0, 0.0));
        tick_vehicles_with_riders(&mut store, &world, &track);
        assert_eq!(
            track.vehicle_of(store.data(cow).unwrap().uuid),
            Some(store.data(cart).unwrap().uuid)
        );
        let pos = store.pos(cart).unwrap() + Vec3::new(-0.9, 0.0, 0.0);
        track.people.push(push::Person {
            uuid: uuid::Uuid::from_u128(1),
            pos,
            bounds: ferrite_math::AABB::new(
                pos.x - 0.3,
                64.0,
                pos.z - 0.3,
                pos.x + 0.3,
                65.8,
                pos.z + 0.3,
            ),
        });
        store.set_vel(cart, Vec3::ZERO);
        let person = track.people[0];
        push::person_pushes(&mut store, person, &track);
        assert_eq!(store.vel(cart).unwrap(), Vec3::ZERO, "out of reach");
        let near = push::Person {
            bounds: person.bounds.move_by(Vec3::new(0.2, 0.0, 0.0)),
            ..person
        };
        push::person_pushes(&mut store, near, &track);
        assert!(store.vel(cart).unwrap().x > 0.04);
    }

    /// Speeds compared with a 26.3 server: a powered rail holds a cart at 0.4 blocks per tick,
    /// a cart on a slope rolls down, and a cart keeps to the track through a climb.
    #[test]
    fn a_cart_runs_a_track_at_the_vanilla_speed() {
        let mut world = TestWorld::flat(64);
        let powered = ferrite_data::blocks::state_id(
            "minecraft:powered_rail",
            &[("powered", "true"), ("shape", "east_west")],
        )
        .unwrap();
        for x in 0..40 {
            world.blocks.insert((x, 64, 0), powered);
        }
        let mut store = EntityStore::default();
        let cart =
            store.insert(new_minecart("minecraft:minecart", Vec3::new(1.5, 64.0, 0.5)).unwrap());
        store.set_vel(cart, Vec3::new(0.1, 0.0, 0.0));
        for _ in 0..30 {
            tick_vehicles(&mut store, &world);
        }
        let before = store.pos(cart).unwrap();
        tick_vehicles(&mut store, &world);
        let after = store.pos(cart).unwrap();
        assert!(
            (after.x - before.x - 0.4).abs() < 1e-9,
            "{before:?} {after:?}"
        );
        assert!((after.y - 64.0625).abs() < 1e-9, "{after:?}");

        let mut world = TestWorld::flat(64);
        let slope =
            ferrite_data::blocks::state_id("minecraft:rail", &[("shape", "ascending_east")])
                .unwrap();
        let flat =
            ferrite_data::blocks::state_id("minecraft:rail", &[("shape", "east_west")]).unwrap();
        world.blocks.insert((0, 64, 0), flat);
        world.blocks.insert((1, 64, 0), slope);
        world.blocks.insert((2, 64, 0), 1);
        world.blocks.insert((2, 65, 0), flat);
        let mut store = EntityStore::default();
        let cart =
            store.insert(new_minecart("minecraft:minecart", Vec3::new(0.5, 64.0625, 0.5)).unwrap());
        store.set_vel(cart, Vec3::new(0.4, 0.0, 0.0));
        for _ in 0..5 {
            tick_vehicles(&mut store, &world);
        }
        let top = store.pos(cart).unwrap();
        assert!(top.x > 2.0 && (top.y - 65.0625).abs() < 1e-9, "{top:?}");
        store.set_pos(cart, Vec3::new(1.5, 64.5625, 0.5));
        store.set_vel(cart, Vec3::ZERO);
        for _ in 0..5 {
            tick_vehicles(&mut store, &world);
        }
        assert!(store.pos(cart).unwrap().x < 1.5, "it rolls down");
    }

    #[test]
    fn a_curved_rail_lets_a_cart_traverse_without_trapping_at_centre() {
        let mut world = TestWorld::flat(64);
        let rail =
            ferrite_data::blocks::state_id("minecraft:rail", &[("shape", "south_east")]).unwrap();
        world.blocks.insert((0, 64, 0), rail);
        let mut store = EntityStore::default();
        let cart =
            store.insert(new_minecart("minecraft:minecart", Vec3::new(0.9, 64.0, 0.5)).unwrap());
        // Entering from the east (moving west): turns south and advances past z=0.5.
        store.set_vel(cart, Vec3::new(-0.2, 0.0, 0.0));
        for _ in 0..5 {
            tick_vehicles(&mut store, &world);
        }
        let pos = store.pos(cart).unwrap();
        assert!(
            pos.z > 1.0,
            "cart should exit south, not trap at centre: {pos:?}"
        );
    }

    #[test]
    fn a_minecart_stops_at_a_block_ahead() {
        let mut world = TestWorld::flat(64);
        let rail =
            ferrite_data::blocks::state_id("minecraft:rail", &[("shape", "east_west")]).unwrap();
        world.blocks.insert((0, 64, 0), rail);
        world.blocks.insert((1, 64, 0), 1);
        let mut store = EntityStore::default();
        let cart =
            store.insert(new_minecart("minecraft:minecart", Vec3::new(0.5, 64.0, 0.5)).unwrap());
        store.set_vel(cart, Vec3::new(0.2, 0.0, 0.0));
        tick_vehicles(&mut store, &world);
        assert_eq!(store.vel(cart).unwrap().x, 0.0, "the wall stops the cart");
    }

    #[test]
    fn a_curved_rail_turns_the_cart_towards_its_exit() {
        let mut world = TestWorld::flat(64);
        let rail =
            ferrite_data::blocks::state_id("minecraft:rail", &[("shape", "south_east")]).unwrap();
        world.blocks.insert((0, 64, 0), rail);
        let mut store = EntityStore::default();
        let cart =
            store.insert(new_minecart("minecraft:minecart", Vec3::new(0.9, 64.0, 0.5)).unwrap());
        // Entering from the east (`vel.x < 0`) exits south (`vel.z > 0`).
        store.set_vel(cart, Vec3::new(-0.1, 0.0, 0.0));
        tick_vehicles(&mut store, &world);
        assert!(
            store.vel(cart).unwrap().z > 0.0,
            "entering from east turns the cart south: {:?}",
            store.vel(cart)
        );
    }

    #[test]
    fn an_unpowered_powered_rail_brakes_a_minecart() {
        let mut world = TestWorld::flat(64);
        let rail = ferrite_data::blocks::state_id(
            "minecraft:powered_rail",
            &[("shape", "east_west"), ("powered", "false")],
        )
        .unwrap();
        world.blocks.insert((0, 64, 0), rail);
        let mut store = EntityStore::default();
        let cart =
            store.insert(new_minecart("minecraft:minecart", Vec3::new(0.5, 64.0, 0.5)).unwrap());
        store.set_vel(cart, Vec3::new(0.2, 0.0, 0.0));
        tick_vehicles(&mut store, &world);
        // Half by the brake, then the ordinary slowdown of an empty cart.
        assert!((store.vel(cart).unwrap().x - 0.096).abs() < 1e-6);
        store.set_vel(cart, Vec3::new(0.02, 0.0, 0.0));
        tick_vehicles(&mut store, &world);
        assert_eq!(store.vel(cart).unwrap().x, 0.0);
    }

    #[test]
    fn a_furnace_push_turns_with_the_cart() {
        let pushed = calculate_furnace_push(Vec3::new(0.2, 0.0, 0.0), Vec3::new(0.1, 0.0, 0.1));
        assert!((pushed.x - pushed.z).abs() < 1e-12, "got {pushed:?}");
        assert!((pushed.length() - 0.2).abs() < 1e-12, "got {pushed:?}");
    }

    #[test]
    fn a_ridden_boat_animates_its_paddles_without_physics() {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        let boat =
            store.insert(new_boat("minecraft:oak_boat", Vec3::new(0.5, 64.0, 0.5), 0.0).unwrap());
        let uuid = store.data(boat).unwrap().uuid;
        assert!(set_boat_input(&mut store, uuid, true, false));
        tick_vehicles_with_riders(&mut store, &world, &|who| who == uuid);
        let left = store
            .data(boat)
            .unwrap()
            .metadata
            .get(boat_meta::PADDLE_LEFT)
            .cloned();
        let right = store
            .data(boat)
            .unwrap()
            .metadata
            .get(boat_meta::PADDLE_RIGHT)
            .cloned();
        assert_eq!(left, Some(MetaValue::Boolean(true)));
        assert_eq!(right, Some(MetaValue::Boolean(false)));
    }

    #[test]
    fn minecart_speed_obeys_the_game_rule() {
        let mut world = TestWorld::flat(64);
        world.blocks.insert(
            (0, 64, 0),
            ferrite_data::blocks::state_id("minecraft:rail", &[]).unwrap(),
        );
        let mut store = EntityStore::default();
        let cart =
            store.insert(new_minecart("minecraft:minecart", Vec3::new(0.5, 64.0, 0.5)).unwrap());
        store.set_vel(cart, Vec3::new(0.0, 0.0, 1.0));
        tick_vehicles_full_with_speed(&mut store, &world, &|_| false, 4.0);
        // The rule limits the distance per tick; the speed itself is kept.
        let pos = store.pos(cart).unwrap();
        assert!((pos.z - 0.7).abs() < 1.0e-9, "{pos:?}");
    }

    #[test]
    fn vehicles_define_the_verified_metadata_defaults() {
        let boat = new_boat("minecraft:oak_boat", Vec3::ZERO, 0.0).unwrap();
        let metadata = &boat.data.metadata;
        assert_eq!(
            metadata.get(boat_meta::PADDLE_LEFT),
            Some(&MetaValue::Boolean(false))
        );
        assert_eq!(
            metadata.get(boat_meta::BUBBLE_TIME),
            Some(&MetaValue::Int(0))
        );
        let cart = new_minecart("minecraft:minecart", Vec3::ZERO).unwrap();
        assert_eq!(
            cart.data.metadata.get(minecart_meta::DISPLAY_OFFSET),
            Some(&MetaValue::Int(0))
        );
    }

    #[test]
    fn a_furnace_minecart_burns_fuel_and_pushes_continuously() {
        let mut state = MinecartState::default();
        assert!(state.add_furnace_fuel(Vec3::new(2.0, 64.0, 0.0), Vec3::new(0.0, 64.0, 0.0)));
        assert_eq!(state.fuel, FUEL_TICKS_PER_ITEM);
        assert_eq!(state.push, Vec3::new(2.0, 0.0, 0.0));
        state.fuel = MAX_FUEL_TICKS - FUEL_TICKS_PER_ITEM + 1;
        assert!(
            !state.add_furnace_fuel(Vec3::new(2.0, 64.0, 0.0), Vec3::ZERO),
            "the 32000-tick cap rejects a full item"
        );

        let mut world = TestWorld::flat(64);
        world.blocks.insert(
            (0, 64, 0),
            ferrite_data::blocks::state_id("minecraft:rail", &[("shape", "east_west")]).unwrap(),
        );
        let mut store = EntityStore::default();
        let cart = store
            .insert(new_minecart("minecraft:furnace_minecart", Vec3::new(0.5, 64.0, 0.5)).unwrap());
        {
            let data = store.data_mut(cart).unwrap();
            let state = data.minecart.as_mut().unwrap();
            state.fuel = 10;
            state.push = Vec3::new(2.0, 0.0, 0.0);
        }
        tick_vehicles(&mut store, &world);
        let data = store.data(cart).unwrap();
        let state = data.minecart.as_ref().unwrap();
        assert_eq!(state.fuel, 9, "one tick of burn is consumed");
        assert!(
            store.vel(cart).unwrap().x > 0.0,
            "the burning cart accelerates: {:?}",
            store.vel(cart)
        );
        assert_eq!(
            data.metadata.get(minecart_meta::FURNACE_FUEL),
            Some(&MetaValue::Boolean(true)),
            "the fuel metadata drives the client flame"
        );
    }

    #[test]
    fn a_command_block_minecart_runs_once_every_four_ticks() {
        let mut world = TestWorld::flat(64);
        let activator = ferrite_data::blocks::state_id(
            "minecraft:activator_rail",
            &[("powered", "true"), ("shape", "north_south")],
        )
        .unwrap();
        world.blocks.insert((0, 63, 0), activator);
        let mut store = EntityStore::default();
        let cart = store.insert(
            new_minecart(
                "minecraft:command_block_minecart",
                Vec3::new(0.5, 64.0, 0.5),
            )
            .unwrap(),
        );
        let mut fired = Vec::new();
        for tick in 1..=8 {
            let events = tick_vehicles_full(&mut store, &world, &|_| false);
            if events
                .iter()
                .any(|event| matches!(event, VehicleEvent::CommandBlockActivate { .. }))
            {
                fired.push(tick);
            }
            assert!(!store.flags(cart).unwrap().has(Flags::REMOVED));
        }
        assert_eq!(
            fired,
            vec![4, 8],
            "vanilla throttles to one run per 4 ticks"
        );
    }

    #[test]
    fn all_22_boats_and_7_minecarts_construct_and_tnt_hopper_carts_fire_events() {
        for boat in ALL_BOAT_TYPES {
            let rec = new_boat(boat, Vec3::ZERO, 0.0)
                .unwrap_or_else(|| panic!("boat {boat} must exist in 26.3"));
            assert_eq!(
                bare(ferrite_data::entity_props::get(rec.data.kind).key),
                boat
            );
        }
        for cart in ALL_MINECART_TYPES {
            let rec = new_minecart(cart, Vec3::ZERO)
                .unwrap_or_else(|| panic!("minecart {cart} must exist in 26.3"));
            assert_eq!(
                bare(ferrite_data::entity_props::get(rec.data.kind).key),
                cart
            );
        }
        assert!(is_chest_vehicle("minecraft:spruce_chest_boat"));
        assert!(is_chest_vehicle("minecraft:bamboo_chest_raft"));
        assert!(is_chest_vehicle("minecraft:chest_minecart"));
        assert!(is_chest_vehicle("minecraft:hopper_minecart"));

        let mut world = TestWorld::flat(64);
        let activator = ferrite_data::blocks::state_id(
            "minecraft:activator_rail",
            &[("powered", "true"), ("shape", "north_south")],
        )
        .unwrap();
        world.blocks.insert((0, 63, 0), activator);
        let mut store = EntityStore::default();
        let tnt_cart = store
            .insert(new_minecart("minecraft:tnt_minecart", Vec3::new(0.5, 64.0, 0.5)).unwrap());
        let events = tick_vehicles_full(&mut store, &world, &|_| false);
        // The rail lights the fuse; the cart blows up only when it has burnt down.
        assert!(!store.flags(tnt_cart).unwrap().has(Flags::REMOVED));
        assert!(
            events
                .iter()
                .any(|e| matches!(e, VehicleEvent::TntPrime { .. }))
        );
        let fuse = |store: &mut EntityStore, ticks| {
            store
                .data_mut(tnt_cart)
                .unwrap()
                .minecart
                .as_mut()
                .unwrap()
                .fuse = Some(ticks);
        };
        fuse(&mut store, 1);
        let explodes = |events: &[VehicleEvent]| {
            events
                .iter()
                .any(|e| matches!(e, VehicleEvent::TntExplode { .. }))
        };
        assert!(!explodes(&tick_vehicles_full(&mut store, &world, &|_| {
            false
        })));
        assert!(explodes(&tick_vehicles_full(&mut store, &world, &|_| {
            false
        })));

        let hopper_cart = store
            .insert(new_minecart("minecraft:hopper_minecart", Vec3::new(5.5, 64.0, 5.5)).unwrap());
        let events = tick_vehicles_full(&mut store, &world, &|_| false);
        assert!(
            events
                .iter()
                .any(|e| matches!(e, VehicleEvent::HopperSuck { cart } if *cart == hopper_cart))
        );
    }

    #[test]
    fn lava_fire_and_cacti_hurt_vehicles_and_a_fallen_tnt_cart_blows_up() {
        let mut world = TestWorld::flat(64);
        for (at, name) in [
            ((0, 64, 0), "lava"),
            ((4, 64, 0), "fire"),
            ((8, 64, 0), "cactus"),
            ((12, 64, 0), "air"),
        ] {
            let state = ferrite_data::blocks::default_state(name).unwrap();
            world.blocks.insert(at, state);
        }
        let hits = |x: f64, name: &str| {
            let mut store = EntityStore::default();
            let boat = store.insert(new_vehicle(name, Vec3::new(x, 64.0, 0.5), 0.0).unwrap());
            let events = tick_vehicles_full(&mut store, &world, &|_| false);
            let hits: Vec<(f32, bool)> = events
                .into_iter()
                .filter_map(|event| match event {
                    VehicleEvent::Hurt { damage, fire, .. } => Some((damage, fire)),
                    _ => None,
                })
                .collect();
            (hits, store.data(boat).unwrap().burning)
        };
        assert_eq!(hits(0.5, "minecraft:oak_boat"), (vec![(4.0, true)], 300));
        assert_eq!(hits(4.5, "minecraft:minecart"), (vec![(1.0, true)], 160));
        assert_eq!(hits(8.5, "minecraft:minecart"), (vec![(1.0, false)], 0));
        assert_eq!(hits(12.5, "minecraft:minecart"), (vec![], 0));

        let lands = |height: f64| {
            let mut store = EntityStore::default();
            store.insert(
                new_minecart(
                    "minecraft:tnt_minecart",
                    Vec3::new(12.5, 64.0 + height, 0.5),
                )
                .unwrap(),
            );
            (0..80)
                .flat_map(|_| tick_vehicles_full(&mut store, &world, &|_| false))
                .find_map(|event| match event {
                    VehicleEvent::TntExplode { speed_sqr, .. } => Some(speed_sqr),
                    _ => None,
                })
        };
        assert_eq!(lands(2.5), None);
        let speed = lands(10.0).expect("ten blocks set it off");
        assert!((speed - 1.0).abs() < 0.01, "{speed}");
    }

    #[test]
    fn a_vehicle_breaks_above_forty_damage_and_recovers_one_a_tick() {
        let world = TestWorld::flat(64);
        let mut store = EntityStore::default();
        let boat = store.insert(new_boat("oak_boat", Vec3::new(0.5, 64.0, 0.5), 0.0).unwrap());
        for _ in 0..4 {
            assert_eq!(
                hurt(&mut store, boat, 1.0, false, false),
                VehicleHit::Shaken
            );
        }
        assert_eq!(damage_taken(store.data(boat).unwrap()), 40.0);
        tick_vehicles(&mut store, &world);
        assert_eq!(damage_taken(store.data(boat).unwrap()), 39.0);
        assert_eq!(
            hurt(&mut store, boat, 1.0, false, false),
            VehicleHit::Destroyed
        );
        assert_eq!(
            hurt(&mut store, boat, 0.1, true, false),
            VehicleHit::Discarded
        );
        assert_eq!(
            drop_item("minecraft:spawner_minecart").unwrap().name(),
            Some("minecraft:minecart")
        );
        assert_eq!(
            drop_item("minecraft:oak_chest_boat").unwrap().name(),
            Some("minecraft:oak_chest_boat")
        );
    }
}
