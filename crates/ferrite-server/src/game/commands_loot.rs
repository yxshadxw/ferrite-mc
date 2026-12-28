//! `/loot`: rolls a vanilla loot table and hands the result to players.
//!
//! Sources `loot`, `fish` and `mine` roll the extracted tables (`mine` reads the block at the
//! position). `mainhand`/`offhand` use the player's scanned held stack, including its
//! enchantments; an explicit item argument is used as written. `kill` needs the target's entity
//! type. Targets other than `give` (`insert`, `replace`, `spawn`) write through the shared slot
//! and item-entity paths.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Mutex;

use ferrite_command::{
    ArgumentType, ArgumentValue, CommandContext, CommandDispatcher, CommandError, NodeBuilder,
    argument, literal,
};
use ferrite_item::{Component, component_ids};
use ferrite_loot::{LootContext, LootTable};
use uuid::Uuid;

use super::commands::{
    Action, Feedback, SlotTarget, Source, failure, resolved_targets, send, stack_name,
};
use super::commands::{missing_element, unreadable_element};

/// A held item's loot-relevant data, refreshed by the region inventory scan.
#[derive(Debug, Clone, Default)]
pub struct HeldTool {
    pub item: String,
    /// The item's custom name as plain text, for the `.item` death messages.
    pub custom_name: Option<String>,
    pub tool_enchantments: BTreeMap<String, i32>,
    pub fortune: i32,
    pub looting: i32,
}

impl HeldTool {
    pub fn from_stack(stack: &ferrite_item::ItemStack) -> Option<Self> {
        if stack.is_empty() {
            return None;
        }
        let item = ferrite_item::item_name(stack.item)?.to_owned();
        let mut tool_enchantments = BTreeMap::new();
        let (mut fortune, mut looting) = (0, 0);
        if let Some(Component::Enchantments(enchantments)) =
            stack.components.get(component_ids::ENCHANTMENTS)
        {
            for (name, level) in &enchantments.levels {
                tool_enchantments.insert(name.clone(), *level);
            }
            fortune = enchantments.level("minecraft:fortune").unwrap_or(0);
            looting = enchantments.level("minecraft:looting").unwrap_or(0);
        }
        let custom_name = stack
            .components
            .get(component_ids::CUSTOM_NAME)
            .and_then(|name| name.to_nbt().ok())
            .and_then(|tag| super::damage_source::plain_text(&tag));
        Some(Self {
            item,
            custom_name,
            tool_enchantments,
            fortune,
            looting,
        })
    }

    fn apply(&self, context: &mut LootContext) {
        context.tool = Some(self.item.clone());
        context.tool_enchantments = self.tool_enchantments.clone();
        context.fortune = self.fortune;
        context.looting = self.looting;
    }
}

/// Mainhand/offhand tools per player, published by [`Command::ScanInventory`].
pub static HELD_TOOLS: Mutex<BTreeMap<Uuid, [Option<HeldTool>; 2]>> = Mutex::new(BTreeMap::new());

/// The display name (`[Name]`) of the custom-named item a player holds in the main hand, which
/// switches a death message to its `.item` variant.
pub fn held_weapon_name(player: Uuid) -> Option<String> {
    HELD_TOOLS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&player)
        .and_then(|hands| hands[0].as_ref())
        .and_then(|held| held.custom_name.as_ref())
        .map(|name| format!("[{name}]"))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    None,
    Mainhand,
    Offhand,
    Item,
}

/// The tool a `mine`/`fish` command rolls with (vanilla passes `ItemStack.EMPTY` without one).
///
/// `mainhand`/`offhand` read the source entity's held stack and fail with
/// `commands.drop.no_held_items` when the source is not an entity that can hold items (the
/// console, a command block). An item argument is parsed with its component patch, so
/// `diamond_pickaxe[enchantments={...}]` carries its silk touch or fortune into the context.
fn tool_context(
    ctx: &CommandContext<Source>,
    tool: Tool,
    context: &mut LootContext,
) -> Result<(), CommandError> {
    let source = ctx.source();
    let held = match tool {
        Tool::None => None,
        Tool::Item => {
            let raw = ctx.string("tool").unwrap_or_default();
            let stack = super::commands_item::stack_for(raw, 1)?;
            HeldTool::from_stack(&stack)
        }
        Tool::Mainhand | Tool::Offhand => {
            let uuid =
                (source.uuid).ok_or_else(|| failure("permissions.requires.entity", Vec::new()))?;
            let off_hand = tool == Tool::Offhand;
            let entity = {
                let state = source.state.lock().unwrap();
                let entities = state.entities.lock().unwrap();
                let player = state.players.iter().any(|player| player.uuid == uuid);
                (entities.get(uuid).filter(|_| !player))
                    .and_then(|entity| Some((entity.kind, entities.nbt_of(uuid)?)))
            };
            match entity {
                Some((kind, nbt)) => {
                    let key = ferrite_data::entity_props::get(kind).key;
                    let hand = if off_hand { "offhand" } else { "mainhand" };
                    let slot = super::entity_slots::single(&format!("weapon.{hand}"));
                    let stack = slot.and_then(|slot| super::entity_slots::get(key, &nbt, slot));
                    let stack =
                        stack.ok_or_else(|| failure("commands.drop.no_held_items", Vec::new()))?;
                    HeldTool::from_stack(&stack)
                }
                None => HELD_TOOLS
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(&uuid)
                    .and_then(|hands| hands[usize::from(off_hand)].clone()),
            }
        }
    };
    if let Some(held) = held {
        held.apply(context);
    }
    Ok(())
}

fn block_pos_of(ctx: &CommandContext<Source>) -> Result<[i32; 3], CommandError> {
    let Some(ArgumentValue::BlockPos(coords)) = ctx.argument("pos") else {
        return Err(CommandError::failed("missing pos"));
    };
    let source = ctx.source();
    let origin = super::commands_world::Origin {
        pos: source.origin,
        yaw: source.yaw,
        pitch: source.pitch,
    };
    Ok(super::commands_world::resolve(coords, &origin))
}

/// Vanilla `LootCommand.dropBlockLoot`: the block state at the position and its block entity,
/// plus the tool.
fn block_context(ctx: &CommandContext<Source>, tool: Tool) -> Result<LootContext, CommandError> {
    let [x, y, z] = block_pos_of(ctx)?;
    let source = ctx.source();
    let mut context = LootContext {
        origin: Some([f64::from(x) + 0.5, f64::from(y) + 0.5, f64::from(z) + 0.5]),
        host: Some(super::drops::ServerLootHost::with_world(
            source.block_world().cloned(),
        )),
        ..LootContext::default()
    };
    if let Some((name, props)) = source
        .block_world()
        .and_then(|world| world.block(x, y, z))
        .and_then(|state| u16::try_from(state).ok())
        .and_then(ferrite_data::blocks::state)
    {
        context.block = Some(name.to_owned());
        context.block_state = props
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        // A shulker box keeps its contents, name and lock on the dropped item, like breaking it.
        if name.ends_with("shulker_box")
            && let Some(entity) = source
                .block_world()
                .and_then(|world| world.block_entity(x, y, z))
        {
            context.block_entity_components = super::shulker::collect_components(&entity.data).0;
        }
    }
    tool_context(ctx, tool, &mut context)?;
    Ok(context)
}

/// Vanilla `LootCommand.dropFishingLoot`: origin and tool only, no block.
fn fishing_context(ctx: &CommandContext<Source>, tool: Tool) -> Result<LootContext, CommandError> {
    let [x, y, z] = block_pos_of(ctx)?;
    // The command sets no luck: vanilla `LootParams` defaults it to 0, so Luck of the Sea on the
    // tool does not apply to `/loot fish`.
    let mut context = LootContext {
        origin: Some([f64::from(x) + 0.5, f64::from(y) + 0.5, f64::from(z) + 0.5]),
        host: Some(super::drops::ServerLootHost::with_world(
            ctx.source().block_world().cloned(),
        )),
        ..LootContext::default()
    };
    tool_context(ctx, tool, &mut context)?;
    Ok(context)
}

/// The loot facts of the entity `/loot kill` targets, read from its save data.
fn target_facts(entity_type: &str, nbt: &ferrite_nbt::Compound) -> ferrite_loot::EntityFacts {
    use ferrite_nbt::Tag;
    let number = |name: &str| match nbt.get(name) {
        Some(Tag::Byte(n)) => Some(i64::from(*n)),
        Some(Tag::Short(n)) => Some(i64::from(*n)),
        Some(Tag::Int(n)) => Some(i64::from(*n)),
        _ => None,
    };
    let mut properties = Vec::new();
    match entity_type {
        "minecraft:sheep" => {
            let color = (number("Color").unwrap_or(0) & 15) as u8;
            let sheared = number("Sheared").unwrap_or(0) != 0;
            properties = vec![
                (
                    "components/minecraft:sheep/color".to_owned(),
                    ferrite_entity::sheep::color_name(color).to_owned(),
                ),
                (
                    "type_specific/sheep/sheared".to_owned(),
                    sheared.to_string(),
                ),
            ];
        }
        "minecraft:slime" | "minecraft:magma_cube" => {
            let size = number("Size").unwrap_or(0).saturating_add(1).clamp(1, 127);
            properties = super::drops::cube_mob_properties(size as u8);
        }
        "minecraft:pillager" => {
            let captain = number("PatrolLeader").unwrap_or(0) != 0;
            properties = super::drops::raider_properties(captain);
        }
        _ => {}
    }
    ferrite_loot::EntityFacts {
        entity_type: entity_type.to_owned(),
        on_fire: number("Fire").unwrap_or(0) > 0,
        baby: number("Age").is_some_and(|age| age < 0),
        properties: properties.into_iter().collect(),
        ..Default::default()
    }
}

/// Vanilla `LootCommand.dropKillLoot`: the command source's entity is the attacker and the
/// damage is magic. A player source sets `LAST_DAMAGE_PLAYER` (so `killed_by_player`
/// conditions pass) and its main-hand looting level feeds `enchanted_count_increase`.
fn kill_context(source: &Source, this_entity: ferrite_loot::EntityFacts) -> LootContext {
    let mut context = LootContext {
        origin: Some(source.origin),
        host: Some(super::drops::default_host()),
        this_entity: Some(this_entity),
        damage_source: Some(ferrite_loot::DamageFacts {
            damage_type: "minecraft:magic".to_owned(),
            source_entity: None,
            direct_entity: None,
        }),
        ..LootContext::default()
    };
    let Some(uuid) = source.uuid else {
        return context;
    };
    let (is_player, mob) = {
        let Ok(state) = source.state.lock() else {
            return context;
        };
        let is_player = state.players.iter().any(|player| player.uuid == uuid);
        let entities = state.entities.lock().unwrap_or_else(|e| e.into_inner());
        let mob = (entities.get(uuid).filter(|_| !is_player)).map(|entity| entity.kind);
        (is_player, mob)
    };
    let attacker = if is_player {
        context.killed_by_player = true;
        let held = HELD_TOOLS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&uuid)
            .and_then(|hands| hands[0].clone());
        if let Some(held) = &held {
            context.looting = held.looting;
        }
        ferrite_loot::EntityFacts {
            entity_type: "minecraft:player".to_owned(),
            mainhand: held.map(|held| (held.item, held.tool_enchantments)),
            ..Default::default()
        }
    } else {
        let Some(kind) = mob else {
            return context;
        };
        ferrite_loot::EntityFacts {
            entity_type: ferrite_data::entity_props::get(kind).key.to_owned(),
            ..Default::default()
        }
    };
    if let Some(damage) = &mut context.damage_source {
        damage.source_entity = Some(attacker.clone());
        damage.direct_entity = Some(attacker);
    }
    context
}

#[derive(Clone, Copy)]
enum From {
    Loot,
    Fish(Tool),
    Mine(Tool),
    Kill,
}

impl From {
    fn with_tool(self, tool: Tool) -> Self {
        match self {
            Self::Fish(_) => Self::Fish(tool),
            Self::Mine(_) => Self::Mine(tool),
            other => other,
        }
    }
}

/// A rolled table: the stacks (split at the item's stack size) and the table they came from.
struct Rolled {
    stacks: Vec<ferrite_item::ItemStack>,
    /// The table named in the success message (vanilla `RESPONSE_WITH_LOOT_TABLE`); `loot` and
    /// `fish` use the plain message.
    table: Option<String>,
}

/// The table the argument `loot_table` names or spells out.
fn table(ctx: &CommandContext<Source>) -> Result<Cow<'static, LootTable>, CommandError> {
    const NAME: &str = "loot_table";
    let raw = ctx.string(NAME).unwrap_or_default();
    let missing = || missing_element(ctx, NAME, "minecraft:loot_table");
    let tables = super::drops::tables().ok_or_else(missing)?;
    if !raw.starts_with(['{', '[']) {
        return tables.get(raw).map(Cow::Borrowed).ok_or_else(missing);
    }
    let bad = |reason: &str| unreadable_element(ctx, NAME, reason);
    let value = ferrite_nbt::snbt::parse(raw).map_err(|error| bad(error.message()))?;
    let value = super::commands_late::tag_to_json(&value);
    let table = tables
        .parse_table(&value)
        .map_err(|error| bad(&error.to_string()))?;
    Ok(Cow::Owned(table))
}

/// An unknown table is told before anything else that is wrong.
fn known_table(ctx: &CommandContext<Source>) -> Result<(), CommandError> {
    match ctx.argument("loot_table") {
        Some(_) => table(ctx).map(|_| ()),
        None => Ok(()),
    }
}

fn roll(table: &LootTable, context: &LootContext) -> Vec<ferrite_item::ItemStack> {
    split_stacks(super::drops::roll_stacks_of(table, context))
}

/// Rolls `table`, keeping the components loot functions attached and splitting oversized stacks.
pub(super) fn roll_stacks(
    table: &str,
    context: &LootContext,
) -> Option<Vec<ferrite_item::ItemStack>> {
    Some(split_stacks(super::drops::roll_table_stacks(
        table, context,
    )?))
}

/// Rolled entries as item stacks of at most the item's stack size (vanilla's loot stack
/// splitter), carrying the components loot functions set. Empty and unknown entries are dropped.
fn split_stacks(rolled: Vec<ferrite_loot::LootStack>) -> Vec<ferrite_item::ItemStack> {
    let mut out = Vec::new();
    for entry in rolled.into_iter().filter(|entry| entry.count > 0) {
        let Some(item) = ferrite_item::item_id(&entry.item) else {
            continue;
        };
        let max = ferrite_item::item_defaults(item)
            .map_or(64, |d| d.max_stack_size)
            .max(1);
        let mut left = entry.count;
        while left > 0 {
            let take = left.min(max);
            let mut stack = ferrite_item::ItemStack::with_count(item, take);
            for (name, tag) in &entry.components {
                if let Some(id) = ferrite_item::component_id(name) {
                    stack.components.insert(id, Component::from_nbt(id, tag));
                }
            }
            out.push(stack);
            left -= take;
        }
    }
    out
}

/// What an advancement's `rewards.loot` table gives a player (vanilla `AdvancementRewards.grant`):
/// the stacks the table rolls under an empty context (the reward context only has the player and
/// their position), split at each item's stack size and carrying the components loot functions
/// set. An unknown table (or missing vanilla data) is an error naming the table.
///
/// The caller hands the stacks to the player; `/loot give` does the same through
/// `Action::LootGive`.
#[allow(dead_code)] // consumed by lane B (advancement rewards); tested here
pub fn roll_reward_table(table: &str) -> Result<Vec<ferrite_item::ItemStack>, String> {
    roll_stacks(table, &LootContext::default())
        .ok_or_else(|| Feedback::new("argument.id.unknown", vec![table.to_owned()]).text)
}

fn rolled(ctx: &CommandContext<Source>, from: From) -> Result<Rolled, CommandError> {
    match from {
        From::Loot => {
            let context = LootContext {
                origin: Some(ctx.source().origin),
                host: Some(super::drops::ServerLootHost::with_world(
                    ctx.source().block_world().cloned(),
                )),
                ..LootContext::default()
            };
            let stacks = roll(&*table(ctx)?, &context);
            Ok(Rolled {
                stacks,
                table: None,
            })
        }
        From::Fish(tool) => {
            let table = table(ctx)?;
            let context = fishing_context(ctx, tool)?;
            let stacks = roll(&table, &context);
            Ok(Rolled {
                stacks,
                table: None,
            })
        }
        From::Mine(tool) => {
            let context = block_context(ctx, tool)?;
            let Some(block) = context.block.clone() else {
                return Err(CommandError::failed(
                    Feedback::new("argument.pos.unloaded", vec![]).text,
                ));
            };
            let table = format!(
                "minecraft:blocks/{}",
                block.trim_start_matches("minecraft:")
            );
            let Some(stacks) = roll_stacks(&table, &context) else {
                return Err(CommandError::failed(
                    Feedback::new(
                        "commands.drop.no_loot_table.block",
                        vec![block_label(&block)],
                    )
                    .text,
                ));
            };
            Ok(Rolled {
                stacks,
                table: Some(table),
            })
        }
        From::Kill => {
            let target = super::commands::entity(ctx, "target")?;
            let source = ctx.source();
            let selected = {
                let state = source.state.lock().unwrap();
                super::selectors::resolve_selection(&state, &target, source.uuid, source.origin)?
            };
            let Some(first) = selected.first() else {
                return Err(CommandError::failed(
                    Feedback::new("argument.entity.notfound.entity", vec![]).text,
                ));
            };
            // Players and types without an `entities/<type>` table have no loot table.
            let no_table = || {
                CommandError::failed(
                    Feedback::new("commands.drop.no_loot_table", vec![first.name.clone()]).text,
                )
            };
            let Some(kind) = first.kind else {
                return Err(no_table());
            };
            let key = ferrite_data::entity_props::get(kind).key;
            let table = format!(
                "minecraft:entities/{}",
                key.trim_start_matches("minecraft:")
            );
            let entity_type = format!("minecraft:{}", key.trim_start_matches("minecraft:"));
            let nbt = {
                let state = source.state.lock().unwrap();
                let entities = state.entities.lock().unwrap();
                entities.nbt_of(first.uuid).unwrap_or_default()
            };
            let context = kill_context(source, target_facts(&entity_type, &nbt));
            let stacks = roll_stacks(&table, &context).ok_or_else(no_table)?;
            Ok(Rolled {
                stacks,
                table: Some(table),
            })
        }
    }
}

/// `Block %s` argument of the no-loot-table message: the block's id.
fn block_label(block: &str) -> String {
    block.to_owned()
}

/// Vanilla `RESPONSE_WITH(OUT)_LOOT_TABLE` (read from `LootCommand` and
/// `CommandResponseTracker`): every stack a target accepted is tracked once, one tracked stack
/// reads "Dropped 3 Stone" (its own count), anything else "Dropped N items" where N is the
/// number of tracked stacks, not the sum of their counts. A table adds "from loot table <id>".
pub fn success_feedback(
    tracked: &[ferrite_item::ItemStack],
    table: Option<&str>,
) -> (&'static str, Vec<String>) {
    let mut args = Vec::new();
    let key = match (tracked, table) {
        ([one], with_table) => {
            args.push(one.count.to_string());
            args.push(format!("[{}]", stack_name(one)));
            if with_table.is_some() {
                "commands.drop.success.single_with_table"
            } else {
                "commands.drop.success.single"
            }
        }
        (_, with_table) => {
            args.push(tracked.len().to_string());
            if with_table.is_some() {
                "commands.drop.success.multiple_with_table"
            } else {
                "commands.drop.success.multiple"
            }
        }
    };
    if let Some(table) = table {
        args.push(table.to_owned());
    }
    (key, args)
}

/// Answers with what the targets took; the result is how many stacks that were.
fn report(
    ctx: &CommandContext<Source>,
    tracked: &[ferrite_item::ItemStack],
    table: Option<&str>,
) -> Result<i32, CommandError> {
    let (key, args) = success_feedback(tracked, table);
    send(ctx.source(), Action::Feedback(Feedback::new(key, args)))?;
    Ok(i32::try_from(tracked.len()).unwrap_or(i32::MAX))
}

/// `LootCommand.playerGive`: a stack counts for each player who had room for some of it, and
/// what doesn't fit is lost.
fn give(ctx: &CommandContext<Source>, from: From) -> Result<i32, CommandError> {
    known_table(ctx)?;
    let targets = resolved_targets(ctx, "players")?;
    let Rolled { stacks, table } = rolled(ctx, from)?;
    let source = ctx.source();
    let mut tracked = Vec::new();
    for target in targets {
        let mut held = vec![ferrite_item::ItemStack::empty(); 36];
        for (slot, stack) in super::slot_ops::player_holds(source, target) {
            if let Some(held) = usize::try_from(slot).ok().and_then(|at| held.get_mut(at)) {
                *held = stack;
            }
        }
        let mut given = Vec::new();
        for stack in &stacks {
            let taken = add_to_inventory(&mut held, stack);
            if taken > 0 {
                tracked.push(stack.clone());
                given.push(stack.copy_with_count(taken));
            }
        }
        send(
            source,
            Action::LootGive {
                target,
                stacks: given,
            },
        )?;
    }
    report(ctx, &tracked, table.as_deref())
}

/// Adds as much of `stack` as fits into the 36 inventory slots and returns how much that was.
fn add_to_inventory(held: &mut [ferrite_item::ItemStack], stack: &ferrite_item::ItemStack) -> i32 {
    let max = stack.max_stack_size().max(1);
    let mut left = stack.count;
    for item in held.iter_mut() {
        if !item.is_empty() && item.can_stack_with(stack) && item.count < max {
            let moved = (max - item.count).min(left);
            item.count += moved;
            left -= moved;
        }
    }
    for item in held.iter_mut() {
        if left > 0 && item.is_empty() {
            let moved = max.min(left);
            *item = stack.copy_with_count(moved);
            left -= moved;
        }
    }
    stack.count - left
}

fn insert_loot(ctx: &CommandContext<Source>, from: From) -> Result<i32, CommandError> {
    known_table(ctx)?;
    let pos = super::commands_item::block_pos(ctx, "targetPos")?;
    let Rolled { stacks, table } = rolled(ctx, from)?;
    let tracked = super::slot_ops::insert_loot(ctx.source(), pos, &stacks)?;
    report(ctx, &tracked, table.as_deref())
}

fn spawn_loot(ctx: &CommandContext<Source>, from: From) -> Result<i32, CommandError> {
    known_table(ctx)?;
    let Some(ArgumentValue::Vec3(coords)) = ctx.argument("targetPos") else {
        return Err(CommandError::failed("Missing position"));
    };
    let Rolled { stacks, table } = rolled(ctx, from)?;
    let source = ctx.source();
    send(
        source,
        Action::DropItems {
            pos: source.locate(coords),
            dimension: source.dimension,
            stacks: stacks.clone(),
        },
    )?;
    report(ctx, &stacks, table.as_deref())
}

/// `replace`: `<slot> [<count>]` names `count` consecutive slots starting at `slot`; vanilla
/// defaults `count` to the number of rolled stacks, and slots past the stacks are emptied.
fn replace(ctx: &CommandContext<Source>, from: From, block: bool) -> Result<i32, CommandError> {
    known_table(ctx)?;
    let target = if block {
        SlotTarget::Block(super::commands_item::block_pos(ctx, "targetPos")?)
    } else {
        SlotTarget::Entities(super::commands_exec::resolve_in(ctx, "entities")?)
    };
    let slot = ctx.string("slot").unwrap_or_default();
    let first = super::entity_slots::single(slot)
        .ok_or_else(|| failure("slot.unknown", vec![slot.to_owned()]))?;
    let Rolled { stacks, table } = rolled(ctx, from)?;
    let count = ctx.integer("count").map_or(stacks.len(), |count| {
        usize::try_from(count).unwrap_or_default()
    });
    let tracked = super::slot_ops::replace_loot(ctx.source(), &target, first, count, &stacks)?;
    report(ctx, &tracked, table.as_deref())
}

/// The four sources under one parent; `run` handles the executes of each.
fn sources(
    run: impl Fn(
        From,
    ) -> Box<dyn Fn(&CommandContext<Source>) -> Result<i32, CommandError> + Send + Sync>
    + Copy,
) -> Vec<NodeBuilder<Source>> {
    let table = || argument::<Source>("loot_table", ArgumentType::opaque("minecraft:loot_table"));
    let pos = || argument::<Source>("pos", ArgumentType::BlockPos);
    let mine_tail = |from: From| {
        let f = run(from);
        let main = run(from.with_tool(Tool::Mainhand));
        let off = run(from.with_tool(Tool::Offhand));
        let item = run(from.with_tool(Tool::Item));
        pos()
            .executes(move |ctx| f(ctx))
            .then(literal::<Source>("mainhand").executes(move |ctx| main(ctx)))
            .then(literal::<Source>("offhand").executes(move |ctx| off(ctx)))
            .then(
                argument::<Source>("tool", ArgumentType::opaque("minecraft:item_stack"))
                    .executes(move |ctx| item(ctx)),
            )
    };
    vec![
        literal::<Source>("fish").then(table().then(mine_tail(From::Fish(Tool::None)))),
        literal::<Source>("kill").then(
            argument::<Source>("target", ArgumentType::entity()).executes({
                let f = run(From::Kill);
                move |ctx| f(ctx)
            }),
        ),
        literal::<Source>("loot").then(table().executes({
            let f = run(From::Loot);
            move |ctx| f(ctx)
        })),
        literal::<Source>("mine").then(mine_tail(From::Mine(Tool::None))),
    ]
}

fn loot_tree() -> NodeBuilder<Source> {
    let mut give_node = literal::<Source>("give");
    let mut players = argument::<Source>("players", ArgumentType::players());
    for node in sources(|from| Box::new(move |ctx| give(ctx, from))) {
        players = players.then(node);
    }
    give_node = give_node.then(players);

    let mut insert = argument::<Source>("targetPos", ArgumentType::BlockPos);
    for node in sources(|from| Box::new(move |ctx| insert_loot(ctx, from))) {
        insert = insert.then(node);
    }
    let mut spawn = argument::<Source>("targetPos", ArgumentType::Vec3);
    for node in sources(|from| Box::new(move |ctx| spawn_loot(ctx, from))) {
        spawn = spawn.then(node);
    }
    let slot_sources = |block: bool| {
        let mut slot = argument::<Source>("slot", ArgumentType::opaque("minecraft:item_slot"));
        let mut counted = argument::<Source>("count", ArgumentType::integer_range(0, i32::MAX));
        for node in sources(|from| Box::new(move |ctx| replace(ctx, from, block))) {
            counted = counted.then(node);
        }
        slot = slot.then(counted);
        for node in sources(|from| Box::new(move |ctx| replace(ctx, from, block))) {
            slot = slot.then(node);
        }
        slot
    };
    let replace =
        literal::<Source>("replace")
            .then(literal::<Source>("block").then(
                argument::<Source>("targetPos", ArgumentType::BlockPos).then(slot_sources(true)),
            ))
            .then(literal::<Source>("entity").then(
                argument::<Source>("entities", ArgumentType::entities()).then(slot_sources(false)),
            ));
    literal::<Source>("loot")
        .requires(|s| s.permission >= 2)
        .then(give_node)
        .then(literal::<Source>("insert").then(insert))
        .then(replace)
        .then(literal::<Source>("spawn").then(spawn))
}

pub fn register(tree: &mut CommandDispatcher<Source>) {
    tree.register(loot_tree());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::commands::{GameState, dispatcher};
    use std::sync::Arc;

    fn data() -> bool {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../vanilla/26.3/generated/data/minecraft/loot_table")
            .is_dir()
    }

    fn stack(name: &str, count: i32) -> ferrite_item::ItemStack {
        ferrite_item::ItemStack::with_count(ferrite_item::item_id(name).expect(name), count)
    }

    fn source(uuid: Option<Uuid>, state: Arc<Mutex<GameState>>) -> Source {
        let (actions, _) = tokio::sync::mpsc::unbounded_channel();
        Source {
            permission: 2,
            origin: [0.0, 64.0, 0.0],
            yaw: 0.0,
            pitch: 0.0,
            uuid,
            name: uuid.map(|_| "Alice".to_owned()),
            anchor: ferrite_command::EntityAnchor::Feet,
            dimension: crate::game::Dimension::Overworld,
            world: None,
            dimensions: None,
            admin: None,
            state,
            actions,
            tree: None,
            function_depth: 0,
            silent: false,
            editor: None,
        }
    }

    fn run(
        input: &str,
        uuid: Option<Uuid>,
        state: Arc<Mutex<GameState>>,
    ) -> (Result<i32, CommandError>, Vec<Action>) {
        let tree = Arc::new(dispatcher());
        let (actions, mut received) = tokio::sync::mpsc::unbounded_channel();
        let mut source = source(uuid, state);
        source.actions = actions;
        source.tree = Some(tree.clone());
        let result = tree.execute(input, source);
        (
            result,
            std::iter::from_fn(|| received.try_recv().ok()).collect(),
        )
    }

    #[test]
    fn held_tools_carry_the_item_and_its_loot_context() {
        assert!(HeldTool::from_stack(&ferrite_item::ItemStack::empty()).is_none());
        let stone =
            ferrite_item::ItemStack::new(ferrite_item::item_id("minecraft:stone").expect("stone"));
        let held = HeldTool::from_stack(&stone).expect("held stone");
        assert_eq!(held.item, "minecraft:stone");
        let mut context = LootContext::default();
        held.apply(&mut context);
        assert_eq!(context.tool.as_deref(), Some("minecraft:stone"));
        assert_eq!(context.fortune, 0);
    }

    #[test]
    fn success_messages_follow_vanilla_single_multiple_and_table_forms() {
        let (key, args) = success_feedback(&[stack("minecraft:stone", 3)], None);
        assert_eq!(key, "commands.drop.success.single");
        assert_eq!(args, ["3", "[Stone]"]);
        let (key, args) = success_feedback(
            &[stack("minecraft:stone", 3)],
            Some("minecraft:blocks/stone"),
        );
        assert_eq!(key, "commands.drop.success.single_with_table");
        assert_eq!(args, ["3", "[Stone]", "minecraft:blocks/stone"]);
        let two = [stack("minecraft:stone", 64), stack("minecraft:stone", 6)];
        let (key, args) = success_feedback(&two, None);
        assert_eq!(key, "commands.drop.success.multiple");
        assert_eq!(
            args,
            ["2"],
            "the number is the tracked stacks, not their counts"
        );
        let (key, args) = success_feedback(&[], Some("minecraft:entities/zombie"));
        assert_eq!(key, "commands.drop.success.multiple_with_table");
        assert_eq!(args, ["0", "minecraft:entities/zombie"]);
    }

    #[test]
    fn the_reward_table_hand_off_rolls_stacks_for_a_player() {
        let error = roll_reward_table("minecraft:nope/none").unwrap_err();
        assert!(error.contains("minecraft:nope/none"), "{error}");
        if !data() {
            return;
        }
        let stacks = roll_reward_table("minecraft:blocks/stone").unwrap();
        assert_eq!(stacks, vec![stack("minecraft:cobblestone", 1)]);
        // A bare id is namespaced like the command does.
        assert!(roll_reward_table("blocks/stone").is_ok());
    }

    #[test]
    fn an_item_tool_argument_keeps_its_enchantments() {
        let silk = crate::game::commands_item::stack_for(
            "minecraft:diamond_pickaxe[enchantments={\"minecraft:silk_touch\":1}]",
            1,
        )
        .unwrap();
        let held = HeldTool::from_stack(&silk).expect("held");
        assert_eq!(held.tool_enchantments.get("minecraft:silk_touch"), Some(&1));
        if !data() {
            return;
        }
        let mut with_silk = LootContext {
            block: Some("minecraft:stone".into()),
            ..LootContext::default()
        };
        held.apply(&mut with_silk);
        assert_eq!(
            roll_stacks("minecraft:blocks/stone", &with_silk).unwrap(),
            vec![stack("minecraft:stone", 1)],
            "silk touch drops the block itself"
        );
        let mut plain = LootContext::default();
        HeldTool::from_stack(&stack("minecraft:diamond_pickaxe", 1))
            .unwrap()
            .apply(&mut plain);
        assert_eq!(
            roll_stacks("minecraft:blocks/stone", &plain).unwrap(),
            vec![stack("minecraft:cobblestone", 1)]
        );
        // `mine` without a tool is an empty hand.
        assert_eq!(
            roll_stacks("minecraft:blocks/stone", &LootContext::default()).unwrap(),
            vec![stack("minecraft:cobblestone", 1)]
        );
    }

    #[test]
    fn kill_context_credits_a_player_source_with_its_looting_level() {
        let player = Uuid::from_u128(11);
        let state = Arc::new(Mutex::new(GameState::default()));
        state.lock().unwrap().join(player, "Alice".into(), 0, 20);
        let sword = ferrite_item::ItemStack::from_name("minecraft:diamond_sword").unwrap();
        let mut sword = sword;
        let looting = ferrite_item::component_id("enchantments").unwrap();
        let mut enchantments = ferrite_item::Enchantments::new();
        enchantments.set("minecraft:looting".to_owned(), 3);
        sword
            .components
            .insert(looting, Component::Enchantments(enchantments));
        HELD_TOOLS
            .lock()
            .unwrap()
            .insert(player, [HeldTool::from_stack(&sword), None]);
        let blaze = || target_facts("minecraft:blaze", &ferrite_nbt::Compound::default());
        let by_player = kill_context(&source(Some(player), state.clone()), blaze());
        assert!(by_player.killed_by_player);
        assert_eq!(by_player.looting, 3);
        // The console, or an entity that is not a player, kills without credit.
        let console = kill_context(&source(None, state.clone()), blaze());
        assert!(!console.killed_by_player);
        assert_eq!(console.looting, 0);
        let mob = kill_context(&source(Some(Uuid::from_u128(12)), state), blaze());
        assert!(!mob.killed_by_player);
    }

    #[test]
    fn kill_loot_reads_the_target_from_its_save_data() {
        let mut nbt = ferrite_nbt::Compound::default();
        nbt.insert("Color".into(), ferrite_nbt::Tag::Byte(4));
        nbt.insert("Fire".into(), ferrite_nbt::Tag::Short(20));
        let sheep = target_facts("minecraft:sheep", &nbt);
        assert!(sheep.on_fire && !sheep.baby);
        assert_eq!(
            sheep.properties["components/minecraft:sheep/color"],
            "yellow"
        );
        assert_eq!(sheep.properties["type_specific/sheep/sheared"], "false");
    }

    #[test]
    fn killed_by_player_pools_only_drop_for_a_player_source() {
        if !data() {
            return;
        }
        let credited = LootContext {
            killed_by_player: true,
            ..LootContext::default()
        };
        let mut rods = 0;
        for _ in 0..400 {
            assert!(
                roll_stacks("minecraft:entities/blaze", &LootContext::default())
                    .unwrap()
                    .is_empty(),
                "no credit, no blaze rod"
            );
            rods += roll_stacks("minecraft:entities/blaze", &credited)
                .unwrap()
                .iter()
                .map(|stack| stack.count)
                .sum::<i32>();
        }
        assert!(rods > 0, "a credited kill drops blaze rods");
    }

    #[test]
    fn oversized_rolls_are_split_at_the_stack_size() {
        let entry = |item: &str, count| ferrite_loot::LootStack {
            item: item.into(),
            count,
            components: BTreeMap::new(),
        };
        let out = split_stacks(vec![
            entry("minecraft:cobblestone", 150),
            entry("minecraft:stone", 0),
            entry("minecraft:nope", 5),
            entry("minecraft:ender_pearl", 20),
        ]);
        let shape: Vec<_> = out
            .iter()
            .map(|stack| (stack.name().unwrap(), stack.count))
            .collect();
        assert_eq!(
            shape,
            [
                ("minecraft:cobblestone", 64),
                ("minecraft:cobblestone", 64),
                ("minecraft:cobblestone", 22),
                ("minecraft:ender_pearl", 16),
                ("minecraft:ender_pearl", 4),
            ]
        );
    }

    #[test]
    fn give_hands_the_stacks_to_the_player_and_returns_their_total() {
        if !data() {
            return;
        }
        let player = Uuid::from_u128(21);
        let state = Arc::new(Mutex::new(GameState::default()));
        state.lock().unwrap().join(player, "Alice".into(), 0, 20);
        let (result, actions) = run(
            "loot give @s loot minecraft:blocks/stone",
            Some(player),
            state.clone(),
        );
        assert_eq!(result.unwrap(), 1);
        assert!(matches!(
            actions.as_slice(),
            [Action::LootGive { stacks, .. }, Action::Feedback(_)] if stacks == &vec![stack("minecraft:cobblestone", 1)]
        ));
        // Mainhand needs an entity source that can hold items.
        let error = run("loot give Alice mine 0 64 0 mainhand", None, state.clone())
            .0
            .unwrap_err()
            .to_string();
        assert!(error.contains("An entity is required"), "{error}");
        // A player with nothing selected still mines with an empty hand, then needs a loaded block.
        let error = run("loot give @s mine 0 64 0 mainhand", Some(player), state)
            .0
            .unwrap_err()
            .to_string();
        assert!(error.contains("not loaded"), "{error}");
    }
}
