//! Entities that touch push each other (vanilla `Entity.push`, `LivingEntity.pushEntities` and
//! the vehicles' own rules), and entities stand in each other's way.

use crate::EntityKey;
use crate::physics::BlockGetter;
use crate::store::{EntityStore, Flags};
use crate::vehicle::{is_boat_name, is_minecart_name};
use ferrite_math::fx::FxMap;
use ferrite_math::{AABB, FloorInt, Vec3};
use uuid::Uuid;

/// A player, who lives outside the entity store.
#[derive(Debug, Clone, Copy)]
pub struct Person {
    pub uuid: Uuid,
    pub pos: Vec3,
    pub bounds: AABB,
}

/// Who rides what, and the players of the region.
pub trait Riders {
    /// How many ride `vehicle`.
    fn crew(&self, vehicle: Uuid) -> usize;

    /// What `rider` rides.
    fn vehicle_of(&self, _rider: Uuid) -> Option<Uuid> {
        None
    }

    /// Whether the first rider of `vehicle` is a player, whose client moves a boat.
    fn steered(&self, vehicle: Uuid) -> bool {
        self.crew(vehicle) > 0
    }

    /// Where the player that rides `vehicle` wants to go (`getLastClientMoveIntent`).
    fn intent(&self, _vehicle: Uuid) -> Vec3 {
        Vec3::ZERO
    }

    /// Seats an entity that a vehicle ran into. `false` when it does not get on.
    fn board(&self, _rider: Uuid, _vehicle: Uuid, _kind: &str) -> bool {
        false
    }

    /// The players that can be pushed.
    fn people(&self) -> &[Person] {
        &[]
    }
}

impl<F: Fn(Uuid) -> bool> Riders for F {
    fn crew(&self, vehicle: Uuid) -> usize {
        usize::from(self(vehicle))
    }
}

/// `Entity.isPassengerOfSameVehicle`.
fn together(riders: &impl Riders, a: Uuid, b: Uuid) -> bool {
    let root = |mut who: Uuid| {
        while let Some(vehicle) = riders.vehicle_of(who) {
            who = vehicle;
        }
        who
    };
    root(a) == root(b)
}

fn name_of(store: &EntityStore, key: EntityKey) -> &'static str {
    let name = store
        .data(key)
        .map_or("", |data| ferrite_data::entity_props::get(data.kind).key);
    name.strip_prefix("minecraft:").unwrap_or(name)
}

/// `Entity.isPushable`: the living, except bats, armor stands and a ridden horse, and vehicles.
pub fn pushable(store: &EntityStore, key: EntityKey, riders: &impl Riders) -> bool {
    let (Some(data), Some(flags)) = (store.data(key), store.flags(key)) else {
        return false;
    };
    if flags.has(Flags::REMOVED) {
        return false;
    }
    let name = name_of(store, key);
    if data.mob.is_none() {
        return is_boat_name(name) || is_minecart_name(name);
    }
    data.mob.as_ref().is_some_and(|mob| mob.health > 0.0)
        && match name {
            "bat" | "armor_stand" => false,
            "horse" | "donkey" | "mule" | "skeleton_horse" | "zombie_horse" | "llama"
            | "trader_llama" | "camel" | "camel_husk" => riders.crew(data.uuid) == 0,
            _ => true,
        }
}

fn add_vel(store: &mut EntityStore, key: EntityKey, x: f64, z: f64) {
    let vel = store.vel(key).unwrap_or_default();
    store.set_vel(key, Vec3::new(vel.x + x, vel.y, vel.z + z));
}

/// One of two entities that touch.
#[derive(Debug, Clone, Copy)]
pub enum Body {
    Entity(EntityKey),
    /// A player: its own client moves it.
    Person(Person),
}

impl Body {
    fn pos(&self, store: &EntityStore) -> Vec3 {
        match self {
            Self::Entity(key) => store.pos(*key).unwrap_or_default(),
            Self::Person(person) => person.pos,
        }
    }

    fn uuid(&self, store: &EntityStore) -> Uuid {
        match self {
            Self::Entity(key) => store.data(*key).map_or(Uuid::nil(), |data| data.uuid),
            Self::Person(person) => person.uuid,
        }
    }
}

/// `Entity.push` between any two that have no rule of their own.
fn push_apart(store: &mut EntityStore, this: Body, other: Body, riders: &impl Riders) {
    let (a, b) = (this.uuid(store), other.uuid(store));
    if together(riders, a, b) {
        return;
    }
    let (from, to) = (this.pos(store), other.pos(store));
    let (mut dx, mut dz) = (to.x - from.x, to.z - from.z);
    let most = dx.abs().max(dz.abs());
    if most < f64::from(0.01_f32) {
        return;
    }
    let distance = most.sqrt();
    let scale = (1.0 / distance).min(1.0);
    dx = dx / distance * scale * f64::from(0.05_f32);
    dz = dz / distance * scale * f64::from(0.05_f32);
    if let Body::Entity(key) = this
        && riders.crew(a) == 0
        && pushable(store, key, riders)
    {
        add_vel(store, key, -dx, -dz);
    }
    if let Body::Entity(key) = other
        && riders.crew(b) == 0
        && pushable(store, key, riders)
    {
        add_vel(store, key, dx, dz);
    }
}

/// `AbstractMinecart.push`.
fn push_cart(store: &mut EntityStore, cart: EntityKey, other: Body, riders: &impl Riders) {
    let uuid = other.uuid(store);
    if riders.vehicle_of(uuid).is_some()
        && riders.vehicle_of(uuid) == store.data(cart).map(|data| data.uuid)
    {
        return;
    }
    let (from, to) = (store.pos(cart).unwrap_or_default(), other.pos(store));
    let (mut dx, mut dz) = (to.x - from.x, to.z - from.z);
    let square = dx * dx + dz * dz;
    if square < f64::from(1.0E-4_f32) {
        return;
    }
    let distance = square.sqrt();
    let scale = (1.0 / distance).min(1.0);
    dx = dx / distance * scale * f64::from(0.1_f32) * 0.5;
    dz = dz / distance * scale * f64::from(0.1_f32) * 0.5;
    match other {
        Body::Entity(key) if is_minecart_name(name_of(store, key)) => {
            push_other_cart(store, cart, key, dx, dz);
        }
        _ => {
            add_vel(store, cart, -dx, -dz);
            if let Body::Entity(key) = other {
                add_vel(store, key, dx / 4.0, dz / 4.0);
            }
        }
    }
}

/// `AbstractMinecart.pushOtherMinecart`: carts on one line share their speed.
fn push_other_cart(store: &mut EntityStore, cart: EntityKey, other: EntityKey, dx: f64, dz: f64) {
    let (from, to) = (
        store.pos(cart).unwrap_or_default(),
        store.pos(other).unwrap_or_default(),
    );
    let apart = Vec3::new(to.x - from.x, 0.0, to.z - from.z).normalize();
    let turn = store.data(cart).map_or(0.0, |data| data.yaw) * 0.017_453_292_f32;
    let facing = Vec3::new(f64::from(turn.cos()), 0.0, f64::from(turn.sin())).normalize();
    if apart.dot(facing).abs() < f64::from(0.8_f32) {
        return;
    }
    let (mine, theirs) = (
        store.vel(cart).unwrap_or_default(),
        store.vel(other).unwrap_or_default(),
    );
    let slowed = |vel: Vec3, by: f64| Vec3::new(vel.x * by, vel.y, vel.z * by);
    let furnace = |key| name_of(store, key) == "furnace_minecart";
    let (mine, theirs) = match (furnace(cart), furnace(other)) {
        (false, true) => (
            slowed(mine, 0.2) + Vec3::new(theirs.x - dx, 0.0, theirs.z - dz),
            slowed(theirs, 0.95),
        ),
        (true, false) => (
            slowed(mine, 0.95),
            slowed(theirs, 0.2) + Vec3::new(mine.x + dx, 0.0, mine.z + dz),
        ),
        _ => {
            let (x, z) = ((theirs.x + mine.x) / 2.0, (theirs.z + mine.z) / 2.0);
            (
                slowed(mine, 0.2) + Vec3::new(x - dx, 0.0, z - dz),
                slowed(theirs, 0.2) + Vec3::new(x + dx, 0.0, z + dz),
            )
        }
    };
    store.set_vel(cart, mine);
    store.set_vel(other, theirs);
}

/// `this.push(other)`, by the rule of what `this` is.
pub fn push(store: &mut EntityStore, this: Body, other: Body, riders: &impl Riders) {
    let Body::Entity(key) = this else {
        push_apart(store, this, other, riders);
        return;
    };
    let name = name_of(store, key);
    if is_minecart_name(name) {
        push_cart(store, key, other, riders);
        return;
    }
    if is_boat_name(name) {
        let Some(hull) = store.bbox(key) else {
            return;
        };
        let (bounds, boat) = match other {
            Body::Entity(key) => (store.bbox(key), is_boat_name(name_of(store, key))),
            Body::Person(person) => (Some(person.bounds), false),
        };
        // `AbstractBoat.push`: what stands on top is left alone.
        let limit = if boat { hull.max.y } else { hull.min.y };
        if !bounds.is_some_and(|b| b.min.y < limit || !boat && b.min.y == limit) {
            return;
        }
    }
    push_apart(store, this, other, riders);
}

/// `EntitySelector.pushableBy` of everything `area` touches, except `this`.
fn touched(store: &EntityStore, this: EntityKey, area: AABB, riders: &impl Riders) -> Vec<Body> {
    let mut found: Vec<Body> = Vec::new();
    store.query(area, |key| {
        if key != this && pushable(store, key, riders) {
            found.push(Body::Entity(key));
        }
    });
    let people = riders.people().iter();
    found.extend(
        people
            .filter(|person| person.bounds.intersects(area))
            .map(|&person| Body::Person(person)),
    );
    found
}

/// The end of `OldMinecartBehavior.tick`: a fast empty minecart takes in what it meets, any
/// other fast one pushes it, and a slow one only pushes carts.
pub(crate) fn cart_meets(store: &mut EntityStore, key: EntityKey, riders: &impl Riders) {
    let (Some(bounds), Some(uuid)) = (store.bbox(key), store.data(key).map(|data| data.uuid))
    else {
        return;
    };
    let reach = f64::from(0.2_f32);
    let near = touched(store, key, bounds.inflate(reach, 0.0, reach), riders);
    let speed = store.vel(key).unwrap_or_default().horizontal_distance_sqr();
    let rides = name_of(store, key) == "minecart" && speed >= 0.01;
    for body in near {
        let other = body.uuid(store);
        let cart = match body {
            Body::Entity(key) => is_minecart_name(name_of(store, key)),
            Body::Person(_) => false,
        };
        if rides {
            let stays = match body {
                Body::Entity(key) => name_of(store, key) == "iron_golem",
                Body::Person(_) => true,
            };
            if !stays && !cart && riders.crew(uuid) == 0 && riders.vehicle_of(other).is_none() {
                riders.board(other, uuid, "minecraft:minecart");
            } else {
                push(store, body, Body::Entity(key), riders);
            }
        } else if cart && riders.vehicle_of(other) != Some(uuid) {
            push(store, body, Body::Entity(key), riders);
        }
    }
}

/// The end of `AbstractBoat.tick`: animals get in while there is room, everything else is
/// pushed.
pub(crate) fn boat_meets(store: &mut EntityStore, key: EntityKey, riders: &impl Riders) {
    let (Some(bounds), Some((uuid, width))) = (
        store.bbox(key),
        store.data(key).map(|data| (data.uuid, data.width)),
    ) else {
        return;
    };
    let reach = f64::from(0.2_f32);
    let area = bounds.inflate(reach, f64::from(-0.01_f32), reach);
    let near = touched(store, key, area, riders);
    if near.is_empty() {
        return;
    }
    let name = name_of(store, key);
    let seats = if name.contains("_chest_") { 1 } else { 2 };
    let takes = !riders.steered(uuid) || riders.crew(uuid) == 0;
    for body in near {
        let other = body.uuid(store);
        if riders.vehicle_of(other) == Some(uuid) {
            continue;
        }
        if let Body::Entity(rider) = body
            && takes
            && riders.crew(uuid) < seats
            && riders.vehicle_of(other).is_none()
            && let Some(data) = store.data(rider)
            && data.width < width
            && data.mob.is_some()
            && !shuns_boats(data.kind)
        {
            riders.board(
                other,
                uuid,
                ferrite_data::entity_props::get(store.data(key).map_or(0, |data| data.kind)).key,
            );
        } else {
            push(store, Body::Entity(key), body, riders);
        }
    }
}

/// `#minecraft:cannot_be_pushed_onto_boats`.
fn shuns_boats(kind: u16) -> bool {
    let name = ferrite_data::entity_props::get(kind).key;
    matches!(
        name.strip_prefix("minecraft:").unwrap_or(name),
        "player"
            | "elder_guardian"
            | "cod"
            | "pufferfish"
            | "salmon"
            | "tropical_fish"
            | "dolphin"
            | "squid"
            | "glow_squid"
            | "tadpole"
            | "creaking"
            | "nautilus"
            | "zombie_nautilus"
            | "sulfur_cube"
    )
}

/// `LivingEntity.pushEntities` of a player: `person` pushes what it touches.
pub fn person_pushes(store: &mut EntityStore, person: Person, riders: &impl Riders) {
    let mut near = Vec::new();
    store.query(person.bounds, |key| {
        if pushable(store, key, riders) {
            near.push(key);
        }
    });
    for key in near {
        push(store, Body::Entity(key), Body::Person(person), riders);
    }
}

/// The blocks, and the entities a vehicle bumps into (`AbstractBoat.canVehicleCollide`).
pub(crate) struct Among<'a, B> {
    blocks: &'a B,
    boxes: Vec<AABB>,
}

impl<'a, B: BlockGetter> Among<'a, B> {
    pub fn new(
        store: &EntityStore,
        key: EntityKey,
        delta: Vec3,
        blocks: &'a B,
        riders: &impl Riders,
    ) -> Self {
        let mut boxes = Vec::new();
        if let (Some(bounds), Some(data)) = (store.bbox(key), store.data(key)) {
            let area = bounds.expand_towards(delta).inflate_all(1.0E-7);
            store.query(area, |other| {
                if other != key
                    && (pushable(store, other, riders) || solid(store, other))
                    && let (Some(bounds), Some(theirs)) = (store.bbox(other), store.data(other))
                    && !together(riders, data.uuid, theirs.uuid)
                {
                    boxes.push(bounds);
                }
            });
            for person in riders.people() {
                if person.bounds.intersects(area) && !together(riders, data.uuid, person.uuid) {
                    boxes.push(person.bounds);
                }
            }
        }
        Self { blocks, boxes }
    }
}

/// `Entity.canBeCollidedWith`, besides boats: a living shulker.
fn solid(store: &EntityStore, key: EntityKey) -> bool {
    name_of(store, key) == "shulker"
        && (store.data(key))
            .is_some_and(|data| data.mob.as_ref().is_some_and(|mob| mob.health > 0.0))
}

impl<B: BlockGetter> BlockGetter for Among<'_, B> {
    fn block_state(&self, x: i32, y: i32, z: i32) -> Option<u16> {
        self.blocks.block_state(x, y, z)
    }

    fn brightness(&self, x: i32, y: i32, z: i32) -> Option<u8> {
        self.blocks.brightness(x, y, z)
    }

    fn sky_light_level(&self, x: i32, y: i32, z: i32) -> Option<u8> {
        self.blocks.sky_light_level(x, y, z)
    }

    fn rain_at(&self, x: i32, y: i32, z: i32) -> Option<bool> {
        self.blocks.rain_at(x, y, z)
    }

    fn moving_boxes(&self, x: i32, y: i32, z: i32, out: &mut Vec<AABB>) {
        self.blocks.moving_boxes(x, y, z, out);
    }

    fn entity_boxes(&self, area: AABB, out: &mut Vec<AABB>) {
        out.extend(self.boxes.iter().filter(|b| b.intersects(area)));
    }

    fn fast_lava(&self) -> bool {
        self.blocks.fast_lava()
    }
}

/// Which persons are near a place, so that a mob does not look at every player.
struct Cells(FxMap<(i32, i32), Vec<usize>>);

impl Cells {
    fn covered(area: AABB) -> impl Iterator<Item = (i32, i32)> {
        let cell = |v: f64| (v.floor_i32()) >> 2;
        let (west, east) = (cell(area.min.x), cell(area.max.x));
        let (north, south) = (cell(area.min.z), cell(area.max.z));
        (west..=east).flat_map(move |x| (north..=south).map(move |z| (x, z)))
    }

    fn of(people: &[Person]) -> Self {
        let mut cells: FxMap<_, Vec<usize>> = FxMap::default();
        for (index, person) in people.iter().enumerate() {
            for cell in Self::covered(person.bounds) {
                cells.entry(cell).or_default().push(index);
            }
        }
        Self(cells)
    }

    /// The persons that may touch `area`, in their own order.
    fn at(&self, area: AABB, found: &mut Vec<usize>) {
        found.clear();
        if self.0.is_empty() {
            return;
        }
        found.extend(Self::covered(area).flat_map(|cell| self.0.get(&cell).into_iter().flatten()));
        found.sort_unstable();
        found.dedup();
    }
}

/// `LivingEntity.pushEntities` of every mob: it pushes what it touches. Returns the mobs that
/// more than `limit` others stand in this tick (`max_entity_cramming`), which hurts them.
pub fn mobs_push(
    store: &mut EntityStore,
    limit: usize,
    rng: &mut crate::Rng,
    riders: &impl Riders,
) -> Vec<EntityKey> {
    let mut crammed = Vec::new();
    let mut near = Vec::new();
    let cells = Cells::of(riders.people());
    let mut found = Vec::new();
    for dense in 0..store.len() {
        let key = store.keys()[dense];
        let data = store.data_at(dense);
        if !data.mob.as_ref().is_some_and(|mob| mob.health > 0.0)
            || store.flags_at(dense).has(Flags::REMOVED)
            || matches!(name_of(store, key), "bat" | "armor_stand")
        {
            continue;
        }
        let bounds = store.bbox_at(dense);
        near.clear();
        store.query(bounds, |other| {
            if other != key {
                near.push(Body::Entity(other));
            }
        });
        near.retain(|body| match body {
            Body::Entity(other) => pushable(store, *other, riders),
            Body::Person(_) => true,
        });
        cells.at(bounds, &mut found);
        near.extend(
            (found.iter().map(|&index| riders.people()[index]))
                .filter(|person| person.bounds.intersects(bounds))
                .map(Body::Person),
        );
        if limit > 0
            && near.len() >= limit
            && rng.next_int(4) == 0
            && near
                .iter()
                .filter(|body| riders.vehicle_of(body.uuid(store)).is_none())
                .count()
                >= limit
        {
            crammed.push(key);
        }
        for &body in &near {
            push(store, body, Body::Entity(key), riders);
        }
    }
    crammed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mob::{MobKind, new_mob};

    fn nobody(_: Uuid) -> bool {
        false
    }

    #[test]
    fn cells_find_everyone_who_touches() {
        let mut rng = crate::Rng::new(5);
        let mut place = |reach: f64| (rng.next_f64() - 0.5) * reach;
        let around = |x: f64, z: f64, half: f64| {
            AABB::new(x - half, 64.0, z - half, x + half, 65.8, z + half)
        };
        let people: Vec<Person> = (0..300)
            .map(|_| {
                let (x, z) = (place(60.0), place(60.0));
                Person {
                    uuid: Uuid::nil(),
                    pos: Vec3::new(x, 64.0, z),
                    bounds: around(x, z, 0.3),
                }
            })
            .collect();
        let cells = Cells::of(&people);
        let mut found = Vec::new();
        let mut touched = 0;
        for size in [0.2, 0.7, 2.0, 9.0] {
            for _ in 0..200 {
                let area = around(place(60.0), place(60.0), size);
                cells.at(area, &mut found);
                found.retain(|&i| people[i].bounds.intersects(area));
                let all: Vec<usize> = (0..people.len())
                    .filter(|&i| people[i].bounds.intersects(area))
                    .collect();
                assert_eq!(found, all);
                touched += all.len();
            }
        }
        assert!(touched > 100);
    }

    #[test]
    fn mobs_in_one_place_push_each_other_apart() {
        let mut rng = crate::Rng::new(1);
        let mut store = EntityStore::default();
        let mut cow = |x: f64| {
            let cow = new_mob(MobKind::Cow, Vec3::new(x, 64.0, 0.5), &mut rng);
            store.insert(cow)
        };
        let (left, right, far) = (cow(0.5), cow(1.0), cow(3.0));
        assert!(mobs_push(&mut store, 24, &mut crate::Rng::new(1), &nobody).is_empty());
        // Each of the two pushes both.
        let each = 0.5 / 0.5_f64.sqrt() * f64::from(0.05_f32);
        assert!((store.vel(left).unwrap().x + 2.0 * each).abs() < 1e-12);
        assert!((store.vel(right).unwrap().x - 2.0 * each).abs() < 1e-12);
        assert_eq!(store.vel(far).unwrap(), Vec3::ZERO);
    }

    #[test]
    fn too_many_mobs_in_one_place_are_crammed() {
        let mut rng = crate::Rng::new(1);
        let mut store = EntityStore::default();
        for _ in 0..24 {
            let cow = new_mob(MobKind::Cow, Vec3::new(0.5, 64.0, 0.5), &mut rng);
            store.insert(cow);
        }
        let crammed = |store: &mut EntityStore, rng: &mut crate::Rng| {
            (0..20)
                .map(|_| mobs_push(store, 24, rng, &nobody).len())
                .sum::<usize>()
        };
        assert_eq!(crammed(&mut store, &mut rng), 0, "24 may stand together");
        let cow = new_mob(MobKind::Cow, Vec3::new(0.5, 64.0, 0.5), &mut rng);
        store.insert(cow);
        assert!(crammed(&mut store, &mut rng) > 0);
    }
}
