//! Droppers and dispensers (vanilla `DropperBlockEntity`/`DispenserBlockEntity`).
//!
//! Both are nine-slot block entities that fire one item when a redstone signal rises. A dropper
//! moves the item into the container it faces (or drops it on the ground); a dispenser uses the
//! item's own behaviour (`DispenseItemBehavior.bootStrap`), and everything else is dropped like a
//! dropper does.

use ferrite_data::blocks;
use ferrite_entity::Rng;
use ferrite_item::ItemStack;
use ferrite_math::Vec3;
use ferrite_nbt::Tag;
use std::collections::HashMap;

use super::anvil::AnvilChunkSource;
use super::block_container;
use super::redstone::{Redstone, RedstoneWorld};
use ferrite_region::ChunkPos;

/// Slots of one dropper or dispenser.
pub const SIZE: usize = 9;

/// Which of the three redstone-triggered blocks this is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Dropper,
    Dispenser,
    Crafter,
}

impl Kind {
    pub fn block(self) -> &'static str {
        match self {
            Self::Dropper => "minecraft:dropper",
            Self::Dispenser => "minecraft:dispenser",
            Self::Crafter => "minecraft:crafter",
        }
    }
}

/// The block entity state of a dropper or dispenser, or of a crafter.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DispenserData {
    pub items: Vec<ItemStack>,
    /// Vanilla `CrafterBlockEntity.disabledSlots`: one bit per crafter input. Always 0 for a
    /// dropper or dispenser.
    pub disabled: u16,
}

/// What a trigger did with one item. The region carries it out and reports whether it worked;
/// [`events`] then gives the sounds and smoke of the behaviour.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// `ProjectileDispenseBehavior`: the stack's projectile leaves along `direction`
    /// ([`launch_of`] gives its speed and sound).
    Projectile {
        stack: ItemStack,
        pos: [f64; 3],
        direction: [f64; 3],
    },
    /// `ShulkerBoxDispenseBehavior`: the box, with what `stack` holds.
    PlaceShulker {
        pos: [i32; 3],
        state: u16,
        stack: ItemStack,
    },
    /// A block set by a behaviour.
    PlaceBlock { pos: [i32; 3], state: u16 },
    /// `Level.destroyBlock(pos, true)` followed by the new block: a bucket emptied into grass.
    ReplaceBlock { pos: [i32; 3], old: u16, state: u16 },
    /// `DefaultDispenseItemBehavior.spawnItem`: the stack pops out of the face.
    Drop {
        pos: [f64; 3],
        facing: [i32; 3],
        stack: ItemStack,
    },
    /// A behaviour that hands the item to the default one, which plays its own sound and smoke
    /// before the outer behaviour plays them again.
    Fallback(Box<Action>),
    /// The remainder of a used item that no longer fits inside, ejected with a sound of its own.
    Overflow(Box<Action>),
    /// Several effects of one dispense.
    Many(Vec<Action>),
    /// The TNT item: a primed TNT in the facing block unless `tnt_explodes` is off.
    Tnt { at: [i32; 3], slot: usize },
    /// Flint and steel: `place` is the lit block or the fire, `tnt` a TNT block to prime.
    /// The tool wears even with nothing to light.
    Ignite {
        at: [i32; 3],
        slot: usize,
        place: Option<u16>,
        tnt: bool,
    },
    /// Bone meal grew something at `at`: the blocks that changed, and a stage-1 sapling the region
    /// has to grow into a tree.
    BoneMeal {
        at: [i32; 3],
        changed: Vec<[i32; 3]>,
        tree: Option<[i32; 3]>,
    },
    /// A boat or minecart entity placed by its dispense behaviour.
    Vehicle {
        stack: ItemStack,
        name: String,
        pos: [f64; 3],
        yaw: f32,
    },
    /// A spawn egg's mob, placed in the facing block; `settle` moves it down onto the floor.
    SpawnMob {
        kind: ferrite_entity::mob::MobKind,
        at: [i32; 3],
        slot: usize,
        settle: bool,
    },
    /// An armor stand facing the way the dispenser does.
    ArmorStand {
        stack: ItemStack,
        at: [i32; 3],
        yaw: f32,
    },
    /// The mob of a mob bucket.
    ReleaseMob { stack: ItemStack, at: [i32; 3] },
    /// `EquipmentDispenseItemBehavior.dispenseEquipment` with the item in `slot`. When nobody in
    /// the facing block can wear it, a skull or carved pumpkin (`optional`) stays inside and
    /// anything else is ejected.
    Equip {
        at: [i32; 3],
        slot: usize,
        worn: ferrite_entity::EquipmentSlot,
        optional: bool,
    },
    /// A block a sulfur cube in the facing block swallows, else ejected.
    Swallow { at: [i32; 3], slot: usize },
    /// Shears used on whatever stands in the facing block (`ShearsDispenseItemBehavior`).
    Shear { at: [i32; 3], slot: usize },
    /// Shears or a glass bottle on a full hive: it is emptied, its bees come out and shears also
    /// take the honeycomb.
    HarvestHive {
        at: [i32; 3],
        state: u16,
        comb: bool,
    },
    /// A chest for a tame donkey, mule or llama in the facing block, else ejected.
    HorseChest { at: [i32; 3], slot: usize },
    /// A brush on whatever stands in the facing block: an adult armadillo sheds a scute and the
    /// brush wears by sixteen.
    Brush { at: [i32; 3], slot: usize },
    /// A sound in the middle of a block.
    Sound { at: [i32; 3], sound: &'static str },
    /// The five splashes of a water bottle emptied on dirt.
    Splashes { at: [i32; 3] },
    /// Water that boils away in the nether.
    Evaporate { at: [i32; 3] },
    /// A level event with no block change of its own (honeycomb's wax-on `3003`).
    Event { event: i32, at: [i32; 3], data: i32 },
    /// A dropper put its item into the composter below: the level event `1500` says whether that
    /// added a layer, and a full one ripens 20 ticks later.
    Composted {
        at: [i32; 3],
        state: u16,
        grew: bool,
        ready: bool,
    },
    /// A crafter made something; `drops` is what did not fit into the container it faces.
    Crafted {
        recipe: Option<String>,
        output: Option<String>,
        drops: Vec<Action>,
    },
    /// The crafter has no recipe (`1050`).
    CraftFailed,
    /// The behaviour had nothing to act on (the failure click, `1001`).
    Failed,
    /// The dispenser had no item to give (only the failure click).
    Empty,
    /// The dropper moved its item into a container, or could not: no sound either way.
    Nothing,
}

/// `ProjectileItem.DispenseConfig` of an item: power, uncertainty and the sound event.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Launch {
    pub power: f64,
    pub uncertainty: f64,
    pub event: i32,
}

/// [`Launch`] of the items `DispenserBlock.registerProjectileBehavior` lists.
pub fn launch_of(name: &str) -> Option<Launch> {
    let (power, uncertainty, event) = match name.strip_prefix("minecraft:").unwrap_or(name) {
        "arrow" | "tipped_arrow" | "spectral_arrow" | "egg" | "blue_egg" | "brown_egg"
        | "snowball" => (1.1, 6.0, 1002),
        "experience_bottle" | "splash_potion" | "lingering_potion" => (1.1 * 1.25, 3.0, 1002),
        "firework_rocket" => (0.5, 1.0, 1004),
        // These two pick their direction themselves (`FireChargeItem.asProjectile`).
        "fire_charge" => (1.0, 6.666_666_5, 1018),
        "wind_charge" => (1.0, 6.666_666_5, 1051),
        _ => return None,
    };
    Some(Launch {
        power,
        uncertainty,
        event,
    })
}

/// The level events of a behaviour, as `(event, data)` at the dispenser: its sound (`1000`, `1001`
/// when it failed, or the projectile's own) and the smoke `2000` towards `offset`.
pub fn events(action: &Action, success: bool, offset: [i32; 3]) -> Vec<(i32, i32)> {
    let direction = match offset {
        [0, -1, 0] => 0,
        [0, 1, 0] => 1,
        [0, 0, -1] => 2,
        [0, 0, 1] => 3,
        [-1, 0, 0] => 4,
        _ => 5,
    };
    let smoke = (2000, direction);
    match action {
        Action::Nothing | Action::Composted { .. } => Vec::new(),
        Action::Empty => vec![(1001, 0)],
        Action::CraftFailed => vec![(1050, 0)],
        Action::Crafted { drops, .. } => drops
            .iter()
            .flat_map(|_| [(1049, 0), (2010, direction)])
            .collect(),
        Action::Projectile { stack, .. } => vec![
            (
                stack
                    .name()
                    .and_then(launch_of)
                    .map_or(1002, |launch| launch.event),
                0,
            ),
            smoke,
        ],
        Action::Fallback(_) => vec![(1000, 0), smoke, (1000, 0), smoke],
        Action::Many(list) if list.iter().any(|each| matches!(each, Action::Overflow(_))) => {
            vec![(1000, 0), smoke, (1000, 0), smoke]
        }
        _ if success => vec![(1000, 0), smoke],
        _ => vec![(1001, 0), smoke],
    }
}

fn name_at(source: &AnvilChunkSource, [x, y, z]: [i32; 3]) -> Option<&'static str> {
    source
        .block(x, y, z)
        .and_then(|state| u16::try_from(state).ok())
        .and_then(blocks::state)
        .map(|(name, _)| name)
}

fn property_at<'a>(source: &AnvilChunkSource, [x, y, z]: [i32; 3], key: &str) -> Option<&'a str> {
    let state = u16::try_from(source.block(x, y, z)?).ok()?;
    let (_, props) = blocks::state(state)?;
    props
        .iter()
        .find(|(name, _)| *name == key)
        .map(|(_, value)| *value)
}

/// The block a dropper, dispenser, or crafter faces, as an offset.
pub fn facing(source: &AnvilChunkSource, [x, y, z]: [i32; 3]) -> Option<[i32; 3]> {
    if let Some(dir) = property_at(source, [x, y, z], "facing") {
        return Some(match dir {
            "down" => [0, -1, 0],
            "up" => [0, 1, 0],
            "north" => [0, 0, -1],
            "south" => [0, 0, 1],
            "west" => [-1, 0, 0],
            "east" => [1, 0, 0],
            _ => return None,
        });
    }
    // Crafter uses `orientation` (`front_top`, e.g. `north_up`, `down_north`).
    let front = property_at(source, [x, y, z], "orientation")?
        .split('_')
        .next()?;
    Some(match front {
        "down" => [0, -1, 0],
        "up" => [0, 1, 0],
        "north" => [0, 0, -1],
        "south" => [0, 0, 1],
        "west" => [-1, 0, 0],
        "east" => [1, 0, 0],
        _ => return None,
    })
}

/// The dropper, dispenser, or crafter at a block name.
pub fn kind(name: &str) -> Option<Kind> {
    match name {
        "minecraft:dropper" => Some(Kind::Dropper),
        "minecraft:dispenser" => Some(Kind::Dispenser),
        "minecraft:crafter" => Some(Kind::Crafter),
        _ => None,
    }
}

/// Reads a dropper's, dispenser's or crafter's items and disabled slots.
pub fn load(source: &AnvilChunkSource, [x, y, z]: [i32; 3]) -> DispenserData {
    let disabled = match source
        .block_entity(x, y, z)
        .and_then(|entity| entity.data.get("disabled_slots").cloned())
    {
        Some(Tag::IntArray(indices)) => {
            indices
                .into_iter()
                .fold(0, |mask, slot| match usize::try_from(slot) {
                    Ok(slot) if slot < ferrite_inventory::CRAFTER_SLOTS => mask | (1 << slot),
                    _ => mask,
                })
        }
        _ => 0,
    };
    DispenserData {
        items: block_container::load_slots(source, [x, y, z], SIZE),
        disabled,
    }
}

/// `CrafterBlockEntity.getRedstoneSignal`: how many slots are filled or disabled.
pub fn crafter_signal(source: &AnvilChunkSource, pos: [i32; 3]) -> u8 {
    let data = load(source, pos);
    (0..SIZE)
        .filter(|&slot| !data.items[slot].is_empty() || data.disabled & (1 << slot) != 0)
        .count() as u8
}

/// Writes the items back, keeping the block entity's other NBT. A crafter also stores its
/// disabled slots as vanilla's `disabled_slots` int array.
pub fn store(source: &AnvilChunkSource, [x, y, z]: [i32; 3], kind: Kind, data: &DispenserData) {
    block_container::store_slots(source, [x, y, z], kind.block(), &data.items);
    if kind != Kind::Crafter {
        return;
    }
    let indices: Vec<i32> = (0..ferrite_inventory::CRAFTER_SLOTS)
        .filter(|slot| data.disabled & (1 << slot) != 0)
        .map(|slot| slot as i32)
        .collect();
    let result = source.update_block_entity(x, y, z, |entity| {
        let Some(entity) = entity else {
            return (false, ());
        };
        entity
            .data
            .insert("disabled_slots".into(), Tag::IntArray(indices));
        (true, ())
    });
    if let Err(error) = result {
        tracing::warn!(x, y, z, %error, "could not store crafter disabled slots");
    }
}

/// Vanilla `DispenserBlockEntity.getRandomSlot`: every filled slot is equally likely.
fn random_slot(items: &[ItemStack], rng: &mut Rng) -> Option<usize> {
    let mut chosen = None;
    let mut odds = 1;
    for (slot, stack) in items.iter().enumerate() {
        if !stack.is_empty() {
            if rng.next_int(odds) == 0 {
                chosen = Some(slot);
            }
            odds += 1;
        }
    }
    chosen
}

/// `DispenserBlock.getDispensePosition(source, scale, (0, lift, 0))`.
fn dispense_position(pos: [i32; 3], offset: [i32; 3], scale: f64, lift: f64) -> [f64; 3] {
    [
        f64::from(pos[0]) + 0.5 + f64::from(offset[0]) * scale,
        f64::from(pos[1]) + 0.5 + f64::from(offset[1]) * scale + lift,
        f64::from(pos[2]) + 0.5 + f64::from(offset[2]) * scale,
    ]
}

fn direction(offset: [i32; 3]) -> [f64; 3] {
    offset.map(f64::from)
}

/// `Direction.toYRot` of a facing; up and down count as south.
fn yaw_of(offset: [i32; 3]) -> f32 {
    match offset {
        [0, _, -1] => 180.0,
        [-1, _, 0] => 90.0,
        [1, _, 0] => 270.0,
        _ => 0.0,
    }
}

/// `Projectile.getMovementToShoot`: the normalized direction plus a triangular deviation of
/// `0.0172275 * uncertainty` on every axis, scaled by `power`.
pub fn shoot_velocity(
    direction: [f64; 3],
    power: f64,
    uncertainty: f64,
    rng: &mut Rng,
) -> [f64; 3] {
    let length = direction.iter().map(|c| c * c).sum::<f64>().sqrt();
    let spread = 0.017_227_5 * uncertainty;
    let mut out = [0.0; 3];
    for (axis, value) in out.iter_mut().enumerate() {
        let unit = if length < 1.0e-5 {
            0.0
        } else {
            direction[axis] / length
        };
        *value = (unit + rng.triangle(0.0, spread)) * power;
    }
    out
}

/// `DefaultDispenseItemBehavior.spawnItem` of one stack.
fn drop_of(pos: [i32; 3], offset: [i32; 3], stack: ItemStack) -> Action {
    let mut at = dispense_position(pos, offset, 0.7, 0.0);
    at[1] -= if offset[1] != 0 { 0.125 } else { 0.15625 };
    Action::Drop {
        pos: at,
        facing: offset,
        stack,
    }
}

/// `stack` pops out of the dispenser at `pos`.
pub fn drop_from(source: &AnvilChunkSource, pos: [i32; 3], stack: ItemStack) -> Option<Action> {
    Some(drop_of(pos, facing(source, pos)?, stack))
}

/// Writes a number into a crafter's block entity.
fn set_crafter(source: &AnvilChunkSource, [x, y, z]: [i32; 3], key: &str, value: i32) {
    let result = source.update_block_entity(x, y, z, |entity| {
        let Some(entity) = entity else {
            return (false, ());
        };
        entity.data.insert(key.into(), Tag::Int(value));
        (true, ())
    });
    if let Err(error) = result {
        tracing::warn!(x, y, z, %error, "could not store a crafter's state");
    }
}

/// One dispense in progress: the item in `slot` meets the block in front.
struct Shot<'a> {
    source: &'a AnvilChunkSource,
    pos: [i32; 3],
    kind: Kind,
    data: DispenserData,
    slot: usize,
    offset: [i32; 3],
    target: [i32; 3],
}

impl Shot<'_> {
    fn stack(&self) -> &ItemStack {
        &self.data.items[self.slot]
    }

    fn save(&self) {
        store(self.source, self.pos, self.kind, &self.data);
    }

    /// Takes one item out of the slot (`ItemStack.split(1)`).
    fn take(&mut self) -> ItemStack {
        let stack = &mut self.data.items[self.slot];
        let one = stack.copy_with_count(1);
        stack.count -= 1;
        if stack.count <= 0 {
            *stack = ItemStack::empty();
        }
        self.save();
        one
    }

    /// What happens in place of the dispense because plugins want it otherwise.
    fn offered(&mut self, plugins: Option<&super::plugin_blocks::BlockGuard>) -> Option<Action> {
        let one = self.stack().copy_with_count(1);
        let answer = plugins?.dispenses(self.pos, &one);
        // A plugin may have changed what is inside.
        self.data = load(self.source, self.pos);
        if self.stack().item != one.item {
            return Some(Action::Nothing);
        }
        match answer {
            None => Some(Action::Nothing),
            Some(None) => None,
            Some(Some(other)) => {
                self.take();
                Some(drop_of(self.pos, self.offset, other))
            }
        }
    }

    fn eject(&mut self) -> Action {
        let stack = self.take();
        drop_of(self.pos, self.offset, stack)
    }

    /// `this.defaultDispenseItemBehavior.dispense(source, dispensed)` inside another behaviour.
    fn fallback(&mut self) -> Action {
        Action::Fallback(Box::new(self.eject()))
    }

    /// `DefaultDispenseItemBehavior.consumeWithRemainder`: one item is used up and its remainder
    /// (an empty bucket) takes its place, joins another stack, or is ejected.
    fn consume(&mut self, remainder: ItemStack, mut done: Vec<Action>) -> Action {
        self.take();
        if self.stack().is_empty() {
            self.data.items[self.slot] = remainder;
        } else if let Some(left) = super::hopper::insert(&mut self.data.items, remainder) {
            let drop = drop_of(self.pos, self.offset, left);
            done.push(Action::Overflow(Box::new(drop)));
        }
        self.save();
        Action::Many(done)
    }
}

/// Vanilla `DispenserBlock.dispenseFrom`, `DropperBlock.dispenseFrom` and
/// `CrafterBlock.dispenseFrom`: uses one item and reports what the region must spawn or apply.
pub fn dispense(
    source: &AnvilChunkSource,
    entities: &ferrite_entity::EntityStore,
    pos: [i32; 3],
    kind: Kind,
    peaceful: bool,
    rng: &mut Rng,
    plugins: Option<&super::plugin_blocks::BlockGuard>,
) -> Action {
    let Some(offset) = facing(source, pos) else {
        return Action::Nothing;
    };
    let target = [pos[0] + offset[0], pos[1] + offset[1], pos[2] + offset[2]];
    let data = load(source, pos);
    if kind == Kind::Crafter {
        return craft(source, entities, pos, offset, data, rng, plugins);
    }
    let Some(slot) = random_slot(&data.items, rng) else {
        return Action::Empty;
    };
    let mut shot = Shot {
        source,
        pos,
        kind,
        data,
        slot,
        offset,
        target,
    };
    if kind == Kind::Dropper {
        if offset == [0, -1, 0]
            && let Some(state) = state_at(source, target)
            && super::composter::level_of(state)
                .is_some_and(|level| level < super::composter::MAX_LEVEL)
            && let Some(super::composter::ComposterUse::Filled { state: next, ready }) =
                super::composter::use_on(state, shot.stack(), rng)
        {
            shot.take();
            return Action::Composted {
                at: target,
                state: next,
                grew: next != state,
                ready,
            };
        }
        // A container in front takes the item or the dropper keeps it.
        let mut one = [shot.stack().copy_with_count(1)];
        return match super::hopper::give(source, entities, pos, offset, &mut one, rng, plugins) {
            None => match shot.offered(plugins) {
                Some(instead) => instead,
                None => shot.eject(),
            },
            Some(moved) => {
                if moved {
                    shot.take();
                }
                Action::Nothing
            }
        };
    }
    if let Some(instead) = shot.offered(plugins) {
        return instead;
    }
    let name = shot
        .stack()
        .name()
        .map(|name| name.strip_prefix("minecraft:").unwrap_or(name).to_owned())
        .unwrap_or_default();
    behave(&mut shot, &name, peaceful, rng, plugins)
}

/// `CrafterBlock.dispenseFrom`: matches the grid, uses one item of every slot and passes the
/// result and what the ingredients leave behind on to `dispenseItem`.
fn craft(
    source: &AnvilChunkSource,
    entities: &ferrite_entity::EntityStore,
    pos: [i32; 3],
    offset: [i32; 3],
    mut data: DispenserData,
    rng: &mut Rng,
    plugins: Option<&super::plugin_blocks::BlockGuard>,
) -> Action {
    let crafter = super::crafting::crafter();
    let disabled = data.disabled;
    let mut grid = data.items.clone();
    for (slot, item) in grid.iter_mut().enumerate() {
        if disabled & (1 << slot) != 0 {
            *item = ItemStack::empty();
        }
    }
    let output = crafter.craft(&grid, 3);
    if output.is_empty() {
        return Action::CraftFailed;
    }
    let recipe = super::crafting::crafter_recipe(&grid, 3);
    // `CraftingRecipe.getRemainingItems`: a copied book stays, buckets and bottles come back.
    let kept = crafter.remainder(&grid, 3);
    let mut results = vec![output.clone()];
    for (slot, item) in data.items.iter_mut().enumerate() {
        if item.is_empty() || disabled & (1 << slot) != 0 {
            continue;
        }
        if kept == Some(slot) {
            results.push(item.copy_with_count(1));
        } else if let Some(rest) = ferrite_inventory::craft_remainder(item.item) {
            results.push(rest);
        }
        item.count -= 1;
        if item.count <= 0 {
            *item = ItemStack::empty();
        }
    }
    store(source, pos, Kind::Crafter, &data);
    let mut drops = Vec::new();
    for result in results {
        let mut rest = [result];
        while !rest[0].is_empty()
            && super::hopper::give(source, entities, pos, offset, &mut rest, rng, plugins)
                == Some(true)
        {}
        let [rest] = rest;
        if !rest.is_empty() {
            drops.push(drop_of(pos, offset, rest));
        }
    }
    Action::Crafted {
        recipe,
        output: output.name().map(str::to_owned),
        drops,
    }
}

/// `ItemStack.hurtAndBreak`: `amount` points of damage, and the last point breaks the item.
fn hurt_and_break_by(item: &mut ItemStack, amount: i32) {
    let worn = item.damage() + amount;
    if item.max_damage().is_some_and(|max| worn >= max) {
        *item = ItemStack::empty();
    } else if item.max_damage().is_some() {
        item.components.insert(
            ferrite_item::component_ids::DAMAGE,
            ferrite_item::Component::Damage(worn),
        );
    }
}

/// Wears the tool in `slot` of the dispenser at `pos`.
pub fn wear_slot(source: &AnvilChunkSource, pos: [i32; 3], slot: usize, amount: i32) {
    let mut data = load(source, pos);
    if let Some(item) = data.items.get_mut(slot).filter(|item| !item.is_empty()) {
        hurt_and_break_by(item, amount);
        store(source, pos, Kind::Dispenser, &data);
    }
}

/// The item in `slot`, left where it is.
pub fn peek_slot(source: &AnvilChunkSource, pos: [i32; 3], slot: usize) -> ItemStack {
    load(source, pos)
        .items
        .get(slot)
        .map_or_else(ItemStack::empty, |stack| stack.copy_with_count(1))
}

/// Takes one item out of `slot` for a behaviour whose success only the region could tell.
pub fn take_slot(source: &AnvilChunkSource, pos: [i32; 3], slot: usize) -> ItemStack {
    let mut data = load(source, pos);
    let Some(item) = data.items.get_mut(slot).filter(|item| !item.is_empty()) else {
        return ItemStack::empty();
    };
    let one = item.copy_with_count(1);
    item.count -= 1;
    if item.count <= 0 {
        *item = ItemStack::empty();
    }
    store(source, pos, Kind::Dispenser, &data);
    one
}

/// The default behaviour for `slot`: the item pops out.
pub fn eject_slot(source: &AnvilChunkSource, pos: [i32; 3], slot: usize) -> Option<Action> {
    let offset = facing(source, pos)?;
    let stack = take_slot(source, pos, slot);
    (!stack.is_empty()).then(|| drop_of(pos, offset, stack))
}

/// Reads the facing block's state.
fn state_at(source: &AnvilChunkSource, pos: [i32; 3]) -> Option<u16> {
    source
        .block(pos[0], pos[1], pos[2])
        .and_then(|state| u16::try_from(state).ok())
}

fn is_air(state: u16) -> bool {
    ferrite_data::block_props::get(state).is_air
}

fn holds_water(state: u16) -> bool {
    use ferrite_data::block_props::FluidKind;
    ferrite_data::block_props::get(state)
        .fluid
        .is_some_and(|(kind, _, _)| matches!(kind, FluidKind::Water | FluidKind::FlowingWater))
}

/// Fire placement checks over a bare chunk source.
struct SourceFire<'a>(&'a AnvilChunkSource);

impl super::fire::FireWorld for SourceFire<'_> {
    fn block(&self, x: i32, y: i32, z: i32) -> Option<u16> {
        state_at(self.0, [x, y, z])
    }
    fn set_block(&mut self, x: i32, y: i32, z: i32, state: u16) {
        let _ = self.0.set_block(x, y, z, u32::from(state));
    }
    fn owns(&self, _x: i32, _z: i32) -> bool {
        true
    }
}

/// `EquipmentDispenseItemBehavior`: the slot an equippable item is worn in, `None` when a
/// dispenser does not put it on anyone (`Equippable.dispensable`).
fn worn_slot(stack: &ItemStack) -> Option<ferrite_entity::EquipmentSlot> {
    use ferrite_entity::EquipmentSlot;
    if let Some(ferrite_item::Component::Opaque(Tag::Compound(equippable))) =
        stack.effective_component(ferrite_item::component_ids::EQUIPPABLE)
        && matches!(equippable.get("dispensable"), Some(Tag::Byte(0)))
    {
        return None;
    }
    Some(match ferrite_inventory::equipment_slot(stack) {
        "feet" => EquipmentSlot::Feet,
        "legs" => EquipmentSlot::Legs,
        "chest" => EquipmentSlot::Chest,
        "head" => EquipmentSlot::Head,
        "body" => EquipmentSlot::Body,
        "saddle" => EquipmentSlot::Saddle,
        "offhand" => EquipmentSlot::OffHand,
        _ => return None,
    })
}

fn equip(shot: &mut Shot<'_>, optional: bool) -> Action {
    match worn_slot(shot.stack()) {
        Some(worn) => Action::Equip {
            at: shot.target,
            slot: shot.slot,
            worn,
            optional,
        },
        None if optional => Action::Failed,
        None => shot.eject(),
    }
}

/// `BucketItem.emptyContents` of a dispensed bucket: what happens to the block in front, or
/// `None` when the bucket does not fit there.
fn empty_bucket(shot: &Shot<'_>, fluid: &str, state: u16) -> Option<Action> {
    let at = shot.target;
    if fluid == "powder_snow" {
        // `SolidBucketItem.emptyContents`: only into an empty block.
        return is_air(state).then_some(Action::Many(vec![
            Action::PlaceBlock {
                pos: at,
                state: blocks::default_state("powder_snow")?,
            },
            Action::Sound {
                at,
                sound: "minecraft:item.bucket.empty_powder_snow",
            },
        ]));
    }
    let sound = Action::Sound {
        at,
        sound: if fluid == "lava" {
            "minecraft:item.bucket.empty_lava"
        } else {
            "minecraft:item.bucket.empty"
        },
    };
    let props = ferrite_data::block_props::get(state);
    let (name, properties) = blocks::state(state)?;
    // `SimpleWaterloggedBlock.canPlaceLiquid` also says yes to a block that is wet already.
    let fills = fluid == "water"
        && properties.iter().any(|(key, _)| *key == "waterlogged")
        && !properties.contains(&("type", "double"));
    if !props.is_air && !super::blocks::washes_away(state) && !fills {
        return None;
    }
    if fluid == "water" && shot.source.dimension().shape() == super::Dimension::Nether {
        return Some(Action::Evaporate { at });
    }
    if fills {
        let wet = super::blocks::with_props(state, &[("waterlogged", "true")])?;
        return Some(Action::Many(vec![
            Action::PlaceBlock {
                pos: at,
                state: wet,
            },
            sound,
        ]));
    }
    let filled = blocks::default_state(fluid)?;
    let liquid = matches!(
        name,
        "minecraft:water" | "minecraft:lava" | "minecraft:bubble_column"
    );
    let place = if props.is_air || liquid {
        Action::PlaceBlock {
            pos: at,
            state: filled,
        }
    } else {
        Action::ReplaceBlock {
            pos: at,
            old: state,
            state: filled,
        }
    };
    Some(Action::Many(vec![place, sound]))
}

/// `BucketPickup.pickupBlock` of the block in front: the full bucket and the state left behind.
fn fill_bucket(state: u16) -> Option<(&'static str, u16)> {
    let (block, props) = blocks::state(state)?;
    let source_block = props
        .iter()
        .any(|(key, value)| *key == "level" && *value == "0");
    let air = blocks::default_state("air")?;
    Some(match block {
        "minecraft:water" if source_block => ("minecraft:water_bucket", air),
        "minecraft:lava" if source_block => ("minecraft:lava_bucket", air),
        "minecraft:bubble_column" => ("minecraft:water_bucket", air),
        "minecraft:powder_snow" => ("minecraft:powder_snow_bucket", air),
        _ if props.contains(&("waterlogged", "true")) => (
            "minecraft:water_bucket",
            super::blocks::with_props(state, &[("waterlogged", "false")])?,
        ),
        _ => return None,
    })
}

/// `Direction.getOpposite().get2DDataValue() * 4` style rotation of a dispensed skull
/// (`RotationSegment.convertToSegment`).
fn skull_state(offset: [i32; 3]) -> Option<u16> {
    let rotation = match offset {
        [-1, 0, 0] => "4",
        [0, 0, -1] => "8",
        [1, 0, 0] => "12",
        _ => "0",
    };
    blocks::state_id("wither_skeleton_skull", &[("rotation", rotation)])
}

/// The `DispenseItemBehavior` registered for `name`, or the default for its kind
/// (`DispenserBlock.getDefaultDispenseMethod`).
fn behave(
    shot: &mut Shot<'_>,
    name: &str,
    peaceful: bool,
    rng: &mut Rng,
    plugins: Option<&super::plugin_blocks::BlockGuard>,
) -> Action {
    let (source, pos, offset, target, slot) =
        (shot.source, shot.pos, shot.offset, shot.target, shot.slot);
    let Some(state) = state_at(source, target) else {
        return Action::Nothing;
    };
    let Some((block, props)) = blocks::state(state) else {
        return Action::Nothing;
    };
    if launch_of(name).is_some() {
        let at = match name {
            "firework_rocket" => dispense_position(pos, offset, 0.500_009_999_999_747_4, 0.0),
            "fire_charge" | "wind_charge" => dispense_position(pos, offset, 1.0, 0.0),
            _ => dispense_position(pos, offset, 0.7, 0.1),
        };
        return Action::Projectile {
            stack: shot.take(),
            pos: at,
            direction: direction(offset),
        };
    }
    if let Some(boat) = Some(name).filter(|name| ferrite_entity::vehicle::is_boat_name(name)) {
        // `BoatDispenseItemBehavior`: onto water in front, or through air onto the water below.
        let below = state_at(source, [target[0], target[1] - 1, target[2]]);
        let lift = if holds_water(state) {
            1.0
        } else if is_air(state) && below.is_some_and(holds_water) {
            0.0
        } else {
            return shot.fallback();
        };
        let width = ferrite_data::entity_props::by_name(boat).map_or(1.375, |props| props.width);
        let reach = 0.5625 + f64::from(width) / 2.0;
        let mut at = dispense_position(pos, offset, reach, 0.0);
        at[1] = f64::from(pos[1]) + 0.5 + f64::from(offset[1]) * 1.125 + lift;
        return Action::Vehicle {
            stack: shot.take(),
            name: boat.to_owned(),
            pos: at,
            yaw: yaw_of(offset),
        };
    }
    if ferrite_entity::vehicle::is_minecart_name(name) {
        // `MinecartDispenseItemBehavior`: onto a rail in front or the rail below an air cell.
        let rail = |state: u16| {
            blocks::state(state)
                .filter(|(name, _)| ferrite_data::tags::contains("block", "rails", name))
                .map(|(_, props)| {
                    props
                        .iter()
                        .any(|(key, value)| *key == "shape" && value.starts_with("ascending"))
                })
        };
        let below = state_at(source, [target[0], target[1] - 1, target[2]]);
        let lift = match (rail(state), below.and_then(rail)) {
            (Some(slope), _) => {
                if slope {
                    0.6
                } else {
                    0.1
                }
            }
            (None, Some(slope)) if is_air(state) => {
                if slope && offset[1] != -1 {
                    -0.4
                } else {
                    -0.9
                }
            }
            _ => return shot.fallback(),
        };
        let mut at = dispense_position(pos, offset, 1.125, 0.0);
        at[1] = f64::from(pos[1] + offset[1]) + lift;
        return Action::Vehicle {
            stack: shot.take(),
            name: name.to_owned(),
            pos: at,
            yaw: 0.0,
        };
    }
    if block_container::is_shulker_box(name) {
        return shulker_box(shot, name, state).unwrap_or(Action::Failed);
    }
    if let Some(kind) = shot.stack().name().and_then(spawn_egg_mob) {
        // `EntityType.canSpawn`: a monster's egg does nothing in Peaceful and is kept.
        if peaceful && !kind.allowed_in_peaceful() {
            return Action::Many(Vec::new());
        }
        return Action::SpawnMob {
            kind,
            at: target,
            slot,
            settle: offset[1] != 1,
        };
    }
    let mob_bucket = ferrite_entity::bucket::mob_in(&format!("minecraft:{name}")).is_some();
    let fluid = match name {
        "lava_bucket" => Some("lava"),
        "powder_snow_bucket" => Some("powder_snow"),
        "water_bucket" => Some("water"),
        _ if mob_bucket => Some("water"),
        _ => None,
    };
    if let Some(fluid) = fluid {
        let Some(emptied) = empty_bucket(shot, fluid, state) else {
            return shot.fallback();
        };
        let mut done = vec![emptied];
        if mob_bucket {
            done.push(Action::ReleaseMob {
                stack: shot.stack().copy_with_count(1),
                at: target,
            });
        }
        let bucket = ItemStack::from_name("minecraft:bucket").unwrap_or_else(ItemStack::empty);
        return shot.consume(bucket, done);
    }
    let hive_full = super::beehive::is_hive(block)
        && super::beehive::honey_level(state).is_some_and(|level| level >= 5);
    match name {
        "armor_stand" => Action::ArmorStand {
            stack: shot.take(),
            at: target,
            yaw: yaw_of(offset),
        },
        "chest" => Action::HorseChest { at: target, slot },
        "bucket" => match fill_bucket(state) {
            Some((filled, left)) => {
                let mut done = vec![Action::PlaceBlock {
                    pos: target,
                    state: left,
                }];
                if filled == "minecraft:powder_snow_bucket" {
                    done.push(Action::Event {
                        event: 2001,
                        at: target,
                        data: i32::from(state),
                    });
                }
                let filled = ItemStack::from_name(filled).unwrap_or_else(ItemStack::empty);
                shot.consume(filled, done)
            }
            None => shot.eject(),
        },
        "flint_and_steel" => {
            let lit = props.contains(&("lit", "false"))
                && !props.contains(&("waterlogged", "true"))
                && (ferrite_data::tags::contains("block", "campfires", block)
                    || block.ends_with("candle")
                    || block.ends_with("candle_cake"));
            let place = super::fire::placement_state(&SourceFire(source), target).or_else(|| {
                lit.then(|| super::blocks::with_props(state, &[("lit", "true")]))
                    .flatten()
            });
            Action::Ignite {
                at: target,
                slot,
                place,
                tnt: block == "minecraft:tnt",
            }
        }
        // `BoneMealItem.growCrop`; a failure keeps the item.
        "bone_meal" => match super::special_items::fertilize(
            source,
            target,
            state,
            rng,
            plugins
                .filter(|plugins| plugins.hears("block_fertilize"))
                .map(|plugins| |changes: &mut Vec<_>| plugins.fertilizes(target, changes)),
        ) {
            Some(outcome) => {
                shot.take();
                Action::BoneMeal {
                    at: target,
                    changed: outcome.changes.iter().map(|(at, _)| *at).collect(),
                    tree: outcome.grow_tree,
                }
            }
            None => Action::Failed,
        },
        "tnt" => Action::Tnt { at: target, slot },
        // `WitherSkullBlock.canSpawnMob`: a skull is placed only where it completes the wither.
        "wither_skeleton_skull" => {
            let base =
                super::golem::can_spawn_wither(target, |x, y, z| state_at(source, [x, y, z]));
            if is_air(state)
                && !peaceful
                && target[1] >= source.dimension().min_y() + 2
                && base
                && let Some(skull) = skull_state(offset)
            {
                shot.take();
                Action::PlaceBlock {
                    pos: target,
                    state: skull,
                }
            } else {
                equip(shot, true)
            }
        }
        // `CarvedPumpkinBlock.canSpawnGolem`; the pumpkin always faces north.
        "carved_pumpkin" => match blocks::default_state("carved_pumpkin").filter(|&pumpkin| {
            is_air(state)
                && super::golem::can_spawn_with_pumpkin(target, pumpkin, |x, y, z| {
                    state_at(source, [x, y, z])
                })
        }) {
            Some(pumpkin) => {
                shot.take();
                Action::PlaceBlock {
                    pos: target,
                    state: pumpkin,
                }
            }
            None => equip(shot, true),
        },
        "glass_bottle" if hive_full => {
            let honey =
                ItemStack::from_name("minecraft:honey_bottle").unwrap_or_else(ItemStack::empty);
            shot.consume(
                honey,
                vec![Action::HarvestHive {
                    at: target,
                    state,
                    comb: false,
                }],
            )
        }
        "glass_bottle" if holds_water(state) => {
            let mut bottle =
                ItemStack::from_name("minecraft:potion").unwrap_or_else(ItemStack::empty);
            bottle.components.insert(
                ferrite_item::component_ids::POTION_CONTENTS,
                ferrite_item::Component::PotionContents(ferrite_item::PotionContents {
                    potion: Some("minecraft:water".into()),
                    ..Default::default()
                }),
            );
            shot.consume(bottle, Vec::new())
        }
        // `OptionalDispenseItemBehavior` that ejects the bottle but still clicks.
        "glass_bottle" => Action::Many(vec![shot.eject(), Action::Failed]),
        "glowstone" if block == "minecraft:respawn_anchor" => {
            let charges = props
                .iter()
                .find(|(key, _)| *key == "charges")
                .and_then(|(_, value)| value.parse::<u8>().ok())
                .unwrap_or(4);
            let next = (charges + 1).to_string();
            match super::blocks::with_props(state, &[("charges", next.as_str())]) {
                Some(charged) if charges < 4 => {
                    shot.take();
                    Action::Many(vec![
                        Action::PlaceBlock {
                            pos: target,
                            state: charged,
                        },
                        Action::Sound {
                            at: target,
                            sound: "minecraft:block.respawn_anchor.charge",
                        },
                    ])
                }
                _ => Action::Failed,
            }
        }
        "shears" if hive_full => {
            hurt_and_break_by(&mut shot.data.items[slot], 1);
            shot.save();
            Action::HarvestHive {
                at: target,
                state,
                comb: true,
            }
        }
        "shears" => Action::Shear { at: target, slot },
        "brush" => Action::Brush { at: target, slot },
        "honeycomb" => {
            let short = block.strip_prefix("minecraft:").unwrap_or(block);
            match blocks::state_id(&format!("waxed_{short}"), props) {
                Some(waxed) => {
                    shot.take();
                    Action::Many(vec![
                        Action::PlaceBlock {
                            pos: target,
                            state: waxed,
                        },
                        Action::Event {
                            event: 3003,
                            at: target,
                            data: 0,
                        },
                        Action::Sound {
                            at: target,
                            sound: "minecraft:item.honeycomb.wax_on",
                        },
                    ])
                }
                None => shot.eject(),
            }
        }
        "potion" => {
            let water = matches!(
                shot.stack()
                    .effective_component(ferrite_item::component_ids::POTION_CONTENTS),
                Some(ferrite_item::Component::PotionContents(contents))
                    if contents.potion.as_deref().is_some_and(|potion| {
                        potion.strip_prefix("minecraft:").unwrap_or(potion) == "water"
                    })
            );
            match blocks::default_state("mud") {
                Some(mud)
                    if water
                        && ferrite_data::tags::contains("block", "convertible_to_mud", block) =>
                {
                    let glass = ItemStack::from_name("minecraft:glass_bottle")
                        .unwrap_or_else(ItemStack::empty);
                    shot.consume(
                        glass,
                        vec![
                            Action::Splashes { at: pos },
                            Action::Sound {
                                at: pos,
                                sound: "minecraft:item.bottle.empty",
                            },
                            Action::PlaceBlock {
                                pos: target,
                                state: mud,
                            },
                        ],
                    )
                }
                _ => shot.fallback(),
            }
        }
        _ if ferrite_inventory::equipment_slot(shot.stack()) != "mainhand" => equip(shot, false),
        _ if ferrite_data::tags::contains(
            "item",
            "sulfur_cube_swallowable",
            &format!("minecraft:{name}"),
        ) =>
        {
            Action::Swallow { at: target, slot }
        }
        _ => shot.eject(),
    }
}

/// `SpawnEggItem.getType` of a plain spawn egg.
fn spawn_egg_mob(item: &str) -> Option<ferrite_entity::mob::MobKind> {
    let name = item.strip_prefix("minecraft:").unwrap_or(item);
    ferrite_entity::mob::MobKind::from_name(name.strip_suffix("_spawn_egg")?)
}

/// `ShulkerBoxDispenseBehavior`: the box is placed with its contents, facing the dispense
/// direction (up when the cell below the target is solid).
fn shulker_box(shot: &mut Shot<'_>, name: &str, state: u16) -> Option<Action> {
    let (source, target) = (shot.source, shot.target);
    let flags = ferrite_data::block_props::get(state);
    if !(flags.is_air || flags.replaceable) {
        return None;
    }
    let below_empty = state_at(source, [target[0], target[1] - 1, target[2]]).is_some_and(is_air);
    let facing = match shot.offset {
        _ if !below_empty => "up",
        [0, -1, 0] => "down",
        [0, 1, 0] => "up",
        [0, 0, -1] => "north",
        [0, 0, 1] => "south",
        [-1, 0, 0] => "west",
        _ => "east",
    };
    let placed = blocks::state_id(name, &[("facing", facing)])?;
    let stack = shot.take();
    Some(Action::PlaceShulker {
        pos: target,
        state: placed,
        stack,
    })
}

/// The item entity of an ejected stack (`DefaultDispenseItemBehavior.spawnItem`), for the region
/// to insert.
pub fn item_entity(action: &Action, rng: &mut Rng) -> Option<ferrite_entity::EntityRecord> {
    const SPREAD: f64 = 0.017_227_5 * 6.0;
    let Action::Drop { pos, facing, stack } = action else {
        return None;
    };
    let power = rng.next_f64() * 0.1 + 0.2;
    let velocity = Vec3::new(
        rng.triangle(f64::from(facing[0]) * power, SPREAD),
        rng.triangle(0.2, SPREAD),
        rng.triangle(f64::from(facing[2]) * power, SPREAD),
    );
    Some(ferrite_entity::item::new_item_stack(
        Vec3::new(pos[0], pos[1], pos[2]),
        velocity,
        stack,
        rng,
    ))
}

/// Ticks between the rising signal and the dispense (`level.scheduleTick(pos, this, 4)`).
const DELAY: u8 = 4;
/// `CrafterBlockEntity.setCraftingTicksRemaining(6)`, one of which goes by in the same tick.
const CRAFTING_TICKS: u8 = 5;

/// What one [`Dispensers::tick_in`] did.
#[derive(Debug, Default)]
pub struct Fired {
    /// `triggered` and `crafting` changes for the region to write.
    pub states: Vec<([i32; 3], u16)>,
    pub actions: Vec<([i32; 3], Action)>,
}

/// The droppers, dispensers and crafters a region watches.
#[derive(Debug, Default)]
pub struct Dispensers {
    /// Whether the block still waits for its first neighbor update: a block placed next to a
    /// signal does not notice it (`neighborChanged` never ran), except for a crafter.
    known: HashMap<[i32; 3], bool>,
    /// Ticks until a triggered block dispenses.
    due: HashMap<[i32; 3], u8>,
    /// Ticks until a crafter's `crafting` turns off.
    crafting: HashMap<[i32; 3], u8>,
}

impl Dispensers {
    fn observe(&mut self, source: &AnvilChunkSource, pos: [i32; 3], placed: bool) {
        let Some(name) = name_at(source, pos) else {
            return;
        };
        match kind(name) {
            Some(kind) if placed => {
                self.known.entry(pos).or_insert(kind != Kind::Crafter);
            }
            Some(_) => {
                self.known.insert(pos, false);
            }
            None => {
                if self.known.remove(&pos).is_some() {
                    self.due.remove(&pos);
                    self.crafting.remove(&pos);
                }
            }
        }
    }

    pub fn blocks_changed(&mut self, source: &AnvilChunkSource, positions: &[[i32; 3]]) {
        // A lever on the far side of a block, or beside the space above, is two steps away.
        // Large edits only look at direct neighbors.
        let reach = if positions.len() <= 64 { 2 } else { 1 };
        for &[x, y, z] in positions {
            self.observe(source, [x, y, z], true);
            for dx in -reach..=reach {
                for dy in -reach..=reach {
                    for dz in -reach..=reach {
                        let distance = i32::abs(dx) + i32::abs(dy) + i32::abs(dz);
                        if (1..=reach).contains(&distance) {
                            self.observe(source, [x + dx, y + dy, z + dz], false);
                        }
                    }
                }
            }
        }
    }

    /// Whether no dispensers/droppers are currently tracked in this region.
    pub fn is_empty(&self) -> bool {
        self.known.is_empty()
    }

    /// `DispenserBlock.neighborChanged` and `CrafterBlock.neighborChanged` for every watched block:
    /// what the signals do to them, without a tick going by. Returns the states to write.
    pub fn notice(
        &mut self,
        source: &AnvilChunkSource,
        redstone: &Redstone,
        world: &impl RedstoneWorld,
    ) -> Vec<([i32; 3], u16)> {
        let mut positions: Vec<[i32; 3]> = self.known.keys().copied().collect();
        positions.sort_unstable();
        positions
            .into_iter()
            .filter_map(|pos| {
                let state = state_at(source, pos)?;
                let kind = kind(blocks::state(state)?.0)?;
                let next = self.signal(source, redstone, world, pos, kind, state);
                (next != state).then_some((pos, next))
            })
            .collect()
    }

    fn signal(
        &mut self,
        source: &AnvilChunkSource,
        redstone: &Redstone,
        world: &impl RedstoneWorld,
        pos: [i32; 3],
        kind: Kind,
        state: u16,
    ) -> u16 {
        let powered = redstone.power_at(world, pos) > 0
            || (kind != Kind::Crafter
                && redstone.power_at(world, [pos[0], pos[1] + 1, pos[2]]) > 0);
        let triggered = property_at(source, pos, "triggered") == Some("true");
        let waiting = self.known.get_mut(&pos);
        if !powered {
            if let Some(waiting) = waiting {
                *waiting = false;
            }
            if triggered {
                if kind == Kind::Crafter {
                    set_crafter(source, pos, "triggered", 0);
                }
                return with(with(state, "triggered", false), "crafting", false);
            }
        } else if !triggered && !waiting.is_some_and(|waiting| *waiting) {
            self.due.entry(pos).or_insert(DELAY);
            if kind == Kind::Crafter {
                set_crafter(source, pos, "triggered", 1);
            }
            return with(state, "triggered", true);
        }
        state
    }

    /// The signals of this tick ([`Self::notice`]) for every watched
    /// block, after the dispenses that are due. A dispenser and a dropper also answer to the space
    /// above them. The scheduled dispense waits while its chunk is not block ticking.
    #[allow(clippy::too_many_arguments)]
    pub fn tick_in(
        &mut self,
        source: &AnvilChunkSource,
        entities: &ferrite_entity::EntityStore,
        redstone: &Redstone,
        world: &impl RedstoneWorld,
        ticking: &super::chunk_level::TickingChunks,
        peaceful: bool,
        rng: &mut Rng,
        plugins: Option<&super::plugin_blocks::BlockGuard>,
    ) -> Fired {
        let mut fired = Fired::default();
        let mut positions: Vec<[i32; 3]> = self.known.keys().copied().collect();
        positions.sort_unstable();
        for pos in positions {
            let Some((kind, state)) = state_at(source, pos)
                .and_then(|state| Some((kind(blocks::state(state)?.0)?, state)))
            else {
                self.known.remove(&pos);
                self.due.remove(&pos);
                self.crafting.remove(&pos);
                continue;
            };
            let ticks =
                ticking.block_ticking(ChunkPos(pos[0].div_euclid(16), pos[2].div_euclid(16)));
            let mut next = state;
            // Counted before the signal is read: a dispense comes four ticks after its signal.
            let mut fires = false;
            if ticks {
                if let Some(left) = self.due.get_mut(&pos) {
                    *left -= 1;
                    fires = *left == 0;
                }
                if let Some(left) = self.crafting.get_mut(&pos) {
                    *left -= 1;
                    let left = *left;
                    set_crafter(source, pos, "crafting_ticks_remaining", i32::from(left));
                    if left == 0 {
                        self.crafting.remove(&pos);
                        next = with(next, "crafting", false);
                    }
                }
            }
            if fires {
                self.due.remove(&pos);
                let action = dispense(source, entities, pos, kind, peaceful, rng, plugins);
                if matches!(action, Action::Crafted { .. }) {
                    self.crafting.insert(pos, CRAFTING_TICKS);
                    set_crafter(
                        source,
                        pos,
                        "crafting_ticks_remaining",
                        i32::from(CRAFTING_TICKS),
                    );
                    next = with(next, "crafting", true);
                }
                if action != Action::Nothing {
                    fired.actions.push((pos, action));
                }
            }
            let next = self.signal(source, redstone, world, pos, kind, next);
            if next != state {
                fired.states.push((pos, next));
            }
        }
        fired
    }

    pub fn split(&mut self, keep: impl Fn(i32, i32) -> bool) -> Self {
        fn part<T: Copy>(
            from: &mut HashMap<[i32; 3], T>,
            keep: &impl Fn(i32, i32) -> bool,
        ) -> HashMap<[i32; 3], T> {
            let moving: HashMap<_, _> = from
                .iter()
                .filter(|(pos, _)| keep(pos[0], pos[2]))
                .map(|(&pos, &value)| (pos, value))
                .collect();
            from.retain(|pos, _| !moving.contains_key(pos));
            moving
        }
        Self {
            known: part(&mut self.known, &keep),
            due: part(&mut self.due, &keep),
            crafting: part(&mut self.crafting, &keep),
        }
    }

    pub fn merge(&mut self, other: Self) {
        self.known.extend(other.known);
        self.due.extend(other.due);
        self.crafting.extend(other.crafting);
    }
}

/// `state` with one boolean property set, unchanged when it does not have it.
fn with(state: u16, key: &str, value: bool) -> u16 {
    super::blocks::with_props(state, &[(key, if value { "true" } else { "false" })])
        .unwrap_or(state)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: [i32; 3] = [7, 70, 7];
    const FRONT: [i32; 3] = [8, 70, 7];

    async fn loaded() -> std::sync::Arc<AnvilChunkSource> {
        let source = AnvilChunkSource::new_memory();
        while source.get(0, 0, 0).is_none() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        source
    }

    fn state(name: &str, facing: &str) -> u32 {
        u32::from(blocks::state_id(name, &[("facing", facing), ("triggered", "false")]).unwrap())
    }

    fn block(name: &str) -> u32 {
        u32::from(blocks::default_state(name).unwrap())
    }

    fn set(source: &AnvilChunkSource, [x, y, z]: [i32; 3], state: u32) {
        source.set_block(x, y, z, state).unwrap();
    }

    fn item(name: &str) -> ItemStack {
        ItemStack::from_name(name).unwrap()
    }

    fn put_stack(source: &AnvilChunkSource, pos: [i32; 3], kind: Kind, stack: ItemStack) {
        let mut items = vec![ItemStack::empty(); SIZE];
        items[0] = stack;
        store(
            source,
            pos,
            kind,
            &DispenserData {
                items,
                ..Default::default()
            },
        );
    }

    fn put(source: &AnvilChunkSource, name: &str) {
        put_stack(source, AT, Kind::Dispenser, item(name));
    }

    fn fire(source: &AnvilChunkSource, pos: [i32; 3], kind: Kind) -> Action {
        let entities = ferrite_entity::EntityStore::default();
        dispense(source, &entities, pos, kind, false, &mut Rng::new(7), None)
    }

    /// What a dispenser at [`AT`] facing [`FRONT`] does with one `name`.
    fn dispensed(source: &AnvilChunkSource, name: &str) -> Action {
        put(source, name);
        fire(source, AT, Kind::Dispenser)
    }

    /// A world with a dispenser at [`AT`] facing east.
    async fn world() -> std::sync::Arc<AnvilChunkSource> {
        let source = loaded().await;
        set(&source, AT, state("dispenser", "east"));
        source
    }

    fn first(source: &AnvilChunkSource) -> ItemStack {
        load(source, AT).items[0].clone()
    }

    fn places(action: &Action, at: [i32; 3], expected: u16) -> bool {
        match action {
            Action::PlaceBlock { pos, state } => *pos == at && *state == expected,
            Action::Many(list) => list.iter().any(|each| places(each, at, expected)),
            _ => false,
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn dropper_moves_an_item_into_the_container_below() {
        let source = loaded().await;
        let at = [4, 66, 4];
        set(&source, at, state("dropper", "down"));
        set(&source, [4, 65, 4], block("chest"));
        put_stack(&source, at, Kind::Dropper, item("stone"));
        assert_eq!(fire(&source, at, Kind::Dropper), Action::Nothing);
        assert!(load(&source, at).items.iter().all(|s| s.is_empty()));
        let target = block_container::load_slots(&source, [4, 65, 4], 27);
        assert_eq!(target[0].name(), Some("minecraft:stone"));
        // Empty droppers click (1001) and move nothing.
        let empty = fire(&source, at, Kind::Dropper);
        assert_eq!(empty, Action::Empty);
        assert_eq!(events(&empty, false, [0, -1, 0]), [(1001, 0)]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_dropper_feeds_the_composter_below_only_with_compost() {
        let source = loaded().await;
        let at = [4, 66, 4];
        set(&source, at, state("dropper", "down"));
        set(&source, [4, 65, 4], block("composter"));
        put_stack(&source, at, Kind::Dropper, item("cake"));
        assert!(matches!(
            fire(&source, at, Kind::Dropper),
            Action::Composted {
                at: [4, 65, 4],
                grew: true,
                ready: false,
                ..
            }
        ));
        assert!(load(&source, at).items[0].is_empty());
        put_stack(&source, at, Kind::Dropper, item("stone"));
        assert_eq!(fire(&source, at, Kind::Dropper), Action::Nothing);
        assert_eq!(load(&source, at).items[0].count, 1);
    }

    /// The dispense comes four ticks after the signal, and only near a player.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_dropper_fires_four_ticks_after_its_signal_near_a_player() {
        let source = loaded().await;
        let at = [4, 66, 4];
        set(&source, at, state("dropper", "down"));
        set(&source, [4, 65, 4], block("chest"));
        put_stack(&source, at, Kind::Dropper, item("stone"));
        let mut dispensers = Dispensers::default();
        dispensers.blocks_changed(&source, &[at]);
        let redstone = Redstone::default();
        let held = HashMap::from([(ferrite_region::ChunkPos(0, 0), 1)]);
        let tracking = Default::default();
        let entities = ferrite_entity::EntityStore::default();
        let far = super::super::chunk_level::TickingChunks::around(&held, &[(40, 40)]);
        let near = super::super::chunk_level::TickingChunks::around(&held, &[(0, 0)]);
        let mut rng = Rng::new(3);
        let mut tick = |dispensers: &mut Dispensers, ticking| {
            let world = super::super::fluid::RegionFluidWorld::new(&source, &held, &tracking);
            let fired = dispensers.tick_in(
                &source, &entities, &redstone, &world, ticking, false, &mut rng, None,
            );
            for (pos, state) in fired.states {
                set(&source, pos, u32::from(state));
            }
            assert!(fired.actions.is_empty(), "moved into the chest");
            let chest = block_container::load_slots(&source, [4, 65, 4], 27);
            chest[0].count
        };
        assert_eq!(tick(&mut dispensers, &near), 0, "no signal yet");
        set(&source, [5, 66, 4], block("redstone_block"));
        dispensers.blocks_changed(&source, &[[5, 66, 4]]);
        for _ in 0..10 {
            assert_eq!(tick(&mut dispensers, &far), 0, "a frozen dropper waits");
        }
        assert_eq!(property_at(&source, at, "triggered"), Some("true"));
        let fired: Vec<_> = (0..8).map(|_| tick(&mut dispensers, &near)).collect();
        assert_eq!(fired, [0, 0, 0, 1, 1, 1, 1, 1]);
        set(&source, [5, 66, 4], 0);
        dispensers.blocks_changed(&source, &[[5, 66, 4]]);
        tick(&mut dispensers, &near);
        assert_eq!(property_at(&source, at, "triggered"), Some("false"));
    }

    #[test]
    fn every_filled_slot_can_be_chosen() {
        let mut items = vec![ItemStack::empty(); SIZE];
        for slot in [1, 4, 8] {
            items[slot] = item("stone");
        }
        let mut rng = Rng::new(11);
        let mut counts = [0; SIZE];
        for _ in 0..3000 {
            counts[random_slot(&items, &mut rng).unwrap()] += 1;
        }
        for (slot, count) in counts.into_iter().enumerate() {
            if [1, 4, 8].contains(&slot) {
                assert!((800..1200).contains(&count), "slot {slot}: {count}");
            } else {
                assert_eq!(count, 0, "slot {slot}");
            }
        }
        assert_eq!(random_slot(&[ItemStack::empty()], &mut rng), None);
    }

    #[test]
    fn shoot_velocity_is_unit_direction_plus_bounded_noise_scaled_by_power() {
        let mut rng = Rng::default();
        let bound = 0.017_227_5 * 6.0;
        for _ in 0..200 {
            let v = shoot_velocity([2.0, 0.0, 0.0], 1.1, 6.0, &mut rng);
            assert!((v[0] / 1.1 - 1.0).abs() <= bound);
            assert!((v[1] / 1.1).abs() <= bound);
            assert!((v[2] / 1.1).abs() <= bound);
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn projectiles_keep_their_item_and_play_their_own_sound() {
        let source = world().await;
        for (name, sound) in [
            ("arrow", 1002),
            ("tipped_arrow", 1002),
            ("spectral_arrow", 1002),
            ("blue_egg", 1002),
            ("snowball", 1002),
            ("experience_bottle", 1002),
            ("lingering_potion", 1002),
            ("firework_rocket", 1004),
            ("fire_charge", 1018),
            ("wind_charge", 1051),
        ] {
            let action = dispensed(&source, name);
            let Action::Projectile {
                stack, direction, ..
            } = &action
            else {
                panic!("{name}: {action:?}");
            };
            assert_eq!(stack.name(), Some(format!("minecraft:{name}").as_str()));
            assert_eq!(*direction, [1.0, 0.0, 0.0]);
            assert_eq!(events(&action, true, [1, 0, 0]), [(sound, 0), (2000, 5)]);
            assert!(first(&source).is_empty());
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn buckets_place_and_pick_up_fluids_and_the_empty_one_remains() {
        let source = world().await;
        let water = blocks::default_state("water").unwrap();
        let action = dispensed(&source, "water_bucket");
        assert!(places(&action, FRONT, water), "{action:?}");
        assert_eq!(first(&source).name(), Some("minecraft:bucket"));

        // A source of water goes into an empty bucket.
        set(&source, FRONT, u32::from(water));
        let action = fire(&source, AT, Kind::Dispenser);
        assert!(places(&action, FRONT, 0), "{action:?}");
        assert_eq!(first(&source).name(), Some("minecraft:water_bucket"));

        // A slab takes the water, and gives it back.
        let slab = blocks::default_state("stone_slab").unwrap();
        let wet = super::super::blocks::with_props(slab, &[("waterlogged", "true")]).unwrap();
        set(&source, FRONT, u32::from(slab));
        assert!(places(&fire(&source, AT, Kind::Dispenser), FRONT, wet));
        set(&source, FRONT, u32::from(wet));
        assert!(places(&fire(&source, AT, Kind::Dispenser), FRONT, slab));
        // Grass is washed away; stone is not, and the full bucket pops out.
        set(&source, FRONT, block("short_grass"));
        let action = fire(&source, AT, Kind::Dispenser);
        assert!(
            matches!(&action, Action::Many(list) if matches!(&list[0], Action::Many(list)
                if matches!(list[0], Action::ReplaceBlock { pos: FRONT, .. }))),
            "{action:?}"
        );
        set(&source, FRONT, block("stone"));
        let action = dispensed(&source, "lava_bucket");
        assert!(
            matches!(&action, Action::Fallback(inner) if matches!(&**inner, Action::Drop { .. })),
            "{action:?}"
        );
        assert_eq!(
            events(&action, true, [1, 0, 0]),
            [(1000, 0), (2000, 5), (1000, 0), (2000, 5)]
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_fish_bucket_leaves_its_water_and_its_fish() {
        let source = world().await;
        let action = dispensed(&source, "cod_bucket");
        assert!(places(
            &action,
            FRONT,
            blocks::default_state("water").unwrap()
        ));
        assert!(
            matches!(&action, Action::Many(list) if list.iter().any(|each|
                matches!(each, Action::ReleaseMob { stack, at: FRONT }
                    if stack.name() == Some("minecraft:cod_bucket")))),
            "{action:?}"
        );
        assert_eq!(first(&source).name(), Some("minecraft:bucket"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn tnt_and_flint_leave_their_use_to_the_region() {
        let source = world().await;
        assert_eq!(
            dispensed(&source, "tnt"),
            Action::Tnt { at: FRONT, slot: 0 }
        );
        assert_eq!(first(&source).count, 1, "kept while `tnt_explodes` is off");

        let nothing = |tnt| Action::Ignite {
            at: FRONT,
            slot: 0,
            place: None,
            tnt,
        };
        set(&source, FRONT, block("stone"));
        assert_eq!(dispensed(&source, "flint_and_steel"), nothing(false));
        set(&source, FRONT, block("tnt"));
        assert_eq!(dispensed(&source, "flint_and_steel"), nothing(true));
        let candle = |lit| blocks::state_id("candle_cake", &[("lit", lit)]).unwrap();
        set(&source, FRONT, u32::from(candle("false")));
        assert_eq!(
            dispensed(&source, "flint_and_steel"),
            Action::Ignite {
                at: FRONT,
                slot: 0,
                place: Some(candle("true")),
                tnt: false,
            }
        );
        // The failure click still smokes; an empty dispenser only clicks.
        assert_eq!(
            events(&nothing(false), false, [1, 0, 0]),
            [(1001, 0), (2000, 5)]
        );
        put_stack(&source, AT, Kind::Dispenser, ItemStack::empty());
        assert_eq!(fire(&source, AT, Kind::Dispenser), Action::Empty);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn boats_minecarts_spawn_eggs_and_honeycomb_use_their_dispense_behaviours() {
        let source = world().await;
        // A boat needs water (or air above water) in front: air over land ejects it instead.
        assert!(matches!(
            dispensed(&source, "oak_boat"),
            Action::Fallback(_)
        ));
        set(&source, FRONT, block("water"));
        let action = dispensed(&source, "oak_boat");
        assert!(
            matches!(&action, Action::Vehicle { name, pos, yaw, .. }
                if name == "oak_boat" && *pos == [8.75, 71.5, 7.5] && *yaw == 270.0),
            "{action:?}"
        );

        // A minecart goes on the rail in front.
        set(&source, FRONT, block("rail"));
        let action = dispensed(&source, "minecart");
        assert!(
            matches!(&action, Action::Vehicle { name, pos, .. }
                if name == "minecart" && *pos == [8.625, 70.1, 7.5]),
            "{action:?}"
        );

        assert!(matches!(
            dispensed(&source, "cow_spawn_egg"),
            Action::SpawnMob {
                at: FRONT,
                settle: true,
                ..
            }
        ));

        // Honeycomb waxes copper and plays event 3003.
        set(&source, FRONT, block("copper_block"));
        let action = dispensed(&source, "honeycomb");
        let waxed = blocks::state_id("waxed_copper_block", &[]).unwrap();
        assert!(places(&action, FRONT, waxed));
        assert!(matches!(&action, Action::Many(list)
            if list.iter().any(|a| matches!(a, Action::Event { event: 3003, .. }))));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn peaceful_keeps_monster_eggs_inside() {
        let source = world().await;
        put(&source, "zombie_spawn_egg");
        let entities = ferrite_entity::EntityStore::default();
        let action = dispense(
            &source,
            &entities,
            AT,
            Kind::Dispenser,
            true,
            &mut Rng::new(1),
            None,
        );
        assert_eq!(action, Action::Many(Vec::new()));
        assert_eq!(first(&source).count, 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn wearables_wait_for_the_region_to_find_a_wearer() {
        let source = world().await;
        for (name, optional) in [
            ("iron_helmet", false),
            ("wither_skeleton_skull", true),
            ("carved_pumpkin", true),
        ] {
            assert_eq!(
                dispensed(&source, name),
                Action::Equip {
                    at: FRONT,
                    slot: 0,
                    worn: ferrite_entity::EquipmentSlot::Head,
                    optional,
                },
                "{name}"
            );
            assert_eq!(first(&source).count, 1);
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn bottles_take_water_and_honey_and_turn_dirt_to_mud() {
        let source = world().await;
        // Nothing to fill: the bottle pops out, with the failure click.
        let action = dispensed(&source, "glass_bottle");
        assert!(
            matches!(&action, Action::Many(list) if matches!(list[0], Action::Drop { .. })
            && list[1] == Action::Failed)
        );
        set(&source, FRONT, block("water"));
        dispensed(&source, "glass_bottle");
        let water = first(&source);
        assert_eq!(water.name(), Some("minecraft:potion"));

        let mud = blocks::default_state("mud").unwrap();
        set(&source, FRONT, block("dirt"));
        assert!(places(&fire(&source, AT, Kind::Dispenser), FRONT, mud));
        assert_eq!(first(&source).name(), Some("minecraft:glass_bottle"));

        let hive = blocks::state_id("beehive", &[("honey_level", "5")]).unwrap();
        set(&source, FRONT, u32::from(hive));
        assert_eq!(
            fire(&source, AT, Kind::Dispenser),
            Action::Many(vec![Action::HarvestHive {
                at: FRONT,
                state: hive,
                comb: false,
            }])
        );
        assert_eq!(first(&source).name(), Some("minecraft:honey_bottle"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_wither_skull_is_dispensed_only_where_it_would_summon_the_wither() {
        let source = world().await;
        let soul_sand = block("soul_sand");
        // The T of soul sand under the skull cell, with air under both arms.
        for at in [[7, 69, 7], [8, 69, 7], [9, 69, 7], [8, 68, 7]] {
            set(&source, at, soul_sand);
        }
        let expected = blocks::state_id("wither_skeleton_skull", &[("rotation", "12")]).unwrap();
        assert_eq!(
            dispensed(&source, "wither_skeleton_skull"),
            Action::PlaceBlock {
                pos: FRONT,
                state: expected
            }
        );
        // `canSpawnMob` refuses in Peaceful, so the skull is worn rather than placed.
        put(&source, "wither_skeleton_skull");
        let entities = ferrite_entity::EntityStore::default();
        assert!(matches!(
            dispense(
                &source,
                &entities,
                AT,
                Kind::Dispenser,
                true,
                &mut Rng::new(1),
                None
            ),
            Action::Equip { .. }
        ));
        // An incomplete pattern is refused the same way.
        set(&source, [8, 68, 7], 0);
        assert!(matches!(
            dispensed(&source, "wither_skeleton_skull"),
            Action::Equip { .. }
        ));
        // The skull cell itself has to be air.
        set(&source, [8, 68, 7], soul_sand);
        set(&source, FRONT, block("stone"));
        assert!(matches!(
            dispensed(&source, "wither_skeleton_skull"),
            Action::Equip { .. }
        ));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_shulker_box_is_placed_with_its_contents() {
        let source = world().await;
        let mut shulker = item("purple_shulker_box");
        shulker.components.insert(
            ferrite_item::component_ids::CONTAINER,
            ferrite_item::Component::Container(vec![item("stone").copy_with_count(5)]),
        );
        put_stack(&source, AT, Kind::Dispenser, shulker);
        let action = fire(&source, AT, Kind::Dispenser);
        assert!(
            matches!(&action, Action::PlaceShulker { pos: FRONT, .. }),
            "{action:?}"
        );
        let Action::PlaceShulker { state, stack, .. } = action else {
            return;
        };
        // The region puts it down, so that everyone near sees it.
        set(&source, FRONT, u32::from(state));
        assert!(super::super::shulker::apply_item(&source, FRONT, &stack).is_empty());
        let placed = block_container::load_slots(&source, FRONT, 27);
        assert_eq!(placed[0].count, 5);
        assert_eq!(placed[0].name(), Some("minecraft:stone"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn shears_harvest_a_full_beehive_and_otherwise_leave_the_shearing_to_the_region() {
        let source = world().await;
        assert_eq!(
            dispensed(&source, "shears"),
            Action::Shear { at: FRONT, slot: 0 }
        );
        assert_eq!(first(&source).damage(), 0, "kept until it shears");
        let hive = blocks::state_id("beehive", &[("honey_level", "5")]).unwrap();
        set(&source, FRONT, u32::from(hive));
        assert_eq!(
            fire(&source, AT, Kind::Dispenser),
            Action::HarvestHive {
                at: FRONT,
                state: hive,
                comb: true
            }
        );
        assert_eq!(first(&source).damage(), 1);
        wear_slot(&source, AT, 0, 16);
        assert_eq!(first(&source).damage(), 17);
        assert_eq!(
            dispensed(&source, "brush"),
            Action::Brush { at: FRONT, slot: 0 }
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn items_pop_out_even_into_a_solid_block() {
        let source = world().await;
        set(&source, FRONT, block("stone"));
        let action = dispensed(&source, "stick");
        assert_eq!(
            action,
            Action::Drop {
                pos: [8.2, 70.34375, 7.5],
                facing: [1, 0, 0],
                stack: item("stick"),
            }
        );
        assert!(first(&source).is_empty());
        let record = item_entity(&action, &mut Rng::new(5)).unwrap();
        assert!(record.vel.x > 0.0);
        assert!(item_entity(&Action::Failed, &mut Rng::new(5)).is_none());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_crafter_uses_its_ingredients_and_drops_the_result() {
        let source = loaded().await;
        let at = [6, 65, 6];
        set(&source, at, block("crafter"));
        put_stack(&source, at, Kind::Crafter, item("oak_log"));
        let action = fire(&source, at, Kind::Crafter);
        let Action::Crafted { recipe, drops, .. } = &action else {
            panic!("expected planks, got {action:?}");
        };
        assert_eq!(recipe.as_deref(), Some("minecraft:oak_planks"));
        assert!(
            matches!(&drops[..], [Action::Drop { stack, .. }]
                if stack.name() == Some("minecraft:oak_planks") && stack.count == 4),
            "{drops:?}"
        );
        let offset = facing(&source, at).unwrap();
        assert_eq!(events(&action, true, offset), [(1049, 0), (2010, 2)]);
        assert!(load(&source, at).items[0].is_empty());
        let empty = fire(&source, at, Kind::Crafter);
        assert_eq!(empty, Action::CraftFailed);
        assert_eq!(events(&empty, false, offset), [(1050, 0)]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn crafter_disabled_slots_persist_and_are_skipped_by_auto_craft() {
        let source = loaded().await;
        let at = [8, 65, 8];
        set(&source, at, block("crafter"));
        let mut items = vec![ItemStack::empty(); SIZE];
        items[0] = item("oak_log");
        store(
            &source,
            at,
            Kind::Crafter,
            &DispenserData { items, disabled: 1 },
        );
        assert_eq!(load(&source, at).disabled, 1);
        assert_eq!(
            source
                .block_entity(8, 65, 8)
                .unwrap()
                .data
                .get("disabled_slots"),
            Some(&Tag::IntArray(vec![0]))
        );
        assert_eq!(
            fire(&source, at, Kind::Crafter),
            Action::CraftFailed,
            "a disabled input does not craft"
        );
        assert_eq!(load(&source, at).items[0].count, 1);
        let items = load(&source, at).items;
        store(
            &source,
            at,
            Kind::Crafter,
            &DispenserData { items, disabled: 0 },
        );
        assert!(matches!(
            fire(&source, at, Kind::Crafter),
            Action::Crafted { .. }
        ));
    }
}
