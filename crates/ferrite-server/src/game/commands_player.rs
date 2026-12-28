//! `/clear`, `/give` and `/experience`: they answer from what the players' regions last told,
//! and the regions make the change soon after.

use super::commands::{Action, Feedback, Source, XpOperation, XpUnit, failure, send};
use super::commands_exec::{EntityView, resolve_in};
use super::item_match;
use super::player_xp::Experience;
use super::{entity_slots, slot_ops};
use ferrite_command::{ArgumentType, CommandContext, CommandError, NodeBuilder, argument, literal};
use ferrite_inventory::{PlayerInventory, SIZE};
use ferrite_item::ItemStack;
use uuid::Uuid;

type Answer = Result<i32, CommandError>;

pub fn register(tree: &mut ferrite_command::CommandDispatcher<Source>) {
    tree.register(clear_tree());
    tree.register(give_tree());
    let experience = tree.register(experience_tree());
    tree.register(
        literal::<Source>("xp")
            .requires(|source| source.permission >= 2)
            .redirect(experience),
    );
}

/// `CommandResponseTracker` with `ElementType.NON_ZERO`: names the only player something
/// happened to, or says how many there were. `args` gets the total and that.
fn told(
    source: &Source,
    reached: &[(&EntityView, i32)],
    [single, multiple]: [&'static str; 2],
    args: impl Fn(String, String) -> Vec<String>,
) -> Answer {
    let total = (reached.iter()).fold(0i32, |sum, (_, value)| sum.wrapping_add(*value));
    let hit: Vec<_> = reached.iter().filter(|(_, value)| *value != 0).collect();
    let (key, who) = match hit[..] {
        [(only, _)] => (single, super::names::shown(source, only)),
        _ => (multiple, hit.len().to_string()),
    };
    let feedback = Feedback::new(key, args(total.to_string(), who));
    send(source, Action::Feedback(feedback))?;
    Ok(total)
}

// ---------------------------------------------------------------------------------------------
// /clear
// ---------------------------------------------------------------------------------------------

fn clear_tree() -> NodeBuilder<Source> {
    literal::<Source>("clear")
        .requires(|source| source.permission >= 2)
        .executes(clear)
        .then(
            argument("targets", ArgumentType::players())
                .executes(clear)
                .then(
                    argument("item", ArgumentType::opaque("minecraft:item_predicate"))
                        .executes(clear)
                        .then(
                            argument("maxCount", ArgumentType::integer_range(0, i32::MAX))
                                .executes(clear),
                        ),
                ),
        )
}

/// The slots `Inventory.clearOrCountMatchingItems` goes through, in its order: the inventory with
/// what is worn, the crafting grid and the cursor.
pub(super) fn clearable_slots() -> impl Iterator<Item = i16> {
    (0..=40).chain(500..=503).chain(std::iter::once(499))
}

fn players(ctx: &CommandContext<Source>, name: &str) -> Result<Vec<EntityView>, CommandError> {
    resolve_in(ctx, name).map_err(super::commands::players_only)
}

fn clear(ctx: &CommandContext<Source>) -> Answer {
    let source = ctx.source();
    let targets = if ctx.argument("targets").is_some() {
        players(ctx, "targets")?
    } else {
        let myself = super::entity_ops::own_entity(source).ok();
        let myself = myself.filter(|entity| entity.player);
        vec![myself.ok_or_else(|| failure("permissions.requires.player", vec![]))?]
    };
    let item = ctx.string("item").unwrap_or("*").to_owned();
    let predicate = item_match::parse(&item);
    let wanted =
        |stack: &ItemStack| (predicate.as_ref()).is_some_and(|it| item_match::matches(it, stack));
    let max_count = ctx.integer("maxCount");
    let mut removed = Vec::new();
    for target in &targets {
        let held = slot_ops::player_holds(source, target.uuid);
        let mut left = max_count.filter(|max| *max > 0).unwrap_or(i32::MAX);
        let mut writes = Vec::new();
        let mut count = 0i32;
        for slot in clearable_slots() {
            let Some((_, stack)) = held.iter().find(|(at, _)| *at == slot) else {
                continue;
            };
            if left == 0 || stack.is_empty() || !wanted(stack) {
                continue;
            }
            let take = stack.count.min(left);
            count += take;
            left -= take;
            writes.push((slot, stack.copy_with_count(stack.count - take)));
        }
        if max_count != Some(0) && count > 0 {
            note(source, target.uuid, &writes);
        }
        removed.push((target, count));
    }
    if removed.iter().all(|(_, count)| *count == 0) {
        let (key, who) = match &targets[..] {
            [only] => ("clear.failed.single", super::names::shown(source, only)),
            many => ("clear.failed.multiple", many.len().to_string()),
        };
        return Err(failure(key, vec![who]));
    }
    let keys = if max_count == Some(0) {
        ["commands.clear.test.single", "commands.clear.test.multiple"]
    } else {
        let targets = targets.iter().map(|target| target.uuid).collect();
        send(
            source,
            Action::Clear {
                targets,
                item,
                max_count,
            },
        )?;
        [
            "commands.clear.success.single",
            "commands.clear.success.multiple",
        ]
    };
    told(source, &removed, keys, |total, who| vec![total, who])
}

/// Lets the commands that follow at once see what a player holds from now on.
fn note(source: &Source, player: Uuid, writes: &[(i16, ItemStack)]) {
    let state = source.state.lock().unwrap_or_else(|e| e.into_inner());
    let mut entities = state.entities.lock().unwrap_or_else(|e| e.into_inner());
    for (slot, stack) in writes {
        entity_slots::note(player, *slot, stack);
        entities.note_player_slot(player, *slot, stack);
    }
}

// ---------------------------------------------------------------------------------------------
// /give
// ---------------------------------------------------------------------------------------------

fn give_tree() -> NodeBuilder<Source> {
    literal::<Source>("give")
        .requires(|source| source.permission >= 2)
        .then(
            argument("targets", ArgumentType::players()).then(
                argument("item", ArgumentType::opaque("minecraft:item_stack"))
                    .executes(give)
                    .then(
                        argument("count", ArgumentType::integer_range(1, i32::MAX)).executes(give),
                    ),
            ),
        )
}

fn give(ctx: &CommandContext<Source>) -> Answer {
    let source = ctx.source();
    let targets = players(ctx, "targets")?;
    let raw = ctx
        .string("item")
        .ok_or_else(|| CommandError::failed("Missing item"))?;
    let stack = super::commands_item::described(raw)?;
    let shown = slot_ops::shown(&stack);
    let count = ctx.integer("count").unwrap_or(1);
    // `GiveCommand.MAX_ALLOWED_ITEMSTACKS`: a hundred full stacks.
    let largest = stack.max_stack_size().max(1);
    let limit = largest.saturating_mul(100);
    if count > limit {
        return Err(failure(
            "commands.give.failed.toomanyitems",
            vec![limit.to_string(), shown],
        ));
    }
    let given = stack.copy_with_count(count);
    for target in &targets {
        note(source, target.uuid, &placed(source, target.uuid, &given));
        let stacks = vec![given.clone()];
        let target = target.uuid;
        send(source, Action::LootGive { target, stacks })?;
    }
    let reached: Vec<_> = targets.iter().map(|target| (target, 1)).collect();
    told(
        source,
        &reached,
        [
            "commands.give.success.single",
            "commands.give.success.multiple",
        ],
        |_, who| vec![count.to_string(), shown.clone(), who],
    )
}

/// Where a player's inventory puts `stack`.
fn placed(source: &Source, player: Uuid, stack: &ItemStack) -> Vec<(i16, ItemStack)> {
    let mut inventory = PlayerInventory::default();
    for (slot, held) in slot_ops::player_holds(source, player) {
        if let Ok(slot) = usize::try_from(slot)
            && slot < SIZE
        {
            inventory.set(slot, held);
        }
    }
    let before: Vec<ItemStack> = (0..SIZE).map(|slot| inventory.get(slot).clone()).collect();
    let largest = stack.max_stack_size().max(1);
    let mut left = stack.count;
    while left > 0 {
        let part = stack.copy_with_count(left.min(largest));
        left -= part.count;
        if inventory.place_back(part).is_some() {
            break;
        }
    }
    (0..SIZE)
        .filter(|&slot| *inventory.get(slot) != before[slot])
        .map(|slot| (slot as i16, inventory.get(slot).clone()))
        .collect()
}

// ---------------------------------------------------------------------------------------------
// /experience
// ---------------------------------------------------------------------------------------------

fn experience_tree() -> NodeBuilder<Source> {
    let change = |operation: XpOperation, amount: ArgumentType| {
        let run =
            move |unit: XpUnit| move |ctx: &CommandContext<Source>| change(ctx, operation, unit);
        argument("target", ArgumentType::players()).then(
            argument("amount", amount)
                .executes(run(XpUnit::Points))
                .then(literal("points").executes(run(XpUnit::Points)))
                .then(literal("levels").executes(run(XpUnit::Levels))),
        )
    };
    literal::<Source>("experience")
        .requires(|source| source.permission >= 2)
        .then(literal("add").then(change(XpOperation::Add, ArgumentType::integer())))
        .then(literal("set").then(change(
            XpOperation::Set,
            ArgumentType::integer_range(0, i32::MAX),
        )))
        .then(
            literal("query").then(
                argument("target", ArgumentType::player())
                    .then(literal("points").executes(|ctx| query(ctx, XpUnit::Points)))
                    .then(literal("levels").executes(|ctx| query(ctx, XpUnit::Levels))),
            ),
        )
}

/// The bar a player is known to have.
fn bar(source: &Source, player: Uuid) -> Option<Experience> {
    let state = source.state.lock().unwrap_or_else(|e| e.into_inner());
    let player = state.players.iter().find(|p| p.uuid == player)?;
    Some(Experience {
        level: player.xp_level,
        progress: player.xp_progress,
        total: player.xp_total,
    })
}

/// Changes the bar a player is known to have, along with a `Command::Experience` for their region.
pub(super) fn change_bar(
    state: &std::sync::Mutex<super::commands::GameState>,
    player: Uuid,
    change: impl FnOnce(&mut Experience),
) {
    let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
    let Some(player) = state.players.iter_mut().find(|p| p.uuid == player) else {
        return;
    };
    let mut bar = Experience {
        level: player.xp_level,
        progress: player.xp_progress,
        total: player.xp_total,
    };
    change(&mut bar);
    player.xp_level = bar.level;
    player.xp_progress = bar.progress;
    player.xp_total = bar.total;
    player.xp_commands = player.xp_commands.wrapping_add(1);
}

fn change(ctx: &CommandContext<Source>, operation: XpOperation, unit: XpUnit) -> Answer {
    let source = ctx.source();
    let targets = players(ctx, "target")?;
    let amount = ctx.integer("amount").unwrap_or(0);
    let mut reached = Vec::new();
    for target in &targets {
        let mut after = bar(source, target.uuid).unwrap_or_default();
        let done = operation.apply(unit, amount, &mut after);
        if done {
            change_bar(&source.state, target.uuid, |bar| *bar = after);
        }
        reached.push((target, i32::from(done)));
    }
    if reached.iter().all(|(_, done)| *done == 0) {
        return Err(failure("commands.experience.set.points.invalid", vec![]));
    }
    let changed = reached.iter().filter(|(_, done)| *done != 0);
    send(
        source,
        Action::Experience {
            operation,
            targets: changed.map(|(target, _)| target.uuid).collect(),
            amount,
            unit,
        },
    )?;
    let keys = match (operation, unit) {
        (XpOperation::Add, XpUnit::Points) => [
            "commands.experience.add.points.success.single",
            "commands.experience.add.points.success.multiple",
        ],
        (XpOperation::Add, XpUnit::Levels) => [
            "commands.experience.add.levels.success.single",
            "commands.experience.add.levels.success.multiple",
        ],
        (XpOperation::Set, XpUnit::Points) => [
            "commands.experience.set.points.success.single",
            "commands.experience.set.points.success.multiple",
        ],
        (XpOperation::Set, XpUnit::Levels) => [
            "commands.experience.set.levels.success.single",
            "commands.experience.set.levels.success.multiple",
        ],
    };
    told(source, &reached, keys, |_, who| {
        vec![amount.to_string(), who]
    })
}

fn query(ctx: &CommandContext<Source>, unit: XpUnit) -> Answer {
    let source = ctx.source();
    let target = super::entity_ops::single(ctx, "target")?;
    let bar = bar(source, target.uuid).unwrap_or_default();
    let value = match unit {
        XpUnit::Points => bar.points(),
        XpUnit::Levels => bar.level,
    };
    let key = match unit {
        XpUnit::Points => "commands.experience.query.points",
        XpUnit::Levels => "commands.experience.query.levels",
    };
    let feedback = Feedback::new(key, vec![target.name, value.to_string()]);
    send(source, Action::Feedback(feedback))?;
    Ok(value)
}
