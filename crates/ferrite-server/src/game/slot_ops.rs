//! Applying `/item` and `/loot` slot writes: reads the source stacks, then writes them into a
//! block container (through the chunk source) or a player's inventory (through the region that
//! owns the player).

use std::time::Duration;

use ferrite_item::ItemStack;

use super::CommandRuntime;
use super::block_container;
use super::commands::{SlotMode, SlotSource, SlotTarget};
use super::entity_slots;
use super::region::Command;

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

/// Adds `stack` to the container, merging into matching stacks first. Returns what did not fit.
pub fn insert_stack(items: &mut [ItemStack], mut stack: ItemStack) -> ItemStack {
    let max = stack.max_stack_size().max(1);
    for item in items.iter_mut() {
        if stack.is_empty() {
            break;
        }
        if !item.is_empty() && item.can_stack_with(&stack) && item.count < max {
            let moved = (max - item.count).min(stack.count);
            item.count += moved;
            stack.count -= moved;
        }
    }
    for item in items.iter_mut() {
        if stack.is_empty() {
            break;
        }
        if item.is_empty() {
            let moved = max.min(stack.count);
            *item = stack.copy_with_count(moved);
            stack.count -= moved;
        }
    }
    if stack.count <= 0 {
        ItemStack::empty()
    } else {
        stack
    }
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
            SlotMode::Insert => None,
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
fn modified(
    stacks: Vec<ItemStack>,
    modifier: Option<&super::item_modifier::ItemModifier>,
) -> Vec<ItemStack> {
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
fn shown(stack: &ItemStack) -> String {
    format!("[{}]", super::commands::stack_name(stack))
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

impl CommandRuntime<'_> {
    fn block_container_at(&self, pos: [i32; 3]) -> Option<(String, usize)> {
        let source = self.source.as_ref()?;
        let name = source
            .block(pos[0], pos[1], pos[2])
            .and_then(|state| u16::try_from(state).ok())
            .and_then(ferrite_data::blocks::state)
            .map(|(name, _)| name)?;
        let size = block_container::inventory_slots(name)?;
        let name = if name.contains(':') {
            name.to_owned()
        } else {
            format!("minecraft:{name}")
        };
        Some((name, size))
    }

    fn slot_stacks(&self, source: SlotSource) -> Result<Vec<ItemStack>, ()> {
        match source {
            SlotSource::Stacks(stacks) | SlotSource::Loot { stacks, .. } => Ok(stacks),
            SlotSource::FromBlock {
                pos,
                slots,
                modifier,
            } => {
                let Some((_, size)) = self.block_container_at(pos) else {
                    self.reply.key(
                        "commands.item.source.not_a_container",
                        &[
                            &pos[0].to_string(),
                            &pos[1].to_string(),
                            &pos[2].to_string(),
                        ],
                    );
                    return Err(());
                };
                let indexes = block_slots(&slots, size).unwrap_or_default();
                if indexes.is_empty() {
                    self.reply
                        .key("commands.item.source.no_such_slot", &[&slots]);
                    return Err(());
                }
                let items = block_container::load_slots(self.source.as_ref().unwrap(), pos, size);
                Ok(modified(
                    indexes.iter().map(|i| items[*i].clone()).collect(),
                    modifier.as_deref(),
                ))
            }
            SlotSource::FromEntity {
                target,
                slots,
                modifier,
            } => {
                let selected = self.selected(&target)?;
                let ids = entity_slots::ids(&slots).unwrap_or_default();
                let stacks: Vec<ItemStack> = selected
                    .iter()
                    .flat_map(|entity| self.read_entity(entity, &ids))
                    .map(|(_, stack)| stack)
                    .collect();
                if stacks.is_empty() {
                    self.reply
                        .key("commands.item.source.no_such_slot", &[&slots]);
                    return Err(());
                }
                Ok(modified(stacks, modifier.as_deref()))
            }
        }
    }

    fn selected(
        &self,
        target: &ferrite_command::arguments::EntityTarget,
    ) -> Result<Vec<super::selectors::SelectedEntity>, ()> {
        self.selection(target).map_err(|error| {
            self.reply.text(&error.to_string());
        })
    }

    fn entity_nbt(
        &self,
        entity: &super::selectors::SelectedEntity,
    ) -> Option<(&'static str, ferrite_nbt::Compound)> {
        let key = ferrite_data::entity_props::get(entity.kind?).key;
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let entities = state.entities.lock().unwrap_or_else(|e| e.into_inner());
        Some((key, entities.nbt_of(entity.uuid)?))
    }

    /// The stacks in those of the slots `ids` that `entity` has.
    fn read_entity(
        &self,
        entity: &super::selectors::SelectedEntity,
        ids: &[i32],
    ) -> Vec<(i32, ItemStack)> {
        if !entity.player {
            let Some((key, nbt)) = self.entity_nbt(entity) else {
                return Vec::new();
            };
            return ids
                .iter()
                .filter_map(|id| Some((*id, entity_slots::get(key, &nbt, *id)?)))
                .collect();
        }
        let ids: Vec<(i32, i16)> = ids
            .iter()
            .filter_map(|id| Some((*id, entity_slots::player_slot(*id)?)))
            .collect();
        let Some((_, mailbox, _)) = self.mailboxes.get(&entity.uuid) else {
            return Vec::new();
        };
        let (reply, received) = std::sync::mpsc::channel();
        mailbox
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(Command::ReadSlots {
                slots: ids.iter().map(|(_, slot)| *slot).collect(),
                reply,
            });
        received
            .recv_timeout(Duration::from_millis(1500))
            .map(|stacks| ids.iter().map(|(id, _)| *id).zip(stacks).collect())
            .unwrap_or_default()
    }

    /// Puts each stack into its slot of `entity`; which writes the entity took.
    fn write_entity(
        &self,
        entity: &super::selectors::SelectedEntity,
        writes: &[(i32, ItemStack)],
    ) -> Vec<bool> {
        if entity.player {
            let Some((_, mailbox, _)) = self.mailboxes.get(&entity.uuid) else {
                return vec![false; writes.len()];
            };
            let mut taken = Vec::new();
            let accepted = writes
                .iter()
                .filter_map(|(id, stack)| {
                    let slot = entity_slots::player_slot(*id)
                        .filter(|_| entity_slots::player_accepts(*id, stack));
                    taken.push(slot.is_some());
                    entity_slots::note(entity.uuid, slot?, stack);
                    Some((slot?, stack.clone()))
                })
                .collect();
            mailbox
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push_back(Command::ItemSlots(accepted));
            return taken;
        }
        let Some((key, mut nbt)) = self.entity_nbt(entity) else {
            return vec![false; writes.len()];
        };
        let taken: Vec<bool> = writes
            .iter()
            .map(|(id, stack)| entity_slots::set(key, &mut nbt, *id, stack))
            .collect();
        if taken.contains(&true) {
            self.state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .entities
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .set_nbt(entity.uuid, nbt.clone());
            self.write_entity_nbt(entity.uuid, entity.pos, entity.dimension, nbt);
        }
        taken
    }

    fn no_changes(&self, known: Option<&ItemStack>) {
        match known {
            Some(stack) => self
                .reply
                .key("commands.item.target.failed.known_item", &[&shown(stack)]),
            None => self.reply.key("commands.item.target.failed", &[]),
        }
    }

    /// `/item modify`: runs `modifier` over every occupied slot the target has.
    pub(super) fn run_modify(
        &mut self,
        target: SlotTarget,
        slots: String,
        modifier: &super::item_modifier::ItemModifier,
    ) {
        let ids = entity_slots::ids(&slots).unwrap_or_default();
        match target {
            SlotTarget::Block(pos) => {
                let (x, y, z) = (pos[0].to_string(), pos[1].to_string(), pos[2].to_string());
                let Some((name, size)) = self.block_container_at(pos) else {
                    self.reply
                        .key("commands.item.target.not_a_container", &[&x, &y, &z]);
                    return;
                };
                let source = self.source.clone().unwrap();
                let mut items = block_container::load_slots(&source, pos, size);
                let occupied: Vec<usize> = block_slots(&slots, size)
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|slot| !items[*slot].is_empty())
                    .collect();
                if occupied.is_empty() {
                    self.reply
                        .key("commands.item.target.no_such_slot", &[&slots]);
                    return;
                }
                let before = occupied.iter().map(|slot| items[*slot].clone()).collect();
                for (slot, stack) in occupied.iter().zip(modified(before, Some(modifier))) {
                    items[*slot] = stack;
                }
                block_container::store_slots(&source, pos, &name, &items);
                self.reply.key(
                    "commands.item.block.modify.success",
                    &[&occupied.len().to_string(), &x, &y, &z],
                );
            }
            SlotTarget::Entities(target) => {
                let Ok(selected) = self.selected(&target) else {
                    return;
                };
                let (mut chosen, mut tracker) = (0, Tracker::default());
                for entity in &selected {
                    let (at, before): (Vec<i32>, Vec<ItemStack>) = self
                        .read_entity(entity, &ids)
                        .into_iter()
                        .filter(|(_, stack)| !stack.is_empty())
                        .unzip();
                    chosen += at.len();
                    let after = modified(before, Some(modifier));
                    let writes: Vec<_> = at.into_iter().zip(after).collect();
                    let taken = self.write_entity(entity, &writes);
                    tracker.track(&entity.name, taken.iter().filter(|t| **t).count());
                }
                if chosen == 0 {
                    self.reply
                        .key("commands.item.target.no_such_slot", &[&slots]);
                    return;
                }
                match tracker.reached {
                    0 => self.no_changes(None),
                    1 => self.reply.key(
                        "commands.item.entity.modify.success.single",
                        &[&tracker.total.to_string(), &tracker.last],
                    ),
                    reached => self.reply.key(
                        "commands.item.entity.modify.success.multiple",
                        &[&reached.to_string()],
                    ),
                }
            }
        }
    }

    /// `/loot insert` and `/loot replace` (vanilla `LootCommand.blockDistribute`,
    /// `blockReplace`, `entityReplace` and `setSlots`): every stack a slot or container accepted
    /// is tracked once, and the answer is the `commands.drop.success.*` message for the tracked
    /// stacks, so a full container reports "Dropped 0 items" instead of failing.
    fn run_loot_slots(
        &mut self,
        mode: SlotMode,
        target: SlotTarget,
        first_slot: &str,
        stacks: Vec<ItemStack>,
        table: Option<String>,
        count: Option<i32>,
    ) {
        let count = count.unwrap_or_else(|| i32::try_from(stacks.len()).unwrap_or(i32::MAX));
        let mut tracked: Vec<ItemStack> = Vec::new();
        match target {
            SlotTarget::Block(pos) => {
                let (x, y, z) = (pos[0].to_string(), pos[1].to_string(), pos[2].to_string());
                let Some((name, size)) = self.block_container_at(pos) else {
                    self.reply
                        .key("commands.item.target.not_a_container", &[&x, &y, &z]);
                    return;
                };
                let source = self.source.clone().unwrap();
                let mut items = block_container::load_slots(&source, pos, size);
                if mode == SlotMode::Insert {
                    for stack in &stacks {
                        let left = insert_stack(&mut items, stack.clone());
                        if left.count < stack.count {
                            tracked.push(stack.clone());
                        }
                    }
                } else {
                    let first = entity_slots::single(first_slot).unwrap_or(-1);
                    let Some(start) = usize::try_from(first).ok().filter(|slot| *slot < size)
                    else {
                        self.reply
                            .key("commands.item.target.no_such_slot", &[&first.to_string()]);
                        return;
                    };
                    for offset in 0..usize::try_from(count).unwrap_or(0) {
                        let Some(slot) = items.get_mut(start + offset) else {
                            break;
                        };
                        let stack = stacks.get(offset).cloned().unwrap_or_else(ItemStack::empty);
                        *slot = stack.clone();
                        tracked.push(stack);
                    }
                }
                if !tracked.is_empty() {
                    block_container::store_slots(&source, pos, &name, &items);
                }
            }
            SlotTarget::Entities(target) => {
                let Ok(selected) = self.selected(&target) else {
                    return;
                };
                let Some(start) = entity_slots::single(first_slot) else {
                    self.reply
                        .key("commands.item.target.no_such_slot", &[first_slot]);
                    return;
                };
                let writes: Vec<(i32, ItemStack)> = (0..count)
                    .map(|offset| {
                        let stack = usize::try_from(offset).ok().and_then(|i| stacks.get(i));
                        let stack = stack.cloned().unwrap_or_else(ItemStack::empty);
                        (start.saturating_add(offset), stack)
                    })
                    .take_while(|(id, _)| *id < 1000)
                    .collect();
                for entity in &selected {
                    let taken = self.write_entity(entity, &writes);
                    let kept = writes.iter().zip(taken).filter(|(_, taken)| *taken);
                    tracked.extend(kept.map(|((_, stack), _)| stack.clone()));
                }
            }
        }
        let (key, args) = super::commands_loot::success_feedback(&tracked, table.as_deref());
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        self.reply.key(key, &args);
    }

    pub(super) fn run_slots(
        &mut self,
        mode: SlotMode,
        target: SlotTarget,
        slots: String,
        source: SlotSource,
    ) {
        if let SlotSource::Loot {
            stacks,
            table,
            count,
        } = source
        {
            self.run_loot_slots(mode, target, &slots, stacks, table, count);
            return;
        }
        let known = match &source {
            SlotSource::Stacks(stacks) => stacks.first().cloned(),
            _ => None,
        };
        let Ok(stacks) = self.slot_stacks(source) else {
            return;
        };
        match target {
            SlotTarget::Block(pos) => {
                let (x, y, z) = (pos[0].to_string(), pos[1].to_string(), pos[2].to_string());
                let Some((name, size)) = self.block_container_at(pos) else {
                    self.reply
                        .key("commands.item.target.not_a_container", &[&x, &y, &z]);
                    return;
                };
                let source = self.source.clone().unwrap();
                let mut items = block_container::load_slots(&source, pos, size);
                if mode == SlotMode::Insert {
                    for stack in stacks.iter().cloned() {
                        let left = insert_stack(&mut items, stack);
                        if !left.is_empty() {
                            self.reply.key("commands.item.target.failed", &[]);
                            return;
                        }
                    }
                    block_container::store_slots(&source, pos, &name, &items);
                    let total: i32 = stacks.iter().map(|s| s.count).sum();
                    self.reply
                        .key("commands.drop.success.multiple", &[&total.to_string()]);
                    return;
                }
                let indexes = block_slots(&slots, size).unwrap_or_default();
                if indexes.is_empty() {
                    self.reply
                        .key("commands.item.target.no_such_slot", &[&slots]);
                    return;
                }
                let set = write_container(&mut items, &indexes, mode, &stacks).to_string();
                block_container::store_slots(&source, pos, &name, &items);
                match &known {
                    Some(stack) => self.reply.key(
                        "commands.item.block.replace.success.known_item",
                        &[&set, &x, &y, &z, &shown(stack)],
                    ),
                    None => self
                        .reply
                        .key("commands.item.block.replace.success", &[&set, &x, &y, &z]),
                }
            }
            SlotTarget::Entities(target) => {
                let Ok(selected) = self.selected(&target) else {
                    return;
                };
                let ids = entity_slots::ids(&slots).unwrap_or_default();
                let (mut chosen, mut tracker) = (0, Tracker::default());
                for entity in &selected {
                    let has: Vec<i32> = if entity.player {
                        let has = |id: &i32| entity_slots::player_slot(*id).is_some();
                        ids.iter().copied().filter(has).collect()
                    } else {
                        let has = self.read_entity(entity, &ids);
                        has.into_iter().map(|(id, _)| id).collect()
                    };
                    let given = distribute(mode, &stacks, has.len());
                    let writes: Vec<(i32, ItemStack)> = has
                        .into_iter()
                        .zip(given)
                        .filter_map(|(id, stack)| Some((id, stack?)))
                        .collect();
                    chosen += writes.len();
                    let taken = self.write_entity(entity, &writes);
                    tracker.track(&entity.name, taken.iter().filter(|t| **t).count());
                }
                if chosen == 0 {
                    self.reply
                        .key("commands.item.target.no_such_slot", &[&slots]);
                    return;
                }
                let total = tracker.total.to_string();
                let reached = tracker.reached.to_string();
                match (tracker.reached, &known) {
                    (0, known) => self.no_changes(known.as_ref()),
                    (1, Some(stack)) => self.reply.key(
                        "commands.item.entity.replace.success.single.known_item",
                        &[&total, &tracker.last, &shown(stack)],
                    ),
                    (1, None) => self.reply.key(
                        "commands.item.entity.replace.success.single",
                        &[&total, &tracker.last],
                    ),
                    (_, Some(stack)) => self.reply.key(
                        "commands.item.entity.replace.success.multiple.known_item",
                        &[&reached, &shown(stack)],
                    ),
                    (_, None) => self
                        .reply
                        .key("commands.item.entity.replace.success.multiple", &[&reached]),
                }
            }
        }
    }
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

    #[test]
    fn insert_merges_then_uses_empty_slots_and_reports_leftovers() {
        let stone = ferrite_item::item_id("minecraft:stone").unwrap();
        let mut items = vec![ItemStack::empty(); 2];
        items[0] = stack(stone, 60);
        assert!(insert_stack(&mut items, stack(stone, 10)).is_empty());
        assert_eq!(items[0].count, 64);
        assert_eq!(items[1].count, 6);
        let left = insert_stack(&mut items, stack(stone, 200));
        assert_eq!(left.count, 142);
    }
}
