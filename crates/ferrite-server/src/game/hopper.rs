//! Hoppers (vanilla `HopperBlockEntity`).
//!
//! A hopper is a five-slot block entity that pulls one item per eight game ticks from the
//! container above it, pushes one item into the container it faces, and sucks item entities
//! lying on top of it into its own slots. A hopper that a
//! redstone signal disables (`enabled=false`) does nothing while it is powered.
//!
//! The items live in the block entity's `Items` list and the transfer cooldown in
//! `TransferCooldown`, exactly like vanilla, so the contents are saved with the chunk and
//! shared with every menu that views the hopper.

use super::fx::FxMap;
use ferrite_data::blocks;
use ferrite_entity::{EntityStore, Flags, Rng};
use ferrite_item::ItemStack;
use ferrite_math::AABB;
use ferrite_nbt::{Compound, Tag};
use ferrite_world::BlockEntity;

use super::anvil::{AnvilChunkSource, HopperMoves};
use super::block_container::{self, AddedOne};
use super::plugin_blocks::{BlockGuard, Holder};
use ferrite_region::ChunkPos;

/// Slots of one hopper.
pub const SIZE: usize = 5;
/// Vanilla `HopperBlockEntity.MOVE_ITEM_SPEED`: the transfer cooldown after a move.
pub const COOLDOWN: i32 = 8;

/// The block entity state of a hopper.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HopperData {
    pub items: Vec<ItemStack>,
    pub cooldown: i32,
}

/// Which side of a container an item enters, from the hopper's point of view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    Top,
    Side,
    Bottom,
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

/// Where a hopper in this state pushes, and whether it works: no redstone power locks it.
fn hopper_in(state: u32) -> Option<([i32; 3], bool)> {
    static STATES: std::sync::LazyLock<(u32, Vec<([i32; 3], bool)>)> =
        std::sync::LazyLock::new(|| {
            let mut first = 0;
            let mut states = Vec::new();
            for id in 0..blocks::STATE_COUNT as u16 {
                let Some(("minecraft:hopper", props)) = blocks::state(id) else {
                    continue;
                };
                if states.is_empty() {
                    first = u32::from(id);
                }
                let value = |key| props.iter().find(|(name, _)| *name == key).map(|(_, v)| *v);
                let offset = value("facing")
                    .and_then(offset_of)
                    .expect("a hopper faces a side");
                states.push((offset, value("enabled") != Some("false")));
            }
            (first, states)
        });
    let (first, states) = &*STATES;
    states.get(state.checked_sub(*first)? as usize).copied()
}

fn offset_of(facing: &str) -> Option<[i32; 3]> {
    Some(match facing {
        "down" => [0, -1, 0],
        "north" => [0, 0, -1],
        "south" => [0, 0, 1],
        "west" => [-1, 0, 0],
        "east" => [1, 0, 0],
        _ => return None,
    })
}

/// The block a hopper pushes towards (vanilla `direction`), as an offset.
pub fn facing(source: &AnvilChunkSource, [x, y, z]: [i32; 3]) -> Option<[i32; 3]> {
    if let Some((offset, _)) = hopper_in(source.block(x, y, z)?) {
        return Some(offset);
    }
    property_at(source, [x, y, z], "facing").and_then(offset_of)
}

fn number(entity: Option<&BlockEntity>, key: &str) -> i32 {
    match entity.and_then(|entity| block_container::field(&entity.data, key)) {
        Some(Tag::Short(value)) => i32::from(*value),
        Some(Tag::Int(value)) => *value,
        _ => 0,
    }
}

/// A hopper's items and cooldown from its block entity.
pub fn load(source: &AnvilChunkSource, [x, y, z]: [i32; 3]) -> HopperData {
    source
        .with_block_entity(x, y, z, |entity| HopperData {
            items: block_container::load_first_items(entity, SIZE),
            cooldown: number(entity, "TransferCooldown"),
        })
        .unwrap_or_else(|| HopperData {
            items: vec![ItemStack::empty(); SIZE],
            cooldown: 0,
        })
}

/// Writes a hopper's items and cooldown back, keeping unrelated NBT.
pub fn store(source: &AnvilChunkSource, [x, y, z]: [i32; 3], data: &HopperData) {
    block_container::store_slots(source, [x, y, z], "minecraft:hopper", &data.items);
    store_cooldown(source, [x, y, z], data.cooldown);
}

/// [`store`] after the tick of a hopper that held `was`: only the slots that changed are written.
fn store_moved(
    source: &AnvilChunkSource,
    pos @ [x, y, z]: [i32; 3],
    was: &[ItemStack],
    data: &HopperData,
) {
    let stored = source.edit_block_entity(x, y, z, |entity| {
        let stored = entity.as_mut().is_some_and(|entity| {
            block_container::store_changed(&mut entity.data, |slot| &was[slot], &data.items) && {
                set_cooldown(&mut entity.data, data.cooldown);
                true
            }
        });
        (stored, stored)
    });
    if !matches!(stored, Ok(true)) {
        store(source, pos, data);
    }
}

fn set_cooldown(data: &mut Compound, cooldown: i32) {
    match data.iter_mut().find(|(key, _)| *key == "TransferCooldown") {
        Some((_, stored)) => *stored = Tag::Int(cooldown),
        None => drop(data.insert("TransferCooldown".into(), Tag::Int(cooldown))),
    }
}

/// Updates only `TransferCooldown` on the hopper block entity without re-encoding `Items`.
fn store_cooldown(source: &AnvilChunkSource, [x, y, z]: [i32; 3], cooldown: i32) {
    static HOPPER_TYPE_ID: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    let Some(type_id) = *HOPPER_TYPE_ID.get_or_init(|| {
        ferrite_data::registries::id("minecraft:block_entity_type", "minecraft:hopper")
            .and_then(|id| u32::try_from(id).ok())
    }) else {
        return;
    };
    let result = source.edit_block_entity(x, y, z, |entity| {
        if entity.is_none() && cooldown == 0 {
            return (false, ());
        }
        let entity = entity.get_or_insert_with(|| {
            let mut nbt = Compound::new();
            nbt.insert("id".into(), Tag::String("minecraft:hopper".into()));
            nbt.insert("x".into(), Tag::Int(x));
            nbt.insert("y".into(), Tag::Int(y));
            nbt.insert("z".into(), Tag::Int(z));
            BlockEntity { type_id, data: nbt }
        });
        if number(Some(entity), "TransferCooldown") == cooldown {
            return (false, ());
        }
        set_cooldown(&mut entity.data, cooldown);
        (true, ())
    });
    if let Err(error) = result {
        tracing::warn!(x, y, z, %error, "could not store hopper state");
    }
}

/// Zero-allocation slot list for hopper extraction and insertion checks.
#[derive(Clone, Copy)]
enum SlotRange {
    Slice(&'static [usize]),
    Range(usize),
    Masked { size: usize, disabled: u16 },
}

impl SlotRange {
    #[inline]
    fn iter(self) -> impl Iterator<Item = usize> {
        let (slice, limit, disabled) = match self {
            Self::Slice(s) => (Some(s), s.len(), 0u16),
            Self::Range(n) => (None, n, 0u16),
            Self::Masked { size, disabled } => (None, size, disabled),
        };
        (0..limit).filter_map(move |i| {
            let slot = match slice {
                Some(s) => s[i],
                None => i,
            };
            if disabled != 0 && slot < 16 && (disabled & (1u16 << slot)) != 0 {
                None
            } else {
                Some(slot)
            }
        })
    }

    #[inline]
    fn with_disabled_mask(self, disabled: u16) -> Self {
        match self {
            Self::Range(size) => Self::Masked { size, disabled },
            other => other,
        }
    }
}

/// The slots a hopper may pull from, given the face of the container it reaches.
fn extract_slots(name: &str, size: usize) -> SlotRange {
    match name.strip_prefix("minecraft:").unwrap_or(name) {
        // Vanilla `AbstractFurnaceBlockEntity.SLOTS_FOR_DOWN`.
        "furnace" | "blast_furnace" | "smoker" => SlotRange::Slice(&[2, 1]),
        // Vanilla `BrewingStandBlockEntity.SLOTS_FOR_DOWN`.
        "brewing_stand" => SlotRange::Slice(&[0, 1, 2, 3]),
        _ => SlotRange::Range(size),
    }
}

/// `WorldlyContainer.canTakeItemThroughFace(DOWN)`: only an emptied bucket leaves a furnace's
/// fuel slot, and only an emptied bottle a brewing stand's ingredient slot.
fn may_take(name: &str, slot: usize, stack: &ItemStack) -> bool {
    match (name.strip_prefix("minecraft:").unwrap_or(name), slot) {
        ("furnace" | "blast_furnace" | "smoker", 1) => matches!(
            stack.name(),
            Some("minecraft:bucket" | "minecraft:water_bucket")
        ),
        ("brewing_stand", 3) => stack.name() == Some("minecraft:glass_bottle"),
        _ => true,
    }
}

/// `Container.canPlaceItem` of the containers that are picky about their slots.
pub(super) fn may_place(name: &str, slot: usize, stack: &ItemStack, current: &ItemStack) -> bool {
    let short = name.strip_prefix("minecraft:").unwrap_or(name);
    match (short, slot) {
        ("furnace" | "blast_furnace" | "smoker", 1) => {
            super::furnace::kind(name)
                .is_some_and(|kind| super::container::crafter().furnace_burn_time(kind, stack) > 0)
                || (stack.name() == Some("minecraft:bucket")
                    && current.name() != Some("minecraft:bucket"))
        }
        ("furnace" | "blast_furnace" | "smoker", 2) => false,
        ("brewing_stand", 0..=2) => {
            current.is_empty()
                && matches!(
                    stack.name(),
                    Some(
                        "minecraft:potion"
                            | "minecraft:splash_potion"
                            | "minecraft:lingering_potion"
                            | "minecraft:glass_bottle"
                    )
                )
        }
        ("brewing_stand", 3) => super::container::crafter().is_brewing_ingredient(stack),
        ("brewing_stand", 4) => stack.name() == Some("minecraft:blaze_powder"),
        _ => true,
    }
}

/// The slots a hopper may insert into, given the face of the container it enters.
fn insert_slots(name: &str, face: Face, size: usize) -> SlotRange {
    match name.strip_prefix("minecraft:").unwrap_or(name) {
        "furnace" | "blast_furnace" | "smoker" => match face {
            Face::Top => SlotRange::Slice(&[0]),
            Face::Side => SlotRange::Slice(&[1]),
            Face::Bottom => SlotRange::Slice(&[]),
        },
        "brewing_stand" => match face {
            Face::Top => SlotRange::Slice(&[3]),
            Face::Side => SlotRange::Slice(&[0, 1, 2, 4]),
            Face::Bottom => SlotRange::Slice(&[]),
        },
        _ => SlotRange::Range(size),
    }
}

fn same_stack(a: &ItemStack, b: &ItemStack) -> bool {
    a.item == b.item && a.is_same_item_same_components(b)
}

/// Vanilla `HopperBlockEntity.addItem`: every slot in turn takes what it can. Returns the part of
/// `stack` that did not fit.
pub fn insert(items: &mut [ItemStack], stack: ItemStack) -> Option<ItemStack> {
    let size = items.len();
    insert_into_slots(items, SlotRange::Range(size), "", stack)
}

/// [`insert`] restricted to the slots a container opens on one face.
fn insert_into_slots(
    items: &mut [ItemStack],
    allowed: SlotRange,
    name: &str,
    mut stack: ItemStack,
) -> Option<ItemStack> {
    for slot in allowed.iter() {
        if stack.is_empty() {
            break;
        }
        let Some(existing) = items.get_mut(slot) else {
            continue;
        };
        if !may_place(name, slot, &stack, existing) {
            continue;
        }
        if existing.is_empty() {
            let moved = stack.count.min(stack.max_stack_size());
            *existing = stack.copy_with_count(moved);
            stack.count -= moved;
        } else if same_stack(existing, &stack) {
            let moved = (existing.max_stack_size() - existing.count).clamp(0, stack.count);
            existing.count += moved;
            stack.count -= moved;
        }
    }
    (!stack.is_empty()).then_some(stack)
}

/// [`insert_into_slots`] for one item: the slot that took it and what was in there before.
fn insert_one(
    items: &mut [ItemStack],
    allowed: SlotRange,
    name: &str,
    one: &ItemStack,
) -> Option<(usize, ItemStack)> {
    allowed.iter().find_map(|slot| {
        let existing = items.get_mut(slot)?;
        if !may_place(name, slot, one, existing) {
            return None;
        }
        let after = if existing.is_empty() {
            one.clone()
        } else if existing.count < existing.max_stack_size() && same_stack(existing, one) {
            existing.copy_with_count(existing.count + 1)
        } else {
            return None;
        };
        Some((slot, std::mem::replace(existing, after)))
    })
}

/// The block entities behind the inventory at `pos`: both halves of a double chest.
fn parts(source: &AnvilChunkSource, pos: [i32; 3], name: &str) -> Vec<[i32; 3]> {
    if !name.ends_with("chest") {
        return vec![pos];
    }
    block_container::at(source, pos).map_or_else(|| vec![pos], |opened| opened.parts)
}

/// Asks plugins before an item goes from one container into another.
///
/// A listener may change both containers, so a move only happens when they still hold what they
/// held before the question.
pub struct Mover<'a> {
    plugins: Option<&'a BlockGuard>,
    /// The block that moves the items, or the one a hopper cart is in.
    at: [i32; 3],
    /// The container that moves the items, unless its items are not the stored ones.
    own: Option<Holder>,
    /// Plugins kept an item from moving.
    refused: bool,
    /// Whether the last item that [`push`] moved is alone in its container; `None` when plugins
    /// were asked.
    alone: Option<bool>,
}

impl<'a> Mover<'a> {
    pub(super) fn new(plugins: Option<&'a BlockGuard>, at: [i32; 3], own: Option<Holder>) -> Self {
        let plugins = plugins.filter(|all| all.hears("item_moves") || all.hears("item_sucked"));
        Self {
            plugins,
            at,
            own,
            refused: false,
            alone: None,
        }
    }

    fn moves(&self) -> bool {
        self.plugins.is_some_and(|all| all.hears("item_moves"))
    }

    /// Whether `items` are still those of the container that moves them. If not, they become
    /// what a plugin put there.
    fn kept(&self, source: Option<&AnvilChunkSource>, items: &mut [ItemStack]) -> bool {
        let mut stored = match (self.own, source) {
            (Some(Holder::Block(pos)), Some(source)) => {
                block_container::load_slots(source, pos, items.len())
            }
            (Some(Holder::Entity(id)), _) => super::entity_chest::load(id, items.len()),
            _ => return true,
        };
        if stored == items {
            return true;
        }
        stored.resize(items.len(), ItemStack::empty());
        items.clone_from_slice(&stored);
        false
    }

    /// What moves in place of `item`; `None` when plugins refuse it.
    fn asks(&mut self, from: Holder, to: Holder, item: &ItemStack) -> Option<ItemStack> {
        let own = self.own.unwrap_or(Holder::Block(self.at));
        let moves = self
            .plugins
            .and_then(|all| all.moves(self.at, from, to, item, from == own));
        self.refused = moves.is_none();
        moves
    }

    /// Ends a move that no longer fits what is in the containers.
    fn refuse(&mut self) -> bool {
        self.refused = true;
        true
    }

    /// One item out of the container entity `id` into `items`; whether the search is over.
    fn pull_out(
        &mut self,
        source: Option<&AnvilChunkSource>,
        (id, size): (uuid::Uuid, usize),
        items: &mut [ItemStack],
    ) -> bool {
        use super::entity_chest;
        if !self.moves() {
            return entity_chest::with(id, size, |from| move_one(from, items));
        }
        let before = entity_chest::load(id, size);
        let Some((slot, one)) = first_that_fits(&before, items) else {
            return false;
        };
        let own = self.own.unwrap_or(Holder::Block(self.at));
        let Some(one) = self.asks(Holder::Entity(id), own, &one) else {
            self.kept(source, items);
            return true;
        };
        if !self.kept(source, items) || !fits(items, &one) {
            return self.refuse();
        }
        let taken = entity_chest::with(id, size, |from| {
            let same = *from == *before;
            if same {
                shrink(&mut from[slot]);
            }
            same
        });
        if !taken {
            return self.refuse();
        }
        insert(items, one);
        true
    }

    /// One of `items` into the container entity `id`; whether the search is over.
    fn push_into(
        &mut self,
        source: &AnvilChunkSource,
        items: &mut [ItemStack],
        (id, size): (uuid::Uuid, usize),
    ) -> bool {
        use super::entity_chest;
        if !self.moves() {
            return entity_chest::with(id, size, |into| move_one(items, into));
        }
        let Some((slot, one)) = first_that_fits(items, &entity_chest::load(id, size)) else {
            return false;
        };
        let own = self.own.unwrap_or(Holder::Block(self.at));
        let Some(one) = self.asks(own, Holder::Entity(id), &one) else {
            self.kept(Some(source), items);
            return true;
        };
        if !self.kept(Some(source), items) {
            return self.refuse();
        }
        let given = entity_chest::with(id, size, |into| {
            let room = fits(into, &one);
            if room {
                insert(into, one);
            }
            room
        });
        if !given {
            return self.refuse();
        }
        shrink(&mut items[slot]);
        true
    }
}

/// Whether all of `stack` fits into `items`.
fn fits(items: &[ItemStack], stack: &ItemStack) -> bool {
    insert(&mut items.to_vec(), stack.clone()).is_none()
}

/// The slot of the first item in `from` that `into` has room for, and one of that item.
fn first_that_fits(from: &[ItemStack], into: &[ItemStack]) -> Option<(usize, ItemStack)> {
    from.iter()
        .enumerate()
        .filter(|(_, stack)| !stack.is_empty())
        .map(|(slot, stack)| (slot, stack.copy_with_count(1)))
        .find(|(_, one)| fits(into, one))
}

/// Takes one item off a stack.
fn shrink(stack: &mut ItemStack) {
    stack.count -= 1;
    if stack.count <= 0 {
        *stack = ItemStack::empty();
    }
}

/// Vanilla `HopperBlockEntity.tryTakeInItemFromSlot`: one item from the container above. Also
/// `true` when plugins refused the item, which ends the search.
pub fn pull(
    source: &AnvilChunkSource,
    [x, y, z]: [i32; 3],
    items: &mut [ItemStack],
    mover: &mut Mover<'_>,
) -> bool {
    let above = [x, y + 1, z];
    let Some(name) = name_at(source, above) else {
        return false;
    };
    let Some(size) = block_container::inventory_slots(name) else {
        return false;
    };
    let allowed = extract_slots(name, size);
    for part in parts(source, above, name) {
        // The first filled slot is nearly always the one that moves, and only it is decoded.
        let Some((first, stack)) =
            block_container::first_filled_slot(source, part, size, allowed.iter())
        else {
            continue;
        };
        if take_one(source, part, (name, size), first, stack, items, mover) {
            return true;
        }
        let stored = block_container::load_slots(source, part, size);
        for slot in allowed.iter().skip_while(|&slot| slot != first).skip(1) {
            if !stored[slot].is_empty()
                && take_one(
                    source,
                    part,
                    (name, size),
                    slot,
                    stored[slot].clone(),
                    items,
                    mover,
                )
            {
                return true;
            }
        }
    }
    false
}

fn take_one(
    source: &AnvilChunkSource,
    from: [i32; 3],
    (name, size): (&str, usize),
    slot: usize,
    mut stack: ItemStack,
    items: &mut [ItemStack],
    mover: &mut Mover<'_>,
) -> bool {
    if mover.moves() {
        let one = stack.copy_with_count(1);
        if !may_take(name, slot, &stack) || !fits(items, &one) {
            return false;
        }
        let own = mover.own.unwrap_or(Holder::Block(mover.at));
        let Some(one) = mover.asks(Holder::Block(from), own, &one) else {
            mover.kept(Some(source), items);
            return true;
        };
        if !mover.kept(Some(source), items)
            || block_container::load_slots(source, from, size)[slot] != stack
            || !fits(items, &one)
        {
            return mover.refuse();
        }
        insert(items, one);
        shrink(&mut stack);
        block_container::set_slot(source, from, slot, &stack);
        return true;
    }
    if !may_take(name, slot, &stack) || insert(items, stack.copy_with_count(1)).is_some() {
        return false;
    }
    stack.count -= 1;
    if stack.count <= 0 {
        stack = ItemStack::empty();
    }
    block_container::set_slot(source, from, slot, &stack);
    true
}

/// Vanilla `HopperBlockEntity.ejectItems`: one item into the facing container. Without a
/// container there the hopper keeps its items. Returns the block entity the item went into, or
/// would have gone into if plugins had not refused it.
pub fn push(
    source: &AnvilChunkSource,
    [x, y, z]: [i32; 3],
    items: &mut [ItemStack],
    mover: &mut Mover<'_>,
) -> Option<[i32; 3]> {
    let offset = facing(source, [x, y, z])?;
    if items.iter().all(ItemStack::is_empty) {
        return None;
    }
    push_towards(source, [x, y, z], offset, items, mover)
}

/// `HopperBlockEntity.addItem` for a dropper or crafter at `pos`: one item of the first stack goes
/// into the container in front. `None` without a container there (`getContainerAt`), else whether
/// the container took it.
pub fn give(
    source: &AnvilChunkSource,
    entities: &EntityStore,
    pos: [i32; 3],
    offset: [i32; 3],
    items: &mut [ItemStack],
    rng: &mut Rng,
    plugins: Option<&BlockGuard>,
) -> Option<bool> {
    let mut mover = Mover::new(plugins, pos, None);
    let target = std::array::from_fn(|axis| pos[axis] + offset[axis]);
    let name = name_at(source, target)?;
    if name == "minecraft:composter" {
        // `ComposterBlock.InputContainer` only opens to the top; what it does to the block is
        // the hopper's code path.
        return Some(false);
    }
    if block_container::inventory_slots(name).is_some() {
        let taken = push_towards(source, pos, offset, items, &mut mover).is_some();
        return Some(taken && !mover.refused);
    }
    let into = pick_entity_container(entities, centre(pos, offset), rng)?;
    Some(mover.push_into(source, items, into) && !mover.refused)
}

/// [`push`] towards `offset`.
fn push_towards(
    source: &AnvilChunkSource,
    [x, y, z]: [i32; 3],
    offset: [i32; 3],
    items: &mut [ItemStack],
    mover: &mut Mover<'_>,
) -> Option<[i32; 3]> {
    let target = [x + offset[0], y + offset[1], z + offset[2]];
    let name = name_at(source, target)?;
    let size = block_container::inventory_slots(name)?;
    let face = match offset {
        [0, -1, 0] => Face::Top,
        [0, 1, 0] => Face::Bottom,
        _ => Face::Side,
    };
    let mut allowed = insert_slots(name, face, size);
    // Vanilla `CrafterBlockEntity.canPlaceItem`: a disabled input refuses items, so a
    // hopper above or beside a crafter skips those slots.
    if name == "minecraft:crafter" {
        let disabled = super::dispenser::load(source, target).disabled;
        allowed = allowed.with_disabled_mask(disabled);
    }
    let parts = parts(source, target, name);
    // Slots that take anything, and nobody to ask: the item can go in where the others are stored.
    if let [part] = parts[..]
        && !mover.moves()
        && size <= 27
        && matches!(
            name.strip_prefix("minecraft:").unwrap_or(name),
            "hopper" | "chest" | "trapped_chest" | "barrel" | "dispenser" | "dropper"
        )
    {
        let mut unsure = false;
        for stack in items.iter_mut().filter(|stack| !stack.is_empty()) {
            match block_container::add_one(source, part, size, &stack.copy_with_count(1)) {
                AddedOne::Yes { alone } => {
                    shrink(stack);
                    mover.alone = Some(alone);
                    return Some(part);
                }
                AddedOne::No => {}
                AddedOne::Unsure => {
                    unsure = true;
                    break;
                }
            }
        }
        if !unsure {
            return None;
        }
    }
    let mut halves: Vec<_> = parts
        .into_iter()
        .map(|part| (part, block_container::load_slots(source, part, size)))
        .collect();
    for slot in 0..items.len() {
        let one = items[slot].copy_with_count(1);
        if items[slot].is_empty() || !block_container::accepts(name, &one) {
            continue;
        }
        for (part, stored) in &mut halves {
            if !mover.moves() {
                let Some(taken) = insert_one(stored, allowed, name, &one) else {
                    continue;
                };
                shrink(&mut items[slot]);
                let (index, was) = &taken;
                block_container::store_slot(source, *part, name, (*index, was), stored);
                mover.alone = Some(stored.iter().map(|stack| stack.count.max(0)).sum::<i32>() == 1);
                return Some(*part);
            }
            let before = stored.clone();
            if insert_into_slots(stored, allowed, name, one.clone()).is_some() {
                continue;
            }
            let own = mover.own.unwrap_or(Holder::Block(mover.at));
            let Some(sent) = mover.asks(own, Holder::Block(*part), &one) else {
                mover.kept(Some(source), items);
                return Some(*part);
            };
            let same = block_container::load_slots(source, *part, size) == before;
            if !mover.kept(Some(source), items) || !same {
                mover.refuse();
                return Some(*part);
            }
            if sent != one {
                *stored = before;
                if insert_into_slots(stored, allowed, name, sent).is_some() {
                    mover.refuse();
                    return Some(*part);
                }
            }
            shrink(&mut items[slot]);
            block_container::store_slots(source, *part, name, stored);
            return Some(*part);
        }
    }
    None
}

/// What a composter did for a hopper.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Composted {
    pub pos: [i32; 3],
    pub state: u16,
    /// The layer that filled it schedules the 20-tick ready step.
    pub ready: bool,
}

/// Vanilla `ComposterBlock.OutputContainer`: the bone meal of a finished composter above.
fn pull_composter(
    source: &AnvilChunkSource,
    [x, y, z]: [i32; 3],
    items: &mut [ItemStack],
) -> Option<Composted> {
    let pos = [x, y + 1, z];
    let state = u16::try_from(source.block(x, y + 1, z)?).ok()?;
    if super::composter::level_of(state)? < super::composter::READY
        || insert(items, ItemStack::from_name("minecraft:bone_meal")?).is_some()
    {
        return None;
    }
    let state = super::blocks::with_props(state, &[("level", "0")])?;
    Some(Composted {
        pos,
        state,
        ready: false,
    })
}

/// Vanilla `ComposterBlock.InputContainer`: a composter below takes one compostable item.
fn push_composter(
    source: &AnvilChunkSource,
    [x, y, z]: [i32; 3],
    items: &mut [ItemStack],
    rng: &mut Rng,
) -> Option<Composted> {
    if facing(source, [x, y, z])? != [0, -1, 0] {
        return None;
    }
    let pos = [x, y - 1, z];
    let state = u16::try_from(source.block(x, y - 1, z)?).ok()?;
    if super::composter::level_of(state)? >= super::composter::MAX_LEVEL {
        return None;
    }
    for item in items.iter_mut().filter(|item| !item.is_empty()) {
        if let Some(super::composter::ComposterUse::Filled { state, ready }) =
            super::composter::use_on(state, item, rng)
        {
            item.count -= 1;
            if item.count <= 0 {
                *item = ItemStack::empty();
            }
            return Some(Composted { pos, state, ready });
        }
    }
    None
}

/// The comparator strength of a hopper's contents (vanilla
/// `AbstractContainerMenu.getRedstoneSignalFromContainer`): how full the slots are, scaled to 15.
pub fn comparator_signal(items: &[ItemStack]) -> u8 {
    if items.is_empty() {
        return 0;
    }
    let filled: f32 = items
        .iter()
        .filter(|stack| !stack.is_empty())
        .map(|stack| stack.count as f32 / stack.max_stack_size().max(1) as f32)
        .sum();
    if filled <= 0.0 {
        return 0;
    }
    // `Mth.lerpDiscrete(average, 0, 15)`.
    1 + (filled / items.len() as f32 * 14.0)
        .floor()
        .clamp(0.0, 14.0) as u8
}

/// The pickup box over a hopper (vanilla `Hopper.SUCK_AABB`): from inside its bowl to the top of
/// the block above.
fn pickup_box([x, y, z]: [i32; 3]) -> AABB {
    let (x, y, z) = (f64::from(x), f64::from(y), f64::from(z));
    AABB::new(x, y + 0.6875, z, x + 1.0, y + 2.0, z + 1.0)
}

/// What the item entities over a hopper gave it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sucked {
    /// The hopper's items changed.
    pub changed: bool,
    /// A whole stack went in, which starts the transfer cooldown.
    pub finished: bool,
}

/// Vanilla `HopperBlockEntity.suckInItems` for item entities: the first stack that fits whole
/// ends the search; one that fits in part leaves the rest on the ground.
pub fn suck_up(
    source: Option<&AnvilChunkSource>,
    store: &mut EntityStore,
    pos: [i32; 3],
    items: &mut [ItemStack],
    mover: &Mover<'_>,
) -> Sucked {
    suck_from(source, store, pickup_box(pos), items, mover)
}

fn suck_from(
    source: Option<&AnvilChunkSource>,
    store: &mut EntityStore,
    area: AABB,
    items: &mut [ItemStack],
    mover: &Mover<'_>,
) -> Sucked {
    let plugins = mover.plugins.filter(|all| all.hears("item_sucked"));
    let mut result = Sucked::default();
    for key in store.query_vec(area) {
        if store
            .flags(key)
            .is_some_and(|flags| flags.has(Flags::REMOVED))
        {
            continue;
        }
        let Some(stack) = store
            .data(key)
            .filter(|data| data.item.is_some())
            .map(ferrite_entity::item::full_stack)
            .filter(|stack| !stack.is_empty())
        else {
            continue;
        };
        let count = stack.count;
        if let Some(plugins) = plugins {
            let left = insert(&mut items.to_vec(), stack.clone());
            if left.is_some_and(|left| left.count == count) {
                continue;
            }
            let own = mover.own.unwrap_or(Holder::Block(mover.at));
            let may = plugins.sucks(store, key, own);
            if !mover.kept(source, items) || !may {
                continue;
            }
        }
        let Some(left) = insert(items, stack) else {
            if let Some(flags) = store.flags_mut(key) {
                flags.set(Flags::REMOVED, true);
            }
            return Sucked {
                changed: true,
                finished: true,
            };
        };
        if left.count < count
            && let Some(data) = store.data_mut(key)
        {
            let mut rest = ferrite_entity::item::stack(data);
            rest.count = left.count;
            ferrite_entity::item::set_stack(data, rest);
            result.changed = true;
        }
    }
    result
}

/// Whether the block above keeps item entities from falling into the hopper.
fn covered(source: &AnvilChunkSource, [x, y, z]: [i32; 3]) -> bool {
    let Some(state) = source
        .block(x, y + 1, z)
        .and_then(|state| u16::try_from(state).ok())
    else {
        return false;
    };
    ferrite_data::block_props::get(state).full_collision
        && !blocks::state(state).is_some_and(|(name, _)| {
            ferrite_data::tags::contains("block", "does_not_block_hoppers", name)
        })
}

/// Whether any entity overlaps the pickup box above a hopper (the idle cache must not skip then).
fn entities_near(store: &EntityStore, pos: [i32; 3]) -> bool {
    !store.query_vec(pickup_box(pos)).is_empty()
}

/// Whether a minecart or boat stands where the hopper at `pos` pushes or pulls; the idle cache
/// only knows about blocks.
fn vehicles_near(source: &AnvilChunkSource, store: &EntityStore, pos: [i32; 3]) -> bool {
    store.has_vehicles()
        && [facing(source, pos), Some([0, 1, 0])]
            .into_iter()
            .flatten()
            .any(|offset| !entity_containers(store, centre(pos, offset)).is_empty())
}

/// The middle of the block `offset` away from `pos`.
fn centre(pos: [i32; 3], offset: [i32; 3]) -> [f64; 3] {
    std::array::from_fn(|axis| f64::from(pos[axis] + offset[axis]) + 0.5)
}

/// Vanilla `HopperBlockEntity.getEntityContainer`: the container entities whose box meets the
/// unit cube around `at`, with their slot count.
fn entity_containers(store: &EntityStore, at: [f64; 3]) -> Vec<(uuid::Uuid, usize)> {
    if !store.has_vehicles() {
        return Vec::new();
    }
    let around = AABB::new(
        at[0] - 0.5,
        at[1] - 0.5,
        at[2] - 0.5,
        at[0] + 0.5,
        at[1] + 0.5,
        at[2] + 0.5,
    );
    store
        .query_vec(around)
        .into_iter()
        .filter(|&key| {
            store
                .flags(key)
                .is_none_or(|flags| !flags.has(Flags::REMOVED))
        })
        .filter_map(|key| {
            let data = store.data(key)?;
            let name = ferrite_data::entity_props::get(data.kind).key;
            Some((data.uuid, super::entity_chest::slots(name)?))
        })
        .collect()
}

/// One of the containers at `at` (`random.nextInt(list.size())`).
fn pick_entity_container(
    store: &EntityStore,
    at: [f64; 3],
    rng: &mut Rng,
) -> Option<(uuid::Uuid, usize)> {
    let found = entity_containers(store, at);
    match found.len() {
        0 => None,
        1 => found.first().copied(),
        count => found.get(rng.next_int(count as i32) as usize).copied(),
    }
}

/// Moves one item out of `from` into `into` (`tryTakeInItemFromSlot` for a container without
/// faces).
fn move_one(from: &mut [ItemStack], into: &mut [ItemStack]) -> bool {
    for stack in from.iter_mut().filter(|stack| !stack.is_empty()) {
        if insert(into, stack.copy_with_count(1)).is_none() {
            shrink(stack);
            return true;
        }
    }
    false
}

/// `MinecartHopper.suckInItems`: one item from the container above the cart, or else the first
/// dropped stack that fits. The cart is not aligned to the grid, so a full block above it does
/// not stop it.
pub fn cart_suck(
    source: Option<&AnvilChunkSource>,
    store: &mut EntityStore,
    cart: ferrite_entity::EntityKey,
    rng: &mut Rng,
    plugins: Option<&BlockGuard>,
) {
    let (Some(data), Some(pos), Some(bbox)) = (store.data(cart), store.pos(cart), store.bbox(cart))
    else {
        return;
    };
    let id = data.uuid;
    // `getLevelY() + 1`, with `getLevelY` half a block above the cart.
    let above = [
        pos.x.floor() as i32,
        (pos.y + 1.5).floor() as i32,
        pos.z.floor() as i32,
    ];
    let mut items = super::entity_chest::load(id, SIZE);
    let mut mover = Mover::new(plugins, above, Some(Holder::Entity(id)));
    let block = source.filter(|source| {
        name_at(source, above).is_some_and(|name| block_container::inventory_slots(name).is_some())
    });
    let taken = if let Some(source) = block {
        let below = [above[0], above[1] - 1, above[2]];
        Some(pull(source, below, &mut items, &mut mover))
    } else {
        pick_entity_container(store, [pos.x, pos.y + 1.5, pos.z], rng)
            .filter(|(other, _)| *other != id)
            .map(|from| mover.pull_out(source, from, &mut items))
    };
    let changed = match taken {
        Some(moved) => moved,
        None => {
            // `Hopper.SUCK_AABB` moved to the cart, then the cart's own box widened by 0.25.
            let over = AABB::new(
                pos.x - 0.5,
                pos.y + 0.6875,
                pos.z - 0.5,
                pos.x + 0.5,
                pos.y + 2.0,
                pos.z + 0.5,
            );
            let sucked = suck_from(source, store, over, &mut items, &mover);
            let around = bbox.inflate(0.25, 0.0, 0.25);
            sucked.changed || suck_from(source, store, around, &mut items, &mover).changed
        }
    };
    if changed {
        super::entity_chest::with(id, SIZE, |slots| slots.clone_from_slice(&items));
    }
}

/// The in-memory transfer cooldown of a hopper.
///
/// The cooldown counts down here instead of rewriting the block entity (and with it the whole
/// chunk packet) eight times per move. `persisted` is the `TransferCooldown` value this hopper
/// last read from or wrote to the block entity: while the NBT still holds it nobody else touched
/// the block entity, so `cooldown` is authoritative; any other NBT value (the hopper was
/// replaced, edited by a command, or this is the first tick) is adopted instead. The block
/// entity is written when a move starts the cooldown and when it reaches zero.
#[derive(Clone, Copy, Debug)]
struct Known {
    cooldown: i32,
    persisted: i32,
}

impl Known {
    /// A hopper nothing is known about yet: its first tick reads the block entity.
    const UNSYNCED: Self = Self {
        cooldown: 0,
        persisted: i32::MIN,
    };

    /// The cooldown to use given the `TransferCooldown` currently stored.
    fn current(self, stored: i32) -> i32 {
        if self.persisted == stored {
            self.cooldown
        } else {
            stored
        }
    }
}

/// One hopper a region ticks.
#[derive(Clone, Copy, Debug)]
struct Kept {
    pos: [i32; 3],
    known: Known,
    /// Lithium-style idle cache: the combined write epoch of the hopper, the container above
    /// and the facing block when a scan found nothing to move. While it is unchanged (and no
    /// item entity is near) the slot scans are skipped.
    idle: Option<u64>,
    /// [`AnvilChunkSource::foreign_epoch`] when `known` was last compared with the block. While
    /// that stays, a cooldown counts down without a look at the block: what hoppers write is
    /// known here already.
    seen: Option<u64>,
}

/// The hoppers a region ticks, with their transfer cooldown.
#[derive(Debug, Default)]
pub struct Hoppers {
    /// In the order they tick, by position, unless `dirty`.
    kept: Vec<Kept>,
    places: FxMap<[i32; 3], usize>,
    dirty: bool,
}

/// The write epochs of the chunks a hopper reads: its own, the one above and the facing one.
fn scan_epoch(source: &AnvilChunkSource, pos: [i32; 3]) -> u64 {
    let target = facing(source, pos).map_or(pos, |o| [pos[0] + o[0], pos[1] + o[1], pos[2] + o[2]]);
    [pos, [pos[0], pos[1] + 1, pos[2]], target]
        .iter()
        .fold(0u64, |sum, p| {
            sum.wrapping_add(source.mutation_epoch(p[0].div_euclid(16), p[2].div_euclid(16)))
        })
}

impl Hoppers {
    fn add(&mut self, pos: [i32; 3]) {
        if let std::collections::hash_map::Entry::Vacant(place) = self.places.entry(pos) {
            place.insert(self.kept.len());
            self.kept.push(Kept {
                pos,
                known: Known::UNSYNCED,
                idle: None,
                seen: None,
            });
            self.dirty = true;
        }
    }

    fn remove(&mut self, pos: [i32; 3]) -> Option<Kept> {
        let at = self.places.remove(&pos)?;
        let gone = self.kept.swap_remove(at);
        if let Some(moved) = self.kept.get(at) {
            self.places.insert(moved.pos, at);
        }
        self.dirty = true;
        Some(gone)
    }

    /// Registers the hopper at a position if there is one, drops it otherwise.
    pub fn observe(&mut self, source: &AnvilChunkSource, pos: [i32; 3]) {
        match name_at(source, pos) {
            Some("minecraft:hopper") => self.add(pos),
            Some(_) => drop(self.remove(pos)),
            // An unloaded chunk tells us nothing; keep what we had.
            None => {}
        }
    }

    /// Notices hoppers placed next to a changed block, so a hopper that was just built (or
    /// uncovered) starts ticking without a chunk scan.
    pub fn blocks_changed(&mut self, source: &AnvilChunkSource, positions: &[[i32; 3]]) {
        for &[x, y, z] in positions {
            self.observe(source, [x, y, z]);
            for offset in [
                [0, 1, 0],
                [0, -1, 0],
                [1, 0, 0],
                [-1, 0, 0],
                [0, 0, 1],
                [0, 0, -1],
            ] {
                self.observe(source, [x + offset[0], y + offset[1], z + offset[2]]);
            }
        }
    }

    /// Ticks every known hopper once (vanilla `HopperBlockEntity.pushItems`).
    #[cfg(test)]
    pub fn tick(&mut self, source: &AnvilChunkSource, entities: &mut EntityStore, rng: &mut Rng) {
        self.tick_in(
            source,
            entities,
            rng,
            &super::chunk_level::TickingChunks::default(),
            None,
        );
    }

    /// [`Self::tick`] for the hoppers in block-ticking chunks only.
    pub fn tick_in(
        &mut self,
        source: &AnvilChunkSource,
        entities: &mut EntityStore,
        rng: &mut Rng,
        ticking: &super::chunk_level::TickingChunks,
        plugins: Option<&BlockGuard>,
    ) -> Vec<Composted> {
        let mut composted = Vec::new();
        if self.kept.is_empty() {
            return composted;
        }
        if std::mem::take(&mut self.dirty) {
            self.kept.sort_unstable_by_key(|hopper| hopper.pos);
            self.places.clear();
            let places = self.kept.iter().enumerate();
            self.places
                .extend(places.map(|(at, hopper)| (hopper.pos, at)));
        }
        // Plugins that are asked about a move may write anywhere.
        let asks = Mover::new(plugins, [0; 3], None).plugins.is_some();
        let _moves = (!asks).then(HopperMoves::begin);
        let mut gone = Vec::new();
        // The chunk of the last hopper: whether it ticks, and its foreign epoch.
        let mut last = (ChunkPos(i32::MIN, i32::MIN), false, 0);
        for at in 0..self.kept.len() {
            let hopper = self.kept[at];
            let pos = hopper.pos;
            let chunk = ChunkPos(pos[0].div_euclid(16), pos[2].div_euclid(16));
            if last.0 != chunk || asks {
                let epoch = source.foreign_epoch(chunk.0, chunk.1);
                last = (chunk, ticking.block_ticking(chunk), epoch);
            }
            let (_, ticks, foreign) = last;
            // A block entity ticks at block-ticking level: a hopper outside the simulation
            // distance keeps its cooldown and contents until a player comes close.
            if !ticks {
                continue;
            }
            if hopper.known.cooldown > 1 && hopper.seen == Some(foreign) {
                self.kept[at].known.cooldown -= 1;
                continue;
            }
            // Idle fast-path: when the combined chunk write epochs are still the ones a scan
            // found nothing to move under, the hopper block, its enabled state, the block
            // entity and the neighbouring containers are unchanged. Skip the name lookup,
            // cooldown read and block-state reads; only nearby item entities can still wake it.
            if hopper
                .idle
                .is_some_and(|epoch| epoch == scan_epoch(source, pos))
                && !entities_near(entities, pos)
                && !vehicles_near(source, entities, pos)
            {
                continue;
            }
            let state = source.block(pos[0], pos[1], pos[2]);
            let Some((_, enabled)) = state.and_then(hopper_in) else {
                gone.push(pos);
                continue;
            };
            // A borrowed read of the stored cooldown: no NBT clone, no write lock.
            let stored = source
                .with_block_entity(pos[0], pos[1], pos[2], |entity| {
                    number(entity, "TransferCooldown")
                })
                .unwrap_or(0);
            let cooldown = hopper.known.current(stored);
            // `pushItemsTick`: the cooldown drops first, and the tick it reaches zero acts.
            if cooldown > 1 {
                self.kept[at].known = Known {
                    cooldown: cooldown - 1,
                    persisted: stored,
                };
                self.kept[at].seen = Some(foreign);
                continue;
            }
            // Zero is written back only when nothing moves below: a move starts a new cooldown.
            if !enabled {
                self.settle(source, at, stored);
                continue;
            }
            let mut data = load(source, pos);
            if data.items.len() != SIZE {
                data.items.resize(SIZE, ItemStack::empty());
            }
            // `tryMoveItems`: push first, then take from above unless the hopper is full.
            let mut moved = false;
            let mut changed = false;
            let mut mover = Mover::new(plugins, pos, Some(Holder::Block(pos)));
            // A plugin may change the stored items while it is asked about a move.
            let was = (mover.plugins.is_none()).then(|| data.items.clone());
            if let Some(target) = push(source, pos, &mut data.items, &mut mover) {
                moved = true;
                if !mover.refused
                    && mover.alone != Some(false)
                    && let Some(&receiver) = self.places.get(&target)
                {
                    self.delay_receiver(source, receiver, target < pos);
                }
            } else if let Some(done) = push_composter(source, pos, &mut data.items, rng) {
                moved = true;
                composted.push(done);
            } else if entities.has_vehicles()
                && let Some(offset) = facing(source, pos)
                && name_at(source, std::array::from_fn(|i| pos[i] + offset[i]))
                    .is_some_and(|name| block_container::inventory_slots(name).is_none())
                && let Some(into) = pick_entity_container(entities, centre(pos, offset), rng)
            {
                moved |= mover.push_into(source, &mut data.items, into);
            }
            if moved && mover.plugins.is_some() {
                // The next question shows plugins what is in the hopper now.
                block_container::store_slots(source, pos, "minecraft:hopper", &data.items);
            }
            let full = data
                .items
                .iter()
                .all(|stack| !stack.is_empty() && stack.count >= stack.max_stack_size());
            if !full {
                let above = [pos[0], pos[1] + 1, pos[2]];
                if let Some(done) = pull_composter(source, pos, &mut data.items) {
                    moved = true;
                    composted.push(done);
                } else if name_at(source, above)
                    .is_some_and(|name| block_container::inventory_slots(name).is_some())
                {
                    moved |= pull(source, pos, &mut data.items, &mut mover);
                } else if let Some(from) =
                    pick_entity_container(entities, centre(pos, [0, 1, 0]), rng)
                {
                    moved |= mover.pull_out(Some(source), from, &mut data.items);
                } else if !covered(source, pos) {
                    let sucked = suck_up(Some(source), entities, pos, &mut data.items, &mover);
                    moved |= sucked.finished;
                    changed |= sucked.changed;
                }
            }
            if moved || changed {
                data.cooldown = if moved { COOLDOWN } else { 0 };
                match &was {
                    Some(was) => store_moved(source, pos, was, &data),
                    None => store(source, pos, &data),
                }
                let hopper = &mut self.kept[at];
                hopper.idle = None;
                hopper.known = Known {
                    cooldown: data.cooldown,
                    persisted: data.cooldown,
                };
                hopper.seen = Some(foreign);
            } else {
                self.settle(source, at, stored);
                // Taken after the (unchanged) scan; any later write bumps the epoch.
                self.kept[at].idle = Some(scan_epoch(source, pos));
            }
        }
        for pos in gone {
            self.remove(pos);
        }
        composted
    }

    /// Remembers a hopper that is off cooldown, writing the zero its block entity may still miss.
    fn settle(&mut self, source: &AnvilChunkSource, at: usize, stored: i32) {
        let hopper = &mut self.kept[at];
        if stored != 0 {
            store_cooldown(source, hopper.pos, 0);
        }
        hopper.known = Known {
            cooldown: 0,
            persisted: 0,
        };
    }

    /// Vanilla `tryMoveInItem`: a hopper that was empty waits a whole cooldown before it passes
    /// the item on, one tick less when it already ticked this game tick.
    fn delay_receiver(&mut self, source: &AnvilChunkSource, at: usize, ticked: bool) {
        let target = self.kept[at].pos;
        let items = block_container::load_slots(source, target, SIZE);
        if items.iter().map(|stack| stack.count.max(0)).sum::<i32>() != 1 {
            return;
        }
        store_cooldown(source, target, COOLDOWN);
        self.kept[at].known = Known {
            cooldown: COOLDOWN - i32::from(ticked),
            persisted: COOLDOWN,
        };
    }

    /// Moves hoppers along with the half of a split region that owns them.
    pub fn split(&mut self, keep: impl Fn(i32, i32) -> bool) -> Self {
        let mut out = Self::default();
        let moving: Vec<_> = (self.kept.iter())
            .map(|hopper| hopper.pos)
            .filter(|pos| keep(pos[0], pos[2]))
            .collect();
        for pos in moving {
            out.take(self.remove(pos));
        }
        out
    }

    pub fn merge(&mut self, other: Self) {
        for hopper in other.kept {
            self.take(Some(hopper));
        }
    }

    /// Takes a hopper over with its cooldown; it looks at the world again at its next turn.
    fn take(&mut self, hopper: Option<Kept>) {
        let Some(hopper) = hopper else {
            return;
        };
        self.add(hopper.pos);
        self.kept[self.places[&hopper.pos]].known = hopper.known;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrite_math::Vec3;

    async fn loaded() -> std::sync::Arc<AnvilChunkSource> {
        let source = AnvilChunkSource::new_memory();
        while source.get(0, 0, 0).is_none() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        source
    }

    #[test]
    fn one_item_goes_into_the_slot_that_inserting_a_stack_picks() {
        let kinds = ["stone", "dirt", "diamond_sword", "coal", "bucket", "potion"];
        let mut rng = Rng::new(3);
        let mut stack = || {
            let kind = ItemStack::from_name(kinds[rng.next_int(6) as usize]).unwrap();
            let count = [0, 1, kind.max_stack_size()][rng.next_int(3) as usize];
            kind.copy_with_count(count)
        };
        for round in 0..3000 {
            let (name, size) = [
                ("minecraft:chest", 5),
                ("minecraft:furnace", 3),
                ("minecraft:brewing_stand", 5),
            ][round % 3];
            let items: Vec<_> = (0..size).map(|_| stack()).collect();
            let one = stack().copy_with_count(1);
            for face in [Face::Top, Face::Side, Face::Bottom] {
                let allowed = insert_slots(name, face, size);
                let (mut whole, mut single) = (items.clone(), items.clone());
                let fits = insert_into_slots(&mut whole, allowed, name, one.clone()).is_none();
                let taken = insert_one(&mut single, allowed, name, &one);
                assert_eq!(taken.is_some(), fits);
                assert_eq!(single, whole);
                if let Some((slot, was)) = taken {
                    assert_eq!(was, items[slot]);
                }
            }
        }
    }

    /// What [`push_towards`] changes in the stored list is what it changed when it decoded all of it.
    #[tokio::test]
    async fn an_item_added_in_place_goes_where_the_decoded_stacks_say() {
        let source = loaded().await;
        let (here, there) = ([3, 65, 3], [5, 65, 3]);
        let list_at = |pos: [i32; 3]| {
            (source.block_entity(pos[0], pos[1], pos[2])).and_then(|e| e.data.get("Items").cloned())
        };
        let mut rng = Rng::new(91);
        let mut seen = [0; 4];
        for _ in 0..4000 {
            let (name, size) = [("hopper", 5), ("dropper", 9)][rng.next_int(2) as usize];
            let mut list = Vec::new();
            for slot in 0..size as i8 {
                if rng.next_int(5) == 0 {
                    continue;
                }
                let mut entry = Compound::new();
                let ids = [
                    "minecraft:dirt",
                    "minecraft:stone",
                    "minecraft:dirt",
                    "minecraft:oak_log",
                ];
                let id = match rng.next_int(40) {
                    0 => "minecraft:air",
                    1 => "minecraft:nothing_like_it",
                    2 => "dirt",
                    other => ids[other as usize % 4],
                };
                let count = [64, 64, 64, 64, 63, 1, 0][rng.next_int(61) as usize / 10];
                let slot = if rng.next_int(60) == 0 { 0 } else { slot };
                entry.insert("Slot".into(), Tag::Byte(slot));
                entry.insert("id".into(), Tag::String(id.into()));
                entry.insert("count".into(), Tag::Int(count));
                if rng.next_int(60) == 0 {
                    let mut components = Compound::new();
                    components.insert("minecraft:repair_cost".into(), Tag::Int(3));
                    entry.insert("components".into(), Tag::Compound(components));
                }
                list.push(entry);
            }
            for pos in [here, there] {
                let type_id = 1;
                let mut data = Compound::new();
                data.insert("id".into(), Tag::String(format!("minecraft:{name}").into()));
                let list = ferrite_nbt::List::Compound(list.clone());
                data.insert("Items".into(), Tag::List(list));
                (source.update_block_entity(pos[0], pos[1], pos[2], |entity| {
                    *entity = Some(BlockEntity { type_id, data });
                    (true, ())
                }))
                .unwrap();
            }
            let one = ItemStack::from_name("dirt").unwrap();
            let before = list_at(there);
            let added = block_container::add_one(&source, there, size, &one);
            let mut stored = block_container::load_slots(&source, here, size);
            let taken = insert_one(&mut stored, SlotRange::Range(size), name, &one);
            if let Some((slot, was)) = &taken {
                block_container::store_slot(&source, here, name, (*slot, was), &stored);
            }
            let alone = stored.iter().map(|stack| stack.count.max(0)).sum::<i32>() == 1;
            match added {
                AddedOne::Unsure => assert_eq!(list_at(there), before),
                AddedOne::No => assert!(taken.is_none() && list_at(there) == before),
                AddedOne::Yes { alone: said } => {
                    assert!(taken.is_some() && said == alone, "{before:?}");
                    assert_eq!(list_at(there), list_at(here), "{before:?}");
                }
            }
            seen[match added {
                AddedOne::Yes { alone: true } => 0,
                AddedOne::Yes { .. } => 1,
                AddedOne::No => 2,
                AddedOne::Unsure => 3,
            }] += 1;
        }
        assert!(seen.iter().skip(1).all(|&count| count > 20), "{seen:?}");
        // An empty list: the item is alone.
        block_container::store_slots(
            &source,
            there,
            "minecraft:hopper",
            &vec![ItemStack::empty(); 5],
        );
        let one = ItemStack::from_name("dirt").unwrap();
        let added = block_container::add_one(&source, there, 5, &one);
        assert_eq!(added, AddedOne::Yes { alone: true });
    }

    #[test]
    fn a_hopper_takes_a_whole_stack_with_its_components_from_an_item_entity() {
        let mut rng = Rng::new(4);
        let mut named = ItemStack::from_name("stone").unwrap().copy_with_count(3);
        named.components.insert(
            ferrite_item::component_ids::REPAIR_COST,
            ferrite_item::Component::RepairCost(6),
        );
        let mut store = EntityStore::default();
        let key = store.insert(ferrite_entity::item::new_item_stack(
            Vec3::new(0.5, 65.2, 0.5),
            Vec3::ZERO,
            &named,
            &mut rng,
        ));
        let mut items = vec![ItemStack::empty(); SIZE];
        let mover = Mover::new(None, [0, 64, 0], None);
        assert!(suck_up(None, &mut store, [0, 64, 0], &mut items, &mover).finished);
        assert_eq!(items[0], named);
        assert!(store.flags(key).unwrap().has(Flags::REMOVED));
    }

    fn state(name: &str, props: &[(&str, &str)]) -> u32 {
        u32::from(blocks::state_id(name, props).unwrap())
    }

    fn hopper_state(facing: &str, enabled: &str) -> u32 {
        state("hopper", &[("facing", facing), ("enabled", enabled)])
    }

    fn chest(source: &AnvilChunkSource, pos: [i32; 3]) {
        source
            .set_block(
                pos[0],
                pos[1],
                pos[2],
                state("chest", &[("facing", "north")]),
            )
            .unwrap();
    }

    fn fill_chest(source: &AnvilChunkSource, pos: [i32; 3], stack: ItemStack) {
        let mut items = vec![ItemStack::empty(); 27];
        items[0] = stack;
        block_container::store_slots(source, pos, "minecraft:chest", &items);
    }

    #[test]
    fn insert_fills_matching_stacks_then_empty_slots() {
        let mut items = vec![ItemStack::empty(); SIZE];
        let stone = ItemStack::from_name("stone").unwrap().copy_with_count(64);
        items[0] = stone.clone();
        // A full matching stack takes nothing, so the second stack goes in the next slot.
        assert_eq!(insert(&mut items, stone.clone()), None);
        assert_eq!(items[1].count, 64);
        // Two more stacks fill the middle slots, one more fills the last slot.
        assert_eq!(insert(&mut items, stone.copy_with_count(128)), None);
        assert_eq!(items[3].count, 64);
        assert_eq!(insert(&mut items, stone.clone()), None);
        assert_eq!(items[4].count, 64);
        // A full hopper keeps the whole stack.
        let left = insert(&mut items, stone).unwrap();
        assert_eq!(left.count, 64);
    }

    #[test]
    fn comparator_signal_scales_with_filled_slots() {
        let mut items = vec![ItemStack::empty(); SIZE];
        assert_eq!(comparator_signal(&items), 0);
        items[0] = ItemStack::from_name("stone").unwrap();
        assert_eq!(comparator_signal(&items), 1, "one item is not a full slot");
        items[0].count = 64;
        assert_eq!(comparator_signal(&items), 3);
        for item in &mut items {
            *item = ItemStack::from_name("stone").unwrap().copy_with_count(64);
        }
        assert_eq!(comparator_signal(&items), 15);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn hopper_chain_moves_one_item_per_eight_ticks() {
        let source = loaded().await;
        // Source chest at y=66, two hoppers at y=65 and y=64, destination chest at y=63.
        chest(&source, [8, 66, 8]);
        source
            .set_block(8, 65, 8, hopper_state("down", "true"))
            .unwrap();
        source
            .set_block(8, 64, 8, hopper_state("down", "true"))
            .unwrap();
        chest(&source, [8, 63, 8]);
        fill_chest(
            &source,
            [8, 66, 8],
            ItemStack::from_name("stone").unwrap().copy_with_count(64),
        );

        let mut hoppers = Hoppers::default();
        hoppers.blocks_changed(&source, &[[8, 65, 8], [8, 64, 8]]);
        let mut entities = EntityStore::default();
        let mut rng = Rng::default();
        // The lower hopper was empty, so it holds the item for a whole cooldown.
        for _ in 0..17 {
            hoppers.tick(&source, &mut entities, &mut rng);
        }
        let source_items = block_container::load_slots(&source, [8, 66, 8], 27);
        assert_eq!(source_items[0].count, 61, "one pull every eight ticks");
        assert_eq!(
            block_container::load_slots(&source, [8, 63, 8], 27)[0].count,
            1
        );
        for _ in 0..8 {
            hoppers.tick(&source, &mut entities, &mut rng);
        }
        assert_eq!(
            block_container::load_slots(&source, [8, 63, 8], 27)[0].count,
            2
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn hoppers_and_carts_trade_items_both_ways() {
        let source = loaded().await;
        let stones = ItemStack::from_name("stone").unwrap().copy_with_count(5);
        let mut entities = EntityStore::default();
        let mut rng = Rng::default();
        let cart = |entities: &mut EntityStore, name: &str, y: f64| {
            let record =
                ferrite_entity::vehicle::new_minecart(name, ferrite_math::Vec3::new(8.5, y, 8.5))
                    .unwrap();
            let id = record.data.uuid;
            (entities.insert(record), id)
        };
        // A hopper cart takes from the chest above it.
        chest(&source, [8, 71, 8]);
        fill_chest(&source, [8, 71, 8], stones.clone());
        let (key, id) = cart(&mut entities, "minecraft:hopper_minecart", 70.0);
        cart_suck(Some(&source), &mut entities, key, &mut rng, None);
        assert_eq!(super::super::entity_chest::load(id, SIZE)[0].count, 1);
        assert_eq!(
            block_container::load_slots(&source, [8, 71, 8], 27)[0].count,
            4
        );
        // A hopper takes from the chest cart above it and feeds the one below it.
        source
            .set_block(8, 65, 8, hopper_state("down", "true"))
            .unwrap();
        let (_, above) = cart(&mut entities, "minecraft:chest_minecart", 66.0);
        let (_, below) = cart(&mut entities, "minecraft:chest_minecart", 64.0);
        super::super::entity_chest::with(above, 27, |slots| slots[3] = stones);
        let mut hoppers = Hoppers::default();
        hoppers.blocks_changed(&source, &[[8, 65, 8]]);
        for _ in 0..9 {
            hoppers.tick(&source, &mut entities, &mut rng);
        }
        assert!(super::super::entity_chest::load(above, 27)[3].count < 5);
        assert_eq!(super::super::entity_chest::load(below, 27)[0].count, 1);
    }

    /// A hopper is a block entity: outside the simulation distance it moves nothing and keeps
    /// its state, and it starts moving again when a player comes close.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_hopper_outside_the_simulation_distance_waits_for_a_player() {
        let source = loaded().await;
        chest(&source, [6, 66, 6]);
        source
            .set_block(6, 65, 6, hopper_state("down", "true"))
            .unwrap();
        chest(&source, [6, 64, 6]);
        fill_chest(
            &source,
            [6, 66, 6],
            ItemStack::from_name("stone").unwrap().copy_with_count(8),
        );
        let mut hoppers = Hoppers::default();
        hoppers.blocks_changed(&source, &[[6, 65, 6]]);
        let mut entities = EntityStore::default();
        let mut rng = Rng::default();
        let held = std::collections::HashMap::from([(ferrite_region::ChunkPos(0, 0), 1)]);
        let far = crate::game::chunk_level::TickingChunks::around(&held, &[(40, 40)]);
        for _ in 0..20 {
            hoppers.tick_in(&source, &mut entities, &mut rng, &far, None);
        }
        assert_eq!(
            block_container::load_slots(&source, [6, 64, 6], 27)[0].count,
            0,
            "a frozen hopper moves nothing"
        );
        let near = crate::game::chunk_level::TickingChunks::around(&held, &[(0, 0)]);
        for _ in 0..20 {
            hoppers.tick_in(&source, &mut entities, &mut rng, &near, None);
        }
        assert!(
            block_container::load_slots(&source, [6, 64, 6], 27)[0].count > 0,
            "it resumes once a player is close"
        );
    }

    /// The cooldown counts down in memory: no block entity write (so no chunk re-encode) between
    /// the move that starts it and the tick it reaches zero, and the stored value ends at zero.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_cooldown_counts_down_without_writing_the_block_entity() {
        let source = loaded().await;
        chest(&source, [6, 66, 6]);
        source
            .set_block(6, 65, 6, hopper_state("down", "true"))
            .unwrap();
        chest(&source, [6, 64, 6]);
        fill_chest(
            &source,
            [6, 66, 6],
            ItemStack::from_name("stone").unwrap().copy_with_count(8),
        );
        let mut hoppers = Hoppers::default();
        hoppers.blocks_changed(&source, &[[6, 65, 6]]);
        let mut entities = EntityStore::default();
        let mut rng = Rng::default();
        hoppers.tick(&source, &mut entities, &mut rng);
        assert_eq!(load(&source, [6, 65, 6]).cooldown, COOLDOWN);
        let epoch = source.mutation_epoch(0, 0);
        for _ in 0..(COOLDOWN - 1) {
            hoppers.tick(&source, &mut entities, &mut rng);
        }
        assert_eq!(
            source.mutation_epoch(0, 0),
            epoch,
            "no write while counting"
        );
        assert_eq!(load(&source, [6, 65, 6]).cooldown, COOLDOWN);
        // The tick the cooldown runs out on moves again: one move every eight ticks.
        hoppers.tick(&source, &mut entities, &mut rng);
        assert_eq!(load(&source, [6, 65, 6]).cooldown, COOLDOWN);
        // `tryMoveItems` pushes before it pulls, so the first tick only filled the hopper.
        assert_eq!(
            block_container::load_slots(&source, [6, 64, 6], 27)[0].count,
            1
        );
        assert_eq!(
            block_container::load_slots(&source, [6, 66, 6], 27)[0].count,
            6
        );
    }

    /// A hopper replaced mid-cooldown is a new block entity with no cooldown, as before.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_replaced_hopper_forgets_the_in_memory_cooldown() {
        let source = loaded().await;
        chest(&source, [10, 66, 10]);
        source
            .set_block(10, 65, 10, hopper_state("down", "true"))
            .unwrap();
        chest(&source, [10, 64, 10]);
        fill_chest(
            &source,
            [10, 66, 10],
            ItemStack::from_name("stone").unwrap().copy_with_count(8),
        );
        let mut hoppers = Hoppers::default();
        hoppers.blocks_changed(&source, &[[10, 65, 10]]);
        let mut entities = EntityStore::default();
        let mut rng = Rng::default();
        hoppers.tick(&source, &mut entities, &mut rng);
        hoppers.tick(&source, &mut entities, &mut rng);
        // Drop the block entity as breaking and re-placing the hopper does.
        source
            .update_block_entity(10, 65, 10, |entity| {
                *entity = None;
                (true, ())
            })
            .unwrap();
        hoppers.tick(&source, &mut entities, &mut rng);
        assert_eq!(
            block_container::load_slots(&source, [10, 66, 10], 27)[0].count,
            6,
            "a fresh hopper moves on its first tick"
        );
    }

    /// Timing probe (`cargo test --release -p ferrite-server --lib hopper_tick_cost -- --ignored --nocapture`):
    /// one hopper moving items from a full chest to an empty one for 4000 ticks.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "timing probe"]
    async fn hopper_tick_cost() {
        let source = loaded().await;
        chest(&source, [6, 66, 6]);
        source
            .set_block(6, 65, 6, hopper_state("down", "true"))
            .unwrap();
        chest(&source, [6, 64, 6]);
        let mut items = vec![ItemStack::empty(); 27];
        for (i, slot) in items.iter_mut().enumerate() {
            let mut stack = ItemStack::from_name(if i % 2 == 0 { "stone" } else { "dirt" })
                .unwrap()
                .copy_with_count(64);
            stack.components.insert(
                ferrite_item::component_ids::REPAIR_COST,
                ferrite_item::Component::RepairCost(i as i32),
            );
            *slot = stack;
        }
        block_container::store_slots(&source, [6, 66, 6], "minecraft:chest", &items);
        let mut hoppers = Hoppers::default();
        hoppers.blocks_changed(&source, &[[6, 65, 6]]);
        let mut entities = EntityStore::default();
        let mut rng = Rng::default();
        let start = std::time::Instant::now();
        for _ in 0..4000 {
            hoppers.tick(&source, &mut entities, &mut rng);
        }
        let elapsed = start.elapsed();
        eprintln!("HOPPER 4000 ticks: {elapsed:?} ({:?}/tick)", elapsed / 4000);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_idle_hopper_resumes_when_its_container_is_filled_later() {
        let source = loaded().await;
        chest(&source, [12, 66, 12]);
        source
            .set_block(12, 65, 12, hopper_state("down", "true"))
            .unwrap();
        chest(&source, [12, 64, 12]);
        let mut hoppers = Hoppers::default();
        hoppers.blocks_changed(&source, &[[12, 65, 12]]);
        let mut entities = EntityStore::default();
        let mut rng = Rng::default();
        // Nothing to move: the scan is cached as idle.
        for _ in 0..20 {
            hoppers.tick(&source, &mut entities, &mut rng);
        }
        assert!(hoppers.kept[hoppers.places[&[12, 65, 12]]].idle.is_some());
        fill_chest(
            &source,
            [12, 66, 12],
            ItemStack::from_name("stone").unwrap().copy_with_count(2),
        );
        for _ in 0..2 {
            hoppers.tick(&source, &mut entities, &mut rng);
        }
        assert_eq!(
            block_container::load_slots(&source, [12, 66, 12], 27)[0].count,
            1
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn powered_hopper_stops_and_data_round_trips() {
        let source = loaded().await;
        chest(&source, [2, 70, 2]);
        source
            .set_block(2, 69, 2, hopper_state("down", "false"))
            .unwrap();
        fill_chest(
            &source,
            [2, 70, 2],
            ItemStack::from_name("stone").unwrap().copy_with_count(3),
        );
        let mut hoppers = Hoppers::default();
        hoppers.blocks_changed(&source, &[[2, 69, 2]]);
        let mut entities = EntityStore::default();
        let mut rng = Rng::default();
        for _ in 0..20 {
            hoppers.tick(&source, &mut entities, &mut rng);
        }
        assert_eq!(
            block_container::load_slots(&source, [2, 70, 2], 27)[0].count,
            3
        );
        assert!(load(&source, [2, 69, 2]).items.iter().all(|s| s.is_empty()));

        // Unlocking it moves items again, and the cooldown is persisted.
        source
            .set_block(2, 69, 2, hopper_state("down", "true"))
            .unwrap();
        for _ in 0..8 {
            hoppers.tick(&source, &mut entities, &mut rng);
        }
        assert_eq!(
            block_container::load_slots(&source, [2, 70, 2], 27)[0].count,
            2
        );
        assert!(load(&source, [2, 69, 2]).cooldown > 0);
        let entity = source.block_entity(2, 69, 2).unwrap();
        assert!(entity.data.get("Items").is_some());
        assert!(entity.data.get("TransferCooldown").is_some());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_hopper_skips_disabled_crafter_inputs() {
        let source = loaded().await;
        let crafter = u32::from(ferrite_data::blocks::default_state("crafter").unwrap());
        source.set_block(3, 69, 3, crafter).unwrap();
        crate::game::dispenser::store(
            &source,
            [3, 69, 3],
            crate::game::dispenser::Kind::Crafter,
            &crate::game::dispenser::DispenserData {
                items: vec![ItemStack::empty(); 9],
                disabled: 1,
            },
        );
        source
            .set_block(3, 70, 3, hopper_state("down", "true"))
            .unwrap();
        let mut hopper = load(&source, [3, 70, 3]);
        hopper.items[0] = ItemStack::from_name("stone").unwrap().copy_with_count(2);
        store(&source, [3, 70, 3], &hopper);

        let mut hoppers = Hoppers::default();
        hoppers.blocks_changed(&source, &[[3, 70, 3]]);
        let mut entities = EntityStore::default();
        let mut rng = Rng::default();
        for _ in 0..8 {
            hoppers.tick(&source, &mut entities, &mut rng);
        }
        let grid = block_container::load_slots(&source, [3, 69, 3], 9);
        assert!(grid[0].is_empty(), "slot 0 is disabled");
        assert_eq!(grid[1].count, 1, "the first enabled slot takes the item");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_hopper_without_a_container_keeps_its_items() {
        let source = loaded().await;
        source
            .set_block(4, 80, 4, hopper_state("down", "true"))
            .unwrap();
        source.set_block(4, 79, 4, 0).unwrap();
        let mut hopper = load(&source, [4, 80, 4]);
        hopper.items[0] = ItemStack::from_name("stone").unwrap().copy_with_count(5);
        store(&source, [4, 80, 4], &hopper);
        let mut hoppers = Hoppers::default();
        hoppers.blocks_changed(&source, &[[4, 80, 4]]);
        let mut entities = EntityStore::default();
        for _ in 0..20 {
            hoppers.tick(&source, &mut entities, &mut Rng::default());
        }
        assert_eq!(load(&source, [4, 80, 4]).items[0].count, 5);
        assert!(entities.is_empty());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_hopper_beside_a_furnace_only_gives_it_fuel() {
        let source = loaded().await;
        let furnace = u32::from(ferrite_data::blocks::default_state("furnace").unwrap());
        source.set_block(4, 80, 4, furnace).unwrap();
        source
            .set_block(5, 80, 4, hopper_state("west", "true"))
            .unwrap();
        let mut hopper = load(&source, [5, 80, 4]);
        hopper.items[0] = ItemStack::from_name("stone").unwrap();
        hopper.items[1] = ItemStack::from_name("coal").unwrap();
        store(&source, [5, 80, 4], &hopper);
        let mut items = hopper.items.clone();
        let mut mover = Mover::new(None, [5, 80, 4], None);
        assert!(push(&source, [5, 80, 4], &mut items, &mut mover).is_some());
        assert_eq!(items[0].count, 1, "stone does not burn");
        assert!(items[1].is_empty());
        let stored = block_container::load_slots(&source, [4, 80, 4], 3);
        assert_eq!(stored[1].name(), Some("minecraft:coal"));
        assert!(push(&source, [5, 80, 4], &mut items, &mut mover).is_none());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn hoppers_fill_and_empty_a_composter() {
        let source = loaded().await;
        let composter = |level: &str| state("composter", &[("level", level)]);
        source.set_block(4, 80, 4, composter("0")).unwrap();
        source
            .set_block(4, 81, 4, hopper_state("down", "true"))
            .unwrap();
        let mut items = vec![ItemStack::from_name("bread").unwrap()];
        let done = push_composter(&source, [4, 81, 4], &mut items, &mut Rng::default()).unwrap();
        assert_eq!(super::super::composter::level_of(done.state), Some(1));
        assert!(items[0].is_empty());
        source.set_block(4, 80, 4, composter("8")).unwrap();
        source
            .set_block(4, 79, 4, hopper_state("down", "true"))
            .unwrap();
        let done = pull_composter(&source, [4, 79, 4], &mut items).unwrap();
        assert_eq!(super::super::composter::level_of(done.state), Some(0));
        assert_eq!(items[0].name(), Some("minecraft:bone_meal"));
    }

    #[test]
    fn insert_rules_respect_container_faces() {
        assert_eq!(
            insert_slots("furnace", Face::Top, 3)
                .iter()
                .collect::<Vec<_>>(),
            vec![0]
        );
        assert_eq!(
            insert_slots("furnace", Face::Side, 3)
                .iter()
                .collect::<Vec<_>>(),
            vec![1]
        );
        assert!(
            insert_slots("furnace", Face::Bottom, 3)
                .iter()
                .next()
                .is_none()
        );
        assert_eq!(
            insert_slots("brewing_stand", Face::Top, 5)
                .iter()
                .collect::<Vec<_>>(),
            vec![3]
        );
        assert_eq!(
            extract_slots("furnace", 3).iter().collect::<Vec<_>>(),
            vec![2, 1]
        );
        assert_eq!(
            extract_slots("hopper", SIZE).iter().collect::<Vec<_>>(),
            (0..SIZE).collect::<Vec<_>>()
        );
        assert_eq!(
            insert_slots("crafter", Face::Top, 9)
                .with_disabled_mask(0b10)
                .iter()
                .collect::<Vec<_>>(),
            vec![0, 2, 3, 4, 5, 6, 7, 8]
        );
    }
}
