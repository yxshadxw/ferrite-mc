//! Applying `/item` and `/loot` slot writes: reads the source stacks, then writes them into a
//! block container (through the chunk source), a player's inventory or an entity's data (through
//! the region that owns them).

use ferrite_item::ItemStack;
use uuid::Uuid;

use super::anvil::AnvilChunkSource;
use super::block_container;
use super::commands::{Action, Feedback, SlotMode, SlotTarget, Source, failure, send};
use super::commands_exec::EntityView;
use super::entity_slots;
use super::item_modifier::ItemModifier;
use ferrite_command::CommandError;

/// The slots a range name stands for in a container of `size` slots; `None` if there is no such
/// range.
pub fn block_slots(name: &str, size: usize) -> Option<Vec<usize>> {
    let ids = entity_slots::ids(name)?;
    Some(
        ids.into_iter()
            .filter_map(|id| usize::try_from(id).ok())
            .filter(|slot| *slot < size)
            .collect(),
    )
}

/// The stack each of `slot_count` target slots receives, `None` meaning "left alone".
///
/// This is vanilla 26.3's `ItemCommands` distribution (read from the server jar's
/// `ItemProvider` and `SlotCollection.replaceSlotItems`): the target slots are walked in order
/// and every slot takes the next stack from the provider while the provider has one.
/// - `replace`: `ItemProvider.of(stacks)`, so slot `i` gets `stacks[i]` and slots past the end of
///   the list are untouched (a single stack therefore lands in the first slot only).
/// - `fill`: `ItemProvider.cycle(stacks)`, so slot `i` gets `stacks[i % len]`; every slot is set,
///   whether it was empty or not.
/// - `override`: `of(stacks).orElseProvide(EMPTY)`, so slots past the end of the list are cleared.
pub fn distribute(
    mode: SlotMode,
    stacks: &[ItemStack],
    slot_count: usize,
) -> Vec<Option<ItemStack>> {
    (0..slot_count)
        .map(|index| match mode {
            SlotMode::Replace => stacks.get(index).cloned(),
            SlotMode::Fill => (!stacks.is_empty()).then(|| stacks[index % stacks.len()].clone()),
            SlotMode::Override => Some(stacks.get(index).cloned().unwrap_or_else(ItemStack::empty)),
        })
        .collect()
}

/// Writes `stacks` into `items[slots]` following `mode`; returns how many slots were set.
/// Vanilla counts every slot `SlotAccess.set` accepted, even when the stack did not change.
pub fn write_container(
    items: &mut [ItemStack],
    slots: &[usize],
    mode: SlotMode,
    stacks: &[ItemStack],
) -> usize {
    let mut set = 0;
    for (slot, new) in slots.iter().zip(distribute(mode, stacks, slots.len())) {
        if let Some(new) = new {
            items[*slot] = new;
            set += 1;
        }
    }
    set
}

fn rng() -> ferrite_entity::Rng {
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| d.as_nanos() as u64);
    ferrite_entity::Rng::new(seed)
}

/// `stacks` run through `modifier` (empty slots stay empty).
fn modified(stacks: Vec<ItemStack>, modifier: Option<&ItemModifier>) -> Vec<ItemStack> {
    let Some(modifier) = modifier else {
        return stacks;
    };
    let mut rng = rng();
    stacks
        .into_iter()
        .map(|stack| {
            if stack.is_empty() {
                stack
            } else {
                modifier.apply(stack, &mut rng)
            }
        })
        .collect()
}

/// How a stack is shown in an answer (`ItemStack.getDisplayName`).
pub(super) fn shown(stack: &ItemStack) -> String {
    format!("[{}]", super::commands::stack_name(stack))
}

/// `ItemStack.toString`.
fn stack_text(stack: &ItemStack) -> String {
    let name = ferrite_item::item_name(stack.item).unwrap_or("minecraft:air");
    format!("{} {name}", stack.count)
}

/// What a command counted per target (`CommandResponseTracker`).
#[derive(Default)]
struct Tracker {
    total: usize,
    reached: usize,
    last: String,
}

impl Tracker {
    fn track(&mut self, name: &str, slots: usize) {
        self.total += slots;
        if slots > 0 {
            self.reached += 1;
            self.last = name.to_owned();
        }
    }
}

/// The error vanilla has for `key`.
fn fail<T>(key: &'static str, args: &[&str]) -> Result<T, CommandError> {
    let args = args.iter().map(|&arg| arg.to_owned()).collect();
    Err(failure(key, args))
}

fn answer(
    source: &Source,
    key: &'static str,
    args: &[&str],
    result: usize,
) -> Result<i32, CommandError> {
    let args = args.iter().map(|&arg| arg.to_owned()).collect();
    send(source, Action::Feedback(Feedback::new(key, args)))?;
    Ok(i32::try_from(result).unwrap_or(i32::MAX))
}

/// A block a command reads or fills the slots of (`BlockItemAccessor.getContainer`).
struct BlockContainer<'a> {
    world: &'a AnvilChunkSource,
    pos: [i32; 3],
    name: String,
    items: Vec<ItemStack>,
}

impl<'a> BlockContainer<'a> {
    fn at(
        source: &'a Source,
        pos: [i32; 3],
        not_a_container: &'static str,
    ) -> Result<Self, CommandError> {
        let world = source
            .block_world()
            .ok_or_else(|| failure("argument.pos.unloaded", Vec::new()))?;
        if world
            .with_loaded_chunk(pos[0] >> 4, pos[2] >> 4, |_| ())
            .is_none()
        {
            return fail("argument.pos.unloaded", &[]);
        }
        let name = world
            .block(pos[0], pos[1], pos[2])
            .and_then(|state| u16::try_from(state).ok())
            .and_then(ferrite_data::blocks::state)
            .map(|(name, _)| name)
            .unwrap_or_default();
        let Some(size) = block_container::inventory_slots(name) else {
            return fail(
                not_a_container,
                &pos.map(|v| v.to_string()).each_ref().map(|v| &**v),
            );
        };
        let name = if name.contains(':') {
            name.to_owned()
        } else {
            format!("minecraft:{name}")
        };
        let items = block_container::load_slots(world, pos, size);
        Ok(Self {
            world,
            pos,
            name,
            items,
        })
    }

    fn store(&self) {
        block_container::store_slots(self.world, self.pos, &self.name, &self.items);
    }

    /// `Container.canPlaceItem`.
    fn may_place(&self, slot: usize, stack: &ItemStack) -> bool {
        let current = self.items.get(slot).cloned();
        let current = current.unwrap_or_else(ItemStack::empty);
        super::hopper::may_place(&self.name, slot, stack, &current)
    }
}

fn entity_nbt(
    source: &Source,
    entity: &EntityView,
) -> Option<(&'static str, ferrite_nbt::Compound)> {
    let state = source.state.lock().unwrap_or_else(|e| e.into_inner());
    let entities = state.entities.lock().unwrap_or_else(|e| e.into_inner());
    let key = ferrite_data::entity_props::get(entities.get(entity.uuid)?.kind).key;
    Some((key, entities.nbt_of(entity.uuid)?))
}

/// What a player holds, as their region last told.
pub(super) fn player_holds(source: &Source, player: Uuid) -> Vec<(i16, ItemStack)> {
    {
        let state = source.state.lock().unwrap_or_else(|e| e.into_inner());
        let entities = state.entities.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(held) = entities.player_slots_of(player) {
            return held.to_vec();
        }
    }
    entity_slots::want();
    entity_slots::held(player).unwrap_or_else(|| {
        // Nobody asked before. The data of the player is as old, but only has the inventory.
        let state = source.state.lock().unwrap_or_else(|e| e.into_inner());
        let player = state.players.iter().find(|p| p.uuid == player);
        player.map_or_else(Vec::new, |p| entity_slots::in_player_data(&p.inventory))
    })
}

/// The stacks in those of the slots `ids` that `entity` has.
fn read_entity(source: &Source, entity: &EntityView, ids: &[i32]) -> Vec<(i32, ItemStack)> {
    if !entity.player {
        let Some((key, nbt)) = entity_nbt(source, entity) else {
            return Vec::new();
        };
        return ids
            .iter()
            .filter_map(|id| Some((*id, entity_slots::get(key, &nbt, *id)?)))
            .collect();
    }
    let held = player_holds(source, entity.uuid);
    ids.iter()
        .filter_map(|id| Some((*id, entity_slots::player_slot(*id)?)))
        .map(|(id, slot)| {
            let stack = held.iter().find(|(at, _)| *at == slot);
            (id, stack.map_or_else(ItemStack::empty, |(_, s)| s.clone()))
        })
        .collect()
}

/// Puts each stack into its slot of `entity`; which writes the entity took.
fn write_entity(
    source: &Source,
    entity: &EntityView,
    writes: &[(i32, ItemStack)],
) -> Result<Vec<bool>, CommandError> {
    if entity.player {
        let mut taken = Vec::new();
        let mut slots = Vec::new();
        for (id, stack) in writes {
            let slot =
                entity_slots::player_slot(*id).filter(|_| entity_slots::player_accepts(*id, stack));
            taken.push(slot.is_some());
            slots.extend(slot.map(|slot| (slot, stack.clone())));
        }
        if !slots.is_empty() {
            let state = source.state.lock().unwrap_or_else(|e| e.into_inner());
            let mut entities = state.entities.lock().unwrap_or_else(|e| e.into_inner());
            for (slot, stack) in &slots {
                entity_slots::note(entity.uuid, *slot, stack);
                entities.note_player_slot(entity.uuid, *slot, stack);
            }
            drop(entities);
            drop(state);
            send(
                source,
                Action::PlayerSlots {
                    uuid: entity.uuid,
                    writes: slots,
                },
            )?;
        }
        return Ok(taken);
    }
    let Some((key, mut nbt)) = entity_nbt(source, entity) else {
        return Ok(vec![false; writes.len()]);
    };
    let taken: Vec<bool> = writes
        .iter()
        .map(|(id, stack)| entity_slots::set(key, &mut nbt, *id, stack))
        .collect();
    if taken.contains(&true) {
        (source.state.lock().unwrap_or_else(|e| e.into_inner()))
            .entities
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_nbt(entity.uuid, nbt.clone());
        send(
            source,
            Action::EntityNbt {
                uuid: entity.uuid,
                pos: entity.pos,
                dimension: entity.dimension,
                nbt,
            },
        )?;
    }
    Ok(taken)
}

/// `LivingEntity.getMainHandItem`, unless the hand is empty.
pub(super) fn main_hand(source: &Source, entity: &EntityView) -> Option<ItemStack> {
    let ids = entity_slots::ids("weapon.mainhand")?;
    let (_, stack) = read_entity(source, entity, &ids).into_iter().next()?;
    (!stack.is_empty()).then_some(stack)
}

pub(super) fn set_main_hand(
    source: &Source,
    entity: &EntityView,
    stack: ItemStack,
) -> Result<(), CommandError> {
    let ids = entity_slots::ids("weapon.mainhand").unwrap_or_default();
    let writes: Vec<_> = ids.first().map(|id| (*id, stack)).into_iter().collect();
    write_entity(source, entity, &writes)?;
    Ok(())
}

/// The stacks `/item ... from` copies.
pub(super) fn copied(
    source: &Source,
    from: &SlotTarget,
    slots: &str,
    modifier: Option<&ItemModifier>,
) -> Result<Vec<ItemStack>, CommandError> {
    let stacks: Vec<ItemStack> = match from {
        SlotTarget::Block(pos) => {
            let held = BlockContainer::at(source, *pos, "commands.item.source.not_a_container")?;
            block_slots(slots, held.items.len())
                .unwrap_or_default()
                .into_iter()
                .map(|slot| held.items[slot].clone())
                .collect()
        }
        SlotTarget::Entities(entities) => {
            let ids = entity_slots::ids(slots).unwrap_or_default();
            entities
                .iter()
                .flat_map(|entity| read_entity(source, entity, &ids))
                .map(|(_, stack)| stack)
                .collect()
        }
    };
    if stacks.is_empty() {
        return fail("commands.item.source.no_such_slot", &[slots]);
    }
    Ok(modified(stacks, modifier))
}

/// `/item replace|fill|override`: puts `stacks` into the named slots. `known` is the item the
/// command itself named, which the answers then show.
pub(super) fn set(
    source: &Source,
    mode: SlotMode,
    target: &SlotTarget,
    slots: &str,
    stacks: &[ItemStack],
    known: Option<&ItemStack>,
) -> Result<i32, CommandError> {
    let entities = match target {
        SlotTarget::Block(pos) => {
            let mut held =
                BlockContainer::at(source, *pos, "commands.item.target.not_a_container")?;
            let indexes = block_slots(slots, held.items.len()).unwrap_or_default();
            if indexes.is_empty() {
                return fail("commands.item.target.no_such_slot", &[slots]);
            }
            let set = write_container(&mut held.items, &indexes, mode, stacks);
            held.store();
            let [x, y, z] = pos.map(|v| v.to_string());
            let count = set.to_string();
            return match known {
                Some(stack) => answer(
                    source,
                    "commands.item.block.replace.success.known_item",
                    &[&count, &x, &y, &z, &shown(stack)],
                    set,
                ),
                None => answer(
                    source,
                    "commands.item.block.replace.success",
                    &[&count, &x, &y, &z],
                    set,
                ),
            };
        }
        SlotTarget::Entities(entities) => entities,
    };
    let ids = entity_slots::ids(slots).unwrap_or_default();
    let (mut chosen, mut tracker) = (0, Tracker::default());
    for entity in entities {
        let has: Vec<i32> = if entity.player {
            let has = |id: &i32| entity_slots::player_slot(*id).is_some();
            ids.iter().copied().filter(has).collect()
        } else {
            let has = read_entity(source, entity, &ids);
            has.into_iter().map(|(id, _)| id).collect()
        };
        let given = distribute(mode, stacks, has.len());
        let writes: Vec<(i32, ItemStack)> = has
            .into_iter()
            .zip(given)
            .filter_map(|(id, stack)| Some((id, stack?)))
            .collect();
        chosen += writes.len();
        let taken = write_entity(source, entity, &writes)?;
        tracker.track(&entity.name, taken.iter().filter(|t| **t).count());
    }
    if chosen == 0 {
        return fail("commands.item.target.no_such_slot", &[slots]);
    }
    let total = tracker.total.to_string();
    let reached = tracker.reached.to_string();
    match (tracker.reached, known) {
        (0, Some(stack)) => fail(
            "commands.item.target.failed.known_item",
            &[&stack_text(stack)],
        ),
        (0, None) => fail("commands.item.target.failed", &[]),
        (1, Some(stack)) => answer(
            source,
            "commands.item.entity.replace.success.single.known_item",
            &[&total, &tracker.last, &shown(stack)],
            tracker.total,
        ),
        (1, None) => answer(
            source,
            "commands.item.entity.replace.success.single",
            &[&total, &tracker.last],
            tracker.total,
        ),
        (_, Some(stack)) => answer(
            source,
            "commands.item.entity.replace.success.multiple.known_item",
            &[&reached, &shown(stack)],
            tracker.total,
        ),
        (_, None) => answer(
            source,
            "commands.item.entity.replace.success.multiple",
            &[&reached],
            tracker.total,
        ),
    }
}

/// `/item modify`: runs `modifier` over every occupied slot the target has.
pub(super) fn modify(
    source: &Source,
    target: &SlotTarget,
    slots: &str,
    modifier: &ItemModifier,
) -> Result<i32, CommandError> {
    let entities = match target {
        SlotTarget::Block(pos) => {
            let mut held =
                BlockContainer::at(source, *pos, "commands.item.target.not_a_container")?;
            let occupied: Vec<usize> = block_slots(slots, held.items.len())
                .unwrap_or_default()
                .into_iter()
                .filter(|slot| !held.items[*slot].is_empty())
                .collect();
            if occupied.is_empty() {
                return fail("commands.item.target.no_such_slot", &[slots]);
            }
            let before = occupied.iter().map(|slot| held.items[*slot].clone());
            let after = modified(before.collect(), Some(modifier));
            for (slot, stack) in occupied.iter().zip(after) {
                held.items[*slot] = stack;
            }
            held.store();
            let [x, y, z] = pos.map(|v| v.to_string());
            return answer(
                source,
                "commands.item.block.modify.success",
                &[&occupied.len().to_string(), &x, &y, &z],
                occupied.len(),
            );
        }
        SlotTarget::Entities(entities) => entities,
    };
    let ids = entity_slots::ids(slots).unwrap_or_default();
    let (mut chosen, mut tracker) = (0, Tracker::default());
    for entity in entities {
        let (at, before): (Vec<i32>, Vec<ItemStack>) = read_entity(source, entity, &ids)
            .into_iter()
            .filter(|(_, stack)| !stack.is_empty())
            .unzip();
        chosen += at.len();
        let after = modified(before, Some(modifier));
        let writes: Vec<_> = at.into_iter().zip(after).collect();
        let taken = write_entity(source, entity, &writes)?;
        tracker.track(&entity.name, taken.iter().filter(|t| **t).count());
    }
    match (chosen, tracker.reached) {
        (0, _) => fail("commands.item.target.no_such_slot", &[slots]),
        (_, 0) => fail("commands.item.target.failed", &[]),
        (_, 1) => answer(
            source,
            "commands.item.entity.modify.success.single",
            &[&tracker.total.to_string(), &tracker.last],
            tracker.total,
        ),
        (_, reached) => answer(
            source,
            "commands.item.entity.modify.success.multiple",
            &[&reached.to_string()],
            tracker.total,
        ),
    }
}

/// `LootCommand.blockDistribute`: the stacks a container took at least a part of.
pub(super) fn insert_loot(
    source: &Source,
    pos: [i32; 3],
    stacks: &[ItemStack],
) -> Result<Vec<ItemStack>, CommandError> {
    let mut held = BlockContainer::at(source, pos, "commands.item.target.not_a_container")?;
    let mut tracked = Vec::new();
    for stack in stacks {
        let mut left = stack.clone();
        let mut changed = false;
        for slot in 0..held.items.len() {
            if left.is_empty() || !held.may_place(slot, &left) {
                continue;
            }
            let current = &mut held.items[slot];
            if current.is_empty() {
                *current = std::mem::replace(&mut left, ItemStack::empty());
                changed = true;
            } else if current.count <= current.max_stack_size() && current.can_stack_with(&left) {
                let moved = (left.max_stack_size() - current.count).min(left.count);
                current.count += moved;
                left.count -= moved;
                changed = true;
            }
        }
        if changed {
            tracked.push(stack.clone());
        }
    }
    held.store();
    Ok(tracked)
}

/// `LootCommand.blockReplace` and `entityReplace`: `count` slots from `first` on get one stack
/// each, and nothing once the stacks run out. Returns what was put into slots.
pub(super) fn replace_loot(
    source: &Source,
    target: &SlotTarget,
    first: i32,
    count: usize,
    stacks: &[ItemStack],
) -> Result<Vec<ItemStack>, CommandError> {
    let stack = |i: usize| stacks.get(i).cloned().unwrap_or_else(ItemStack::empty);
    let mut tracked = Vec::new();
    match target {
        SlotTarget::Block(pos) => {
            let mut held =
                BlockContainer::at(source, *pos, "commands.item.target.not_a_container")?;
            let Some(start) = usize::try_from(first)
                .ok()
                .filter(|slot| *slot < held.items.len())
            else {
                return fail("commands.item.target.no_such_slot", &[&first.to_string()]);
            };
            for i in 0..count.min(held.items.len() - start) {
                let stack = stack(i);
                if held.may_place(start + i, &stack) {
                    held.items[start + i] = stack.clone();
                    tracked.push(stack);
                }
            }
            held.store();
        }
        SlotTarget::Entities(entities) => {
            // No entity has a slot numbered 1000 or more.
            let writes: Vec<(i32, ItemStack)> = (first..1000)
                .take(count)
                .enumerate()
                .map(|(i, id)| (id, stack(i)))
                .collect();
            for entity in entities {
                let taken = write_entity(source, entity, &writes)?;
                let kept = writes.iter().zip(taken).filter(|(_, taken)| *taken);
                tracked.extend(kept.map(|((_, stack), _)| stack.clone()));
            }
        }
    }
    Ok(tracked)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stack(item: u16, count: i32) -> ItemStack {
        ItemStack::with_count(item, count)
    }

    #[test]
    fn a_container_has_the_named_slots_it_is_large_enough_for() {
        assert_eq!(block_slots("container.*", 5).unwrap().len(), 5);
        assert_eq!(block_slots("hotbar.0", 27), Some(vec![0]));
        assert_eq!(block_slots("container.27", 27), Some(vec![]));
        assert_eq!(block_slots("container.99", 27), None);
    }

    #[test]
    fn container_writes_follow_the_mode() {
        // Semantics read from vanilla 26.3 `ItemCommands` (ItemProvider.of / cycle / orElseProvide).
        let stone = ferrite_item::item_id("minecraft:stone").unwrap();
        let dirt = ferrite_item::item_id("minecraft:dirt").unwrap();
        let blank = || {
            let mut items = vec![ItemStack::empty(); 4];
            items[1] = stack(dirt, 5);
            items
        };
        // Fill cycles over every selected slot, occupied or not.
        let mut items = blank();
        let set = write_container(&mut items, &[0, 1, 2], SlotMode::Fill, &[stack(stone, 1)]);
        assert_eq!(set, 3);
        assert!(items[..3].iter().all(|s| s.item == stone));
        assert!(
            items[3].is_empty(),
            "slots outside the selection are untouched"
        );
        let mut items = blank();
        write_container(
            &mut items,
            &[0, 1, 2],
            SlotMode::Fill,
            &[stack(stone, 1), stack(dirt, 2)],
        );
        assert_eq!(
            (items[0].item, items[1].item, items[2].item),
            (stone, dirt, stone),
            "two stacks alternate"
        );
        // Replace walks the stacks in order; a single stack reaches the first slot only.
        let mut items = blank();
        let set = write_container(
            &mut items,
            &[0, 1, 2],
            SlotMode::Replace,
            &[stack(stone, 3)],
        );
        assert_eq!(set, 1);
        assert_eq!(items[0], stack(stone, 3));
        assert_eq!(
            items[1],
            stack(dirt, 5),
            "left alone once the stacks run out"
        );
        let mut items = blank();
        let set = write_container(
            &mut items,
            &[0, 1, 2],
            SlotMode::Replace,
            &[stack(dirt, 2), stack(dirt, 3)],
        );
        assert_eq!(set, 2);
        assert!(items[2].is_empty());
        // The count is the slots set, even when the stack was already there.
        let mut items = blank();
        assert_eq!(
            write_container(&mut items, &[1], SlotMode::Replace, &[stack(dirt, 5)]),
            1
        );
        // Override clears the slots after the last stack.
        let mut items = blank();
        write_container(
            &mut items,
            &[0, 1, 2],
            SlotMode::Override,
            &[stack(stone, 2)],
        );
        assert_eq!(items[0], stack(stone, 2));
        assert!(items[1].is_empty() && items[2].is_empty());
    }

    #[test]
    fn a_modifier_leaves_empty_slots_empty() {
        let stone = ferrite_item::item_id("minecraft:stone").unwrap();
        let modifier = super::super::item_modifier::ItemModifier::parse(
            r#"{"function":"set_count","count":5}"#,
        )
        .unwrap();
        let before = vec![
            stack(stone, 1),
            ItemStack::empty(),
            stack(stone, 5),
            stack(stone, 2),
        ];
        let five = stack(stone, 5);
        assert_eq!(
            modified(before, Some(&modifier)),
            vec![five.clone(), ItemStack::empty(), five.clone(), five]
        );
    }
}
