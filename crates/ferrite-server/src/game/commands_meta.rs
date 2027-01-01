//! Scoreboard, boss bar, tag and team commands.
//!
//! The command trees match the 26.3 `commands.json` report. State lives in [`GameState`] so
//! `/scoreboard`, `/bossbar` and `/team` survive command boundaries, and every visible change
//! is mirrored by the packet the client expects.

use std::collections::{BTreeMap, BTreeSet};

use ferrite_command::{
    ArgumentType, ArgumentValue, CommandContext, CommandDispatcher, CommandError, NodeBuilder,
    argument,
    arguments::{EntityTarget, ScoreHolder},
    literal,
};
use ferrite_nbt::Tag;
use ferrite_protocol::{
    VarInt,
    packets::play::{
        BossBar, BossBarAction, NumberFormat, NumberStyle, PlayerTeam, ResetScore,
        SetDisplayObjective, SetObjective, SetScore, TeamAction, TeamParams,
    },
};
use uuid::Uuid;

use super::commands::{Action, BossBarState, Objective, Source, TeamState, failure, send};
use super::commands_exec::EntityView;
use super::commands_extras::{PlayerPacket, kept_component, packets, shown_text, styled};
use super::java_order;

/// Registers `/scoreboard`, `/bossbar`, `/tag` and `/team` once each.
pub fn register(tree: &mut CommandDispatcher<Source>) {
    tree.register(scoreboard_tree());
    tree.register(bossbar_tree());
    tree.register(tag_tree());
    tree.register(team_tree());
}

fn gamemasters() -> impl Fn(&Source) -> bool + Send + Sync + 'static {
    |source| source.permission >= 2
}

fn namespaced(id: &str) -> String {
    if id.contains(':') {
        id.to_owned()
    } else {
        format!("minecraft:{id}")
    }
}

pub(super) fn holders(
    ctx: &CommandContext<Source>,
    name: &str,
) -> Result<Vec<String>, CommandError> {
    let state = ctx.source().state.lock().unwrap();
    match ctx.argument(name) {
        Some(ArgumentValue::ScoreHolder(ScoreHolder::All)) => {
            let all: BTreeSet<&String> = state.scores.keys().map(|(holder, _)| holder).collect();
            if all.is_empty() {
                return Err(failure("argument.scoreHolder.empty", Vec::new()));
            }
            Ok(all.into_iter().cloned().collect())
        }
        Some(ArgumentValue::ScoreHolder(ScoreHolder::Target(target))) => match target {
            // A player's name counts in any case; every other name stands for itself.
            EntityTarget::Name(name) => Ok(vec![
                (state.players.iter())
                    .find(|player| player.name.eq_ignore_ascii_case(name))
                    .map_or_else(|| name.clone(), |player| player.name.clone()),
            ]),
            EntityTarget::Uuid(raw) => {
                let player = Uuid::parse_str(raw)
                    .ok()
                    .and_then(|uuid| state.players.iter().find(|player| player.uuid == uuid));
                Ok(vec![
                    player.map_or_else(|| raw.clone(), |player| player.name.clone()),
                ])
            }
            EntityTarget::Selector { .. } => {
                let source = ctx.source();
                let found = super::selectors::resolve_selection(
                    &state,
                    target,
                    source.uuid,
                    source.origin,
                )?;
                // `Entity.getScoreboardName`: a player's name, any other entity's UUID.
                Ok(found
                    .into_iter()
                    .map(|entity| {
                        if entity.player {
                            entity.name
                        } else {
                            entity.uuid.to_string()
                        }
                    })
                    .collect())
            }
        },
        _ => Err(CommandError::failed("Missing score holder")),
    }
}

/// Sends an answer with objectives, teams and bossbars shown the way vanilla shows them
/// (`getFormattedDisplayName`): their display name in square brackets instead of their id.
fn feedback(
    ctx: &CommandContext<Source>,
    key: &'static str,
    mut args: Vec<String>,
) -> Result<i32, CommandError> {
    let state = ctx.source().state.lock().unwrap();
    let objective = |id: &str| {
        let shown = state.objectives.get(id).map(|o| o.display_name.as_str());
        super::names::objective(id, shown.unwrap_or(id))
    };
    let team = |id: &str| {
        (state.teams.get(id)).map_or_else(|| format!("[{id}]"), |team| super::names::team(id, team))
    };
    let bossbar = |id: &str| {
        (state.bossbars.get(id))
            .map_or_else(|| format!("[{id}]"), |bar| super::names::bossbar(id, bar))
    };
    let all = |names: &str, show: &dyn Fn(&str) -> String| {
        super::names::list(names.split(", ").map(show).collect())
    };
    let last = args.len().saturating_sub(1);
    if let Some(rest) = key.strip_prefix("commands.scoreboard.objectives.") {
        match rest {
            "list.success" => args[1] = all(&args[1], &objective),
            // The new name is shown plainly in the slot message and bracketed in the rename.
            "modify.displayname" => args[1] = format!("[{}]", shown_text(&args[1])),
            "display.set" => {
                if let Some(shown) = state.objectives.get(&args[1]) {
                    args[1] = shown_text(&shown.display_name);
                }
            }
            "add.success" | "remove.success" | "modify.rendertype" => args[0] = objective(&args[0]),
            _ => {}
        }
    } else if let Some(rest) = key.strip_prefix("commands.scoreboard.players.") {
        let at = match rest.split('.').next().unwrap_or_default() {
            "set" | "operation" | "enable" => Some(0),
            "reset" if rest.starts_with("reset.specific") => Some(0),
            "list" if rest == "list.entity.entry" => Some(0),
            "add" | "remove" => Some(1),
            "get" | "display" => Some(last),
            _ => None,
        };
        if let Some(at) = at {
            args[at] = objective(&args[at]);
        }
    } else if let Some(rest) = key.strip_prefix("commands.team.") {
        match rest {
            "list.teams.success" => args[1] = all(&args[1], &team),
            "join.success.single" | "join.success.multiple" | "empty.success" => {
                args[1] = team(&args[1]);
            }
            "add.success" | "remove.success" => args[0] = team(&args[0]),
            _ if rest.starts_with("list.members")
                || (rest.starts_with("option.")
                    && !matches!(rest, "option.prefix.success" | "option.suffix.success")) =>
            {
                args[0] = team(&args[0]);
            }
            _ => {}
        }
    } else if key == "commands.bossbar.list.bars.some" {
        args[1] = all(&args[1], &bossbar);
    } else if key.starts_with("commands.bossbar.") && !args.is_empty() {
        args[0] = bossbar(&args[0]);
    }
    if key.starts_with("commands.scoreboard.players.")
        || key.starts_with("commands.team.join.")
        || key.starts_with("commands.team.leave.")
    {
        let entities = state.entities.lock().unwrap();
        let holder = |name: &str| super::names::holder(&state, &entities, name);
        for arg in args.iter_mut().filter(|arg| !arg.starts_with('\0')) {
            *arg = all(arg, &holder);
        }
    }
    drop(state);
    super::commands_extras::feedback(ctx, key, args)
}

/// A component argument as names and prefixes are kept, with what the server fills in.
fn resolved(ctx: &CommandContext<Source>, raw: &str) -> Result<String, CommandError> {
    super::text_components::resolve(ctx.source(), raw, None).map(|raw| kept_component(&raw))
}

fn component_arg(ctx: &CommandContext<Source>, name: &str) -> Result<String, CommandError> {
    resolved(ctx, ctx.string(name).unwrap_or_default())
}

/// Like `feedback`, for commands whose result (what `execute store result` reads) isn't 1.
fn answer(
    ctx: &CommandContext<Source>,
    key: &'static str,
    args: Vec<String>,
    result: usize,
) -> Result<i32, CommandError> {
    feedback(ctx, key, args)?;
    Ok(i32::try_from(result).unwrap_or(i32::MAX))
}

/// `CommandResponseTracker`: what a command did to each of its targets.
#[derive(Default)]
pub(super) struct Tracker {
    values: Vec<(String, i32)>,
}

impl Tracker {
    pub(super) fn of(targets: &[String], value: i32) -> Self {
        Self {
            values: targets.iter().map(|t| (t.clone(), value)).collect(),
        }
    }

    pub(super) fn track(&mut self, target: &str, value: i32) {
        self.values.push((target.to_owned(), value));
    }

    pub(super) fn total(&self) -> i32 {
        self.values
            .iter()
            .fold(0, |sum, (_, value)| sum.wrapping_add(*value))
    }

    /// The only target, or how many there are, and whether it is the only one.
    pub(super) fn any(&self) -> (String, bool) {
        Self::shown(self.values.iter())
    }

    /// The same, counting only targets with a value other than 0.
    pub(super) fn non_zero(&self) -> (String, bool) {
        Self::shown(self.values.iter().filter(|(_, value)| *value != 0))
    }

    fn shown<'a>(mut found: impl Iterator<Item = &'a (String, i32)>) -> (String, bool) {
        match (found.next(), found.next()) {
            (Some((only, _)), None) => (only.clone(), true),
            (first, second) => {
                let count = usize::from(first.is_some()) + usize::from(second.is_some());
                ((count + found.count()).to_string(), false)
            }
        }
    }
}

/// `ObjectiveCriteria.isReadOnly`: scores the game itself keeps up to date.
fn read_only(criteria: &str) -> bool {
    matches!(
        criteria.strip_prefix("minecraft:").unwrap_or(criteria),
        "health" | "food" | "air" | "armor" | "xp" | "level"
    )
}

/// `ObjectiveArgument.getWritableObjective`.
fn require_writable(state: &super::commands::GameState, name: &str) -> Result<(), CommandError> {
    if read_only(&require_objective(state, name)?.criteria) {
        return Err(failure(
            "arguments.objective.readonly",
            vec![name.to_owned()],
        ));
    }
    Ok(())
}

fn objective_name(ctx: &CommandContext<Source>) -> String {
    ctx.string("objective").unwrap_or_default().to_owned()
}

fn require_objective<'a>(
    state: &'a super::commands::GameState,
    name: &str,
) -> Result<&'a Objective, CommandError> {
    state
        .objectives
        .get(name)
        .ok_or_else(|| CommandError::failed(format!("Unknown scoreboard objective '{name}'")))
}

fn send_score(
    ctx: &CommandContext<Source>,
    holder: &str,
    objective: &str,
    value: i32,
) -> Result<i32, CommandError> {
    let (display_name, number_format) = {
        let state = ctx.source().state.lock().unwrap();
        let key = (holder.to_owned(), objective.to_owned());
        (
            state.more.score_display_name.get(&key).cloned(),
            state.more.score_number_format.get(&key).cloned(),
        )
    };
    packets(
        ctx,
        Vec::new(),
        PlayerPacket::SetScore(SetScore {
            entity: holder.to_owned(),
            objective: objective.to_owned(),
            value: VarInt(value),
            display_name: display_name.as_deref().map(styled),
            number_format,
        }),
    )
}

/// Re-sends each holder's score so clients see the new display name or number format. A holder
/// without a score gets one at 0, like vanilla's `getOrCreatePlayerScore`.
fn resend_scores(
    ctx: &CommandContext<Source>,
    holders: &[String],
    objective: &str,
) -> Result<(), CommandError> {
    for holder in holders {
        let value = *ctx
            .source()
            .state
            .lock()
            .unwrap()
            .scores
            .entry((holder.clone(), objective.to_owned()))
            .or_insert(0);
        send_score(ctx, holder, objective, value)?;
    }
    Ok(())
}

/// Sends the objective's current display name, render type and number format (update mode).
fn resend_objective(ctx: &CommandContext<Source>, name: &str) -> Result<i32, CommandError> {
    let (display, render, number_format) = {
        let state = ctx.source().state.lock().unwrap();
        let Some(objective) = state.objectives.get(name) else {
            return Ok(0);
        };
        (
            objective.display_name.clone(),
            objective.render_type,
            state.more.objective_number_format.get(name).cloned(),
        )
    };
    packets(
        ctx,
        Vec::new(),
        PlayerPacket::SetObjective(SetObjective {
            name: name.to_owned(),
            mode: 2,
            display_name: Some(styled(&display)),
            render_type: Some(VarInt(render)),
            number_format,
        }),
    )
}

fn slot_id(name: &str) -> Option<i32> {
    match name {
        "list" => Some(0),
        "sidebar" => Some(1),
        "below_name" => Some(2),
        other => other
            .strip_prefix("sidebar.team.")
            .and_then(color_id)
            .map(|color| 3 + color),
    }
}

const TEAM_COLORS: [(&str, i32); 16] = [
    ("black", 0),
    ("dark_blue", 1),
    ("dark_green", 2),
    ("dark_aqua", 3),
    ("dark_red", 4),
    ("dark_purple", 5),
    ("gold", 6),
    ("gray", 7),
    ("dark_gray", 8),
    ("blue", 9),
    ("green", 10),
    ("aqua", 11),
    ("red", 12),
    ("light_purple", 13),
    ("yellow", 14),
    ("white", 15),
];

/// The name of a team colour; `None` without one (`reset`).
pub(super) fn color_name(id: i32) -> Option<&'static str> {
    TEAM_COLORS
        .iter()
        .find(|(_, color)| *color == id)
        .map(|(name, _)| *name)
}

fn color_id(name: &str) -> Option<i32> {
    TEAM_COLORS
        .iter()
        .find(|(color, _)| *color == name)
        .map(|(_, id)| *id)
}

// ---------------------------------------------------------------------------------------------
// /scoreboard
// ---------------------------------------------------------------------------------------------

fn scoreboard_tree() -> NodeBuilder<Source> {
    literal::<Source>("scoreboard")
        .requires(gamemasters())
        .restricted(true)
        .then(
            literal("objectives")
                .then(
                    literal("add").then(
                        argument("objective", ArgumentType::word()).then(
                            argument(
                                "criteria",
                                ArgumentType::opaque("minecraft:objective_criteria"),
                            )
                            .executes(add_objective)
                            .then(
                                argument("displayName", ArgumentType::Component)
                                    .executes(add_objective),
                            ),
                        ),
                    ),
                )
                .then(literal("list").executes(list_objectives))
                .then(
                    literal("modify").then(
                        argument("objective", ArgumentType::opaque("minecraft:objective"))
                            .then(
                                literal("displayname").then(
                                    argument("displayName", ArgumentType::Component)
                                        .executes(set_objective_display),
                                ),
                            )
                            .then(literal("displayautoupdate").then(
                                argument("value", ArgumentType::bool()).executes(set_auto_update),
                            ))
                            .then(number_format_nodes(
                                literal("numberformat"),
                                set_objective_number_format,
                            ))
                            .then(
                                literal("rendertype")
                                    .then(
                                        literal("hearts")
                                            .executes(|ctx| set_objective_render_type(ctx, 1)),
                                    )
                                    .then(
                                        literal("integer")
                                            .executes(|ctx| set_objective_render_type(ctx, 0)),
                                    ),
                            ),
                    ),
                )
                .then(
                    literal("remove").then(
                        argument("objective", ArgumentType::opaque("minecraft:objective"))
                            .executes(remove_objective),
                    ),
                )
                .then(
                    literal("setdisplay").then(
                        argument("slot", ArgumentType::opaque("minecraft:scoreboard_slot"))
                            .executes(clear_display)
                            .then(
                                argument("objective", ArgumentType::opaque("minecraft:objective"))
                                    .executes(set_display),
                            ),
                    ),
                ),
        )
        .then(
            literal("players")
                .then(
                    literal("display")
                        .then(
                            literal("name").then(
                                argument("targets", ArgumentType::ScoreHolder { multiple: true })
                                    .then(
                                        argument(
                                            "objective",
                                            ArgumentType::opaque("minecraft:objective"),
                                        )
                                        .executes(|ctx| set_score_display_name(ctx, false))
                                        .then(
                                            argument("name", ArgumentType::Component)
                                                .executes(|ctx| set_score_display_name(ctx, true)),
                                        ),
                                    ),
                            ),
                        )
                        .then(literal("numberformat").then(
                            argument("targets", ArgumentType::ScoreHolder { multiple: true }).then(
                                number_format_nodes(
                                    argument(
                                        "objective",
                                        ArgumentType::opaque("minecraft:objective"),
                                    ),
                                    set_score_number_format,
                                ),
                            ),
                        )),
                )
                .then(
                    literal("add").then(
                        argument("targets", ArgumentType::ScoreHolder { multiple: true }).then(
                            argument("objective", ArgumentType::opaque("minecraft:objective"))
                                .then(
                                    argument("score", ArgumentType::integer_range(0, i32::MAX))
                                        .executes(|ctx| add_score(ctx, false)),
                                ),
                        ),
                    ),
                )
                .then(
                    literal("enable").then(
                        argument("targets", ArgumentType::ScoreHolder { multiple: true }).then(
                            argument("objective", ArgumentType::opaque("minecraft:objective"))
                                .executes(enable_trigger),
                        ),
                    ),
                )
                .then(
                    literal("get").then(
                        argument("target", ArgumentType::ScoreHolder { multiple: false }).then(
                            argument("objective", ArgumentType::opaque("minecraft:objective"))
                                .executes(get_score),
                        ),
                    ),
                )
                .then(
                    literal("list").executes(list_all_scores).then(
                        argument("target", ArgumentType::ScoreHolder { multiple: false })
                            .executes(list_scores),
                    ),
                )
                .then(
                    literal("operation").then(
                        argument("targets", ArgumentType::ScoreHolder { multiple: true }).then(
                            argument(
                                "targetObjective",
                                ArgumentType::opaque("minecraft:objective"),
                            )
                            .then(
                                argument("operation", ArgumentType::opaque("minecraft:operation"))
                                    .then(
                                        argument(
                                            "source",
                                            ArgumentType::ScoreHolder { multiple: true },
                                        )
                                        .then(
                                            argument(
                                                "sourceObjective",
                                                ArgumentType::opaque("minecraft:objective"),
                                            )
                                            .executes(operate),
                                        ),
                                    ),
                            ),
                        ),
                    ),
                )
                .then(
                    literal("remove").then(
                        argument("targets", ArgumentType::ScoreHolder { multiple: true }).then(
                            argument("objective", ArgumentType::opaque("minecraft:objective"))
                                .then(
                                    argument("score", ArgumentType::integer_range(0, i32::MAX))
                                        .executes(|ctx| add_score(ctx, true)),
                                ),
                        ),
                    ),
                )
                .then(
                    literal("reset").then(
                        argument("targets", ArgumentType::ScoreHolder { multiple: true })
                            .executes(reset_all_scores)
                            .then(
                                argument("objective", ArgumentType::opaque("minecraft:objective"))
                                    .executes(reset_scores),
                            ),
                    ),
                )
                .then(
                    literal("set").then(
                        argument("targets", ArgumentType::ScoreHolder { multiple: true }).then(
                            argument("objective", ArgumentType::opaque("minecraft:objective"))
                                .then(
                                    argument("score", ArgumentType::integer()).executes(set_score),
                                ),
                        ),
                    ),
                ),
        )
}

fn add_objective(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let name = objective_name(ctx);
    let criteria = ctx.string("criteria").unwrap_or_default().to_owned();
    // `ObjectiveCriteria.HEALTH` is the one criterion that starts out shown as hearts.
    let render_type = i32::from(criteria == "health");
    let display = ctx
        .string("displayName")
        .map(|raw| resolved(ctx, raw))
        .transpose()?
        .unwrap_or_else(|| name.clone());
    let count = {
        let mut state = ctx.source().state.lock().unwrap();
        if state.objectives.contains_key(&name) {
            return Err(CommandError::failed(
                "An objective already exists by that name",
            ));
        }
        state.objectives.insert(
            name.clone(),
            Objective {
                criteria,
                display_name: display.clone(),
                render_type,
            },
        );
        state.objectives.len()
    };
    packets(
        ctx,
        Vec::new(),
        PlayerPacket::SetObjective(SetObjective {
            name: name.clone(),
            mode: 0,
            display_name: Some(styled(&display)),
            render_type: Some(VarInt(render_type)),
            number_format: None,
        }),
    )?;
    answer(
        ctx,
        "commands.scoreboard.objectives.add.success",
        vec![name],
        count,
    )
}

fn list_objectives(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let names = {
        let state = ctx.source().state.lock().unwrap();
        java_order::open_map(state.objectives.keys().cloned().collect(), 0.5)
    };
    if names.is_empty() {
        answer(
            ctx,
            "commands.scoreboard.objectives.list.empty",
            Vec::new(),
            0,
        )
    } else {
        answer(
            ctx,
            "commands.scoreboard.objectives.list.success",
            vec![names.len().to_string(), names.join(", ")],
            names.len(),
        )
    }
}

fn remove_objective(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let name = objective_name(ctx);
    let (display, count) = {
        let mut state = ctx.source().state.lock().unwrap();
        let display = require_objective(&state, &name)?.display_name.clone();
        state.objectives.remove(&name);
        state.scores.retain(|(_, objective), _| objective != &name);
        state.displays.retain(|_, objective| objective != &name);
        state.more.objective_auto_update.remove(&name);
        state.more.objective_number_format.remove(&name);
        state
            .more
            .score_display_name
            .retain(|(_, objective), _| objective != &name);
        state
            .more
            .score_number_format
            .retain(|(_, objective), _| objective != &name);
        (display, state.objectives.len())
    };
    packets(
        ctx,
        Vec::new(),
        PlayerPacket::SetObjective(SetObjective {
            name,
            mode: 1,
            display_name: None,
            render_type: None,
            number_format: None,
        }),
    )?;
    answer(
        ctx,
        "commands.scoreboard.objectives.remove.success",
        vec![display],
        count,
    )
}

/// A number format: no node (clear), `blank`, `fixed <contents>` or `styled <style>`.
fn number_format_nodes(
    base: ferrite_command::NodeBuilder<Source>,
    run: fn(&CommandContext<Source>, Option<NumberFormat>) -> Result<i32, CommandError>,
) -> ferrite_command::NodeBuilder<Source> {
    base.executes(move |ctx| run(ctx, None))
        .then(literal("blank").executes(move |ctx| run(ctx, Some(NumberFormat::Blank))))
        .then(
            literal("fixed").then(argument("contents", ArgumentType::Component).executes(
                move |ctx| {
                    let text = component_arg(ctx, "contents")?;
                    run(ctx, Some(NumberFormat::Fixed(styled(&text))))
                },
            )),
        )
        .then(literal("styled").then(
            argument("style", ArgumentType::opaque("minecraft:style")).executes(move |ctx| {
                run(
                    ctx,
                    Some(NumberFormat::Styled(parse_style(
                        ctx.string("style").unwrap_or_default(),
                    )?)),
                )
            }),
        ))
}

/// A `minecraft:style` argument (`{color:"red",bold:true}` as SNBT or JSON) as a wire style.
fn parse_style(text: &str) -> Result<NumberStyle, CommandError> {
    let Tag::Compound(map) = ferrite_nbt::snbt::parse(text)
        .map_err(|error| CommandError::failed(format!("Invalid style: {error}")))?
    else {
        return Err(CommandError::failed("Invalid style: expected an object"));
    };
    let flag = |name: &str| match map.get(name) {
        Some(Tag::Byte(value)) => Some(*value != 0),
        _ => None,
    };
    Ok(NumberStyle {
        color: match map.get("color") {
            Some(Tag::String(color)) => Some(color.clone()),
            _ => None,
        },
        bold: flag("bold"),
        italic: flag("italic"),
        underlined: flag("underlined"),
        strikethrough: flag("strikethrough"),
        obfuscated: flag("obfuscated"),
    })
}

fn set_auto_update(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let name = objective_name(ctx);
    let enabled = matches!(ctx.argument("value"), Some(ArgumentValue::Bool(true)));
    {
        let mut state = ctx.source().state.lock().unwrap();
        require_objective(&state, &name)?;
        let changed = if enabled {
            state.more.objective_auto_update.insert(name.clone())
        } else {
            state.more.objective_auto_update.remove(&name)
        };
        if !changed {
            return Ok(0);
        }
    }
    answer(
        ctx,
        if enabled {
            "commands.scoreboard.objectives.modify.displayAutoUpdate.enable"
        } else {
            "commands.scoreboard.objectives.modify.displayAutoUpdate.disable"
        },
        vec![name],
        0,
    )
}

fn set_objective_number_format(
    ctx: &CommandContext<Source>,
    format: Option<NumberFormat>,
) -> Result<i32, CommandError> {
    let name = objective_name(ctx);
    let cleared = format.is_none();
    {
        let mut state = ctx.source().state.lock().unwrap();
        require_objective(&state, &name)?;
        match format.clone() {
            Some(format) => state
                .more
                .objective_number_format
                .insert(name.clone(), format),
            None => state.more.objective_number_format.remove(&name),
        };
    }
    resend_objective(ctx, &name)?;
    answer(
        ctx,
        if cleared {
            "commands.scoreboard.objectives.modify.objectiveFormat.clear"
        } else {
            "commands.scoreboard.objectives.modify.objectiveFormat.set"
        },
        vec![name],
        0,
    )
}

fn set_score_display_name(
    ctx: &CommandContext<Source>,
    with_name: bool,
) -> Result<i32, CommandError> {
    let objective = objective_name(ctx);
    let holders = holders(ctx, "targets")?;
    let text = with_name.then(|| component_arg(ctx, "name")).transpose()?;
    {
        let mut state = ctx.source().state.lock().unwrap();
        require_objective(&state, &objective)?;
        for holder in &holders {
            let key = (holder.clone(), objective.clone());
            match &text {
                Some(text) => state.more.score_display_name.insert(key, text.clone()),
                None => state.more.score_display_name.remove(&key),
            };
        }
    }
    resend_scores(ctx, &holders, &objective)?;
    let (key, args) = score_display_feedback(
        DisplayKind::Name,
        text.as_deref().map(shown_text).as_deref(),
        &holders,
        &objective,
    );
    answer(ctx, key, args, holders.len())
}

fn set_score_number_format(
    ctx: &CommandContext<Source>,
    format: Option<NumberFormat>,
) -> Result<i32, CommandError> {
    let objective = objective_name(ctx);
    let holders = holders(ctx, "targets")?;
    {
        let mut state = ctx.source().state.lock().unwrap();
        require_objective(&state, &objective)?;
        for holder in &holders {
            let key = (holder.clone(), objective.clone());
            match &format {
                Some(format) => state.more.score_number_format.insert(key, format.clone()),
                None => state.more.score_number_format.remove(&key),
            };
        }
    }
    resend_scores(ctx, &holders, &objective)?;
    let (key, args) = score_display_feedback(
        DisplayKind::NumberFormat,
        format.as_ref().map(|_| ""),
        &holders,
        &objective,
    );
    answer(ctx, key, args, holders.len())
}

#[derive(Clone, Copy)]
enum DisplayKind {
    Name,
    NumberFormat,
}

/// The `commands.scoreboard.players.display.*` key and arguments: `value` is the new name or
/// format, and `None` means the setting was cleared.
fn score_display_feedback(
    kind: DisplayKind,
    value: Option<&str>,
    holders: &[String],
    objective: &str,
) -> (&'static str, Vec<String>) {
    let multiple = holders.len() != 1;
    let shown = if multiple {
        holders.len().to_string()
    } else {
        holders[0].clone()
    };
    let key = match (kind, value.is_some(), multiple) {
        (DisplayKind::Name, true, false) => {
            "commands.scoreboard.players.display.name.set.success.single"
        }
        (DisplayKind::Name, true, true) => {
            "commands.scoreboard.players.display.name.set.success.multiple"
        }
        (DisplayKind::Name, false, false) => {
            "commands.scoreboard.players.display.name.clear.success.single"
        }
        (DisplayKind::Name, false, true) => {
            "commands.scoreboard.players.display.name.clear.success.multiple"
        }
        (DisplayKind::NumberFormat, true, false) => {
            "commands.scoreboard.players.display.numberFormat.set.success.single"
        }
        (DisplayKind::NumberFormat, true, true) => {
            "commands.scoreboard.players.display.numberFormat.set.success.multiple"
        }
        (DisplayKind::NumberFormat, false, false) => {
            "commands.scoreboard.players.display.numberFormat.clear.success.single"
        }
        (DisplayKind::NumberFormat, false, true) => {
            "commands.scoreboard.players.display.numberFormat.clear.success.multiple"
        }
    };
    let args = match (kind, value) {
        (DisplayKind::Name, Some(text)) => vec![text.to_owned(), shown, objective.to_owned()],
        _ => vec![shown, objective.to_owned()],
    };
    (key, args)
}

fn set_objective_display(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let name = objective_name(ctx);
    let display = component_arg(ctx, "displayName")?;
    {
        let mut state = ctx.source().state.lock().unwrap();
        let objective = state.objectives.get_mut(&name).ok_or_else(|| {
            CommandError::failed(format!("Unknown scoreboard objective '{name}'"))
        })?;
        if objective.display_name == display {
            return Ok(0);
        }
        objective.display_name = display.clone();
    }
    resend_objective(ctx, &name)?;
    answer(
        ctx,
        "commands.scoreboard.objectives.modify.displayname",
        vec![name, display],
        0,
    )
}

fn set_objective_render_type(
    ctx: &CommandContext<Source>,
    render_type: i32,
) -> Result<i32, CommandError> {
    let name = objective_name(ctx);
    {
        let mut state = ctx.source().state.lock().unwrap();
        let objective = state.objectives.get_mut(&name).ok_or_else(|| {
            CommandError::failed(format!("Unknown scoreboard objective '{name}'"))
        })?;
        if objective.render_type == render_type {
            return Ok(0);
        }
        objective.render_type = render_type;
    }
    resend_objective(ctx, &name)?;
    answer(
        ctx,
        "commands.scoreboard.objectives.modify.rendertype",
        vec![name],
        0,
    )
}

fn slot_name(ctx: &CommandContext<Source>) -> String {
    ctx.string("slot").unwrap_or_default().to_owned()
}

fn clear_display(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let name = slot_name(ctx);
    let slot =
        slot_id(&name).ok_or_else(|| CommandError::failed(format!("Unknown slot '{name}'")))?;
    {
        let mut state = ctx.source().state.lock().unwrap();
        if state.displays.remove(&slot).is_none() {
            return Err(CommandError::failed(
                "Nothing changed. That display slot is already empty",
            ));
        }
    }
    packets(
        ctx,
        Vec::new(),
        PlayerPacket::SetDisplayObjective(SetDisplayObjective {
            slot: VarInt(slot),
            objective: String::new(),
        }),
    )?;
    answer(
        ctx,
        "commands.scoreboard.objectives.display.cleared",
        vec![name],
        0,
    )
}

fn set_display(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let name = slot_name(ctx);
    let slot =
        slot_id(&name).ok_or_else(|| CommandError::failed(format!("Unknown slot '{name}'")))?;
    let objective = objective_name(ctx);
    {
        let mut state = ctx.source().state.lock().unwrap();
        require_objective(&state, &objective)?;
        if state.displays.get(&slot) == Some(&objective) {
            return Err(CommandError::failed(
                "Nothing changed. That display slot is already showing that objective",
            ));
        }
        state.displays.insert(slot, objective.clone());
    }
    packets(
        ctx,
        Vec::new(),
        PlayerPacket::SetDisplayObjective(SetDisplayObjective {
            slot: VarInt(slot),
            objective: objective.clone(),
        }),
    )?;
    answer(
        ctx,
        "commands.scoreboard.objectives.display.set",
        vec![name, objective],
        0,
    )
}

/// Fails with vanilla's unknown-objective message unless `objective` exists.
pub(super) fn check_objective(
    ctx: &CommandContext<Source>,
    objective: &str,
) -> Result<(), CommandError> {
    let state = ctx.source().state.lock().unwrap();
    require_objective(&state, objective).map(|_| ())
}

/// Stores `value` as `holder`'s score and tells the clients (`/execute store ... score`).
pub(super) fn write_score(
    ctx: &CommandContext<Source>,
    holder: &str,
    objective: &str,
    value: i32,
) -> Result<(), CommandError> {
    {
        let mut state = ctx.source().state.lock().unwrap();
        require_objective(&state, objective)?;
        state
            .scores
            .insert((holder.to_owned(), objective.to_owned()), value);
    }
    send_score(ctx, holder, objective, value).map(|_| ())
}

fn set_score(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let targets = holders(ctx, "targets")?;
    let objective = objective_name(ctx);
    let score = ctx.integer("score").unwrap_or(0);
    {
        let mut state = ctx.source().state.lock().unwrap();
        require_writable(&state, &objective)?;
        for target in &targets {
            state
                .scores
                .insert((target.clone(), objective.clone()), score);
        }
    }
    for target in &targets {
        send_score(ctx, target, &objective, score)?;
    }
    let tracker = Tracker::of(&targets, score);
    let (shown, single) = tracker.non_zero();
    feedback(
        ctx,
        if single {
            "commands.scoreboard.players.set.success.single"
        } else {
            "commands.scoreboard.players.set.success.multiple"
        },
        vec![objective, shown, score.to_string()],
    )?;
    Ok(tracker.total())
}

fn add_score(ctx: &CommandContext<Source>, remove: bool) -> Result<i32, CommandError> {
    let targets = holders(ctx, "targets")?;
    let objective = objective_name(ctx);
    let amount = ctx.integer("score").unwrap_or(0);
    let mut tracker = Tracker::default();
    {
        let mut state = ctx.source().state.lock().unwrap();
        require_writable(&state, &objective)?;
        for target in &targets {
            let key = (target.clone(), objective.clone());
            let current = state.scores.get(&key).copied().unwrap_or(0);
            let value = if remove {
                current.wrapping_sub(amount)
            } else {
                current.wrapping_add(amount)
            };
            state.scores.insert(key, value);
            tracker.track(target, value);
        }
    }
    for (target, value) in &tracker.values {
        send_score(ctx, target, &objective, *value)?;
    }
    let (shown, single) = tracker.any();
    let key = match (remove, single) {
        (true, true) => "commands.scoreboard.players.remove.success.single",
        (true, false) => "commands.scoreboard.players.remove.success.multiple",
        (false, true) => "commands.scoreboard.players.add.success.single",
        (false, false) => "commands.scoreboard.players.add.success.multiple",
    };
    let mut args = vec![amount.to_string(), objective, shown];
    if single {
        args.push(tracker.total().to_string());
    }
    feedback(ctx, key, args)?;
    Ok(tracker.total())
}

/// `ScoreHolder.getFeedbackDisplayName`: a loaded entity is shown by its name.
fn shown_holder(ctx: &CommandContext<Source>, holder: &str) -> String {
    let state = ctx.source().state.lock().unwrap();
    let entities = state.entities.lock().unwrap();
    super::names::holder(&state, &entities, holder)
}

fn get_score(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let targets = holders(ctx, "target")?;
    let target = targets
        .first()
        .ok_or_else(|| CommandError::failed("Missing score holder"))?
        .clone();
    let objective = objective_name(ctx);
    let value = {
        let state = ctx.source().state.lock().unwrap();
        require_objective(&state, &objective)?;
        state
            .scores
            .get(&(target.clone(), objective.clone()))
            .copied()
    };
    match value {
        Some(value) => {
            feedback(
                ctx,
                "commands.scoreboard.players.get.success",
                vec![target, value.to_string(), objective],
            )?;
            Ok(value)
        }
        None => Err(failure(
            "commands.scoreboard.players.get.null",
            vec![objective, shown_holder(ctx, &target)],
        )),
    }
}

fn list_all_scores(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let names = {
        let state = ctx.source().state.lock().unwrap();
        let mut names = BTreeSet::new();
        names.extend(state.scores.keys().map(|(holder, _)| holder.clone()));
        java_order::open_map(names.into_iter().collect(), 0.5)
    };
    if names.is_empty() {
        answer(ctx, "commands.scoreboard.players.list.empty", Vec::new(), 0)
    } else {
        answer(
            ctx,
            "commands.scoreboard.players.list.success",
            vec![names.len().to_string(), names.join(", ")],
            names.len(),
        )
    }
}

fn list_scores(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let targets = holders(ctx, "target")?;
    let target = targets
        .first()
        .ok_or_else(|| CommandError::failed("Missing score holder"))?
        .clone();
    let scores = {
        let state = ctx.source().state.lock().unwrap();
        state
            .scores
            .iter()
            .filter(|((holder, _), _)| holder == &target)
            .map(|((_, objective), value)| (objective.clone(), *value))
            .collect::<Vec<_>>()
    };
    if scores.is_empty() {
        return answer(
            ctx,
            "commands.scoreboard.players.list.entity.empty",
            vec![target],
            0,
        );
    }
    let count = scores.len();
    feedback(
        ctx,
        "commands.scoreboard.players.list.entity.success",
        vec![target, count.to_string()],
    )?;
    for (objective, value) in scores {
        feedback(
            ctx,
            "commands.scoreboard.players.list.entity.entry",
            vec![objective, value.to_string()],
        )?;
    }
    Ok(count as i32)
}

fn reset_all_scores(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let targets = holders(ctx, "targets")?;
    {
        let mut state = ctx.source().state.lock().unwrap();
        for target in &targets {
            state.scores.retain(|(holder, _), _| holder != target);
        }
    }
    for target in &targets {
        packets(
            ctx,
            Vec::new(),
            PlayerPacket::ResetScore(ResetScore {
                entity: target.clone(),
                objective: None,
            }),
        )?;
    }
    let tracker = Tracker::of(&targets, 1);
    let (shown, single) = tracker.non_zero();
    answer(
        ctx,
        if single {
            "commands.scoreboard.players.reset.all.single"
        } else {
            "commands.scoreboard.players.reset.all.multiple"
        },
        vec![shown],
        targets.len(),
    )
}

fn reset_scores(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let targets = holders(ctx, "targets")?;
    let objective = objective_name(ctx);
    {
        let mut state = ctx.source().state.lock().unwrap();
        require_objective(&state, &objective)?;
        for target in &targets {
            state.scores.remove(&(target.clone(), objective.clone()));
        }
    }
    for target in &targets {
        packets(
            ctx,
            Vec::new(),
            PlayerPacket::ResetScore(ResetScore {
                entity: target.clone(),
                objective: Some(objective.clone()),
            }),
        )?;
    }
    let tracker = Tracker::of(&targets, 1);
    let (shown, single) = tracker.non_zero();
    answer(
        ctx,
        if single {
            "commands.scoreboard.players.reset.specific.single"
        } else {
            "commands.scoreboard.players.reset.specific.multiple"
        },
        vec![objective, shown],
        targets.len(),
    )
}

/// `OperationArgument`: every operation except the swap.
fn calculate(operation: &str, a: i32, b: i32) -> Result<i32, CommandError> {
    Ok(match operation {
        "=" => b,
        "+=" => a.wrapping_add(b),
        "-=" => a.wrapping_sub(b),
        "*=" => a.wrapping_mul(b),
        "/=" | "%=" if b == 0 => return Err(failure("arguments.operation.div0", Vec::new())),
        // Both round towards negative infinity.
        "/=" => {
            let quotient = a.wrapping_div(b);
            let inexact = quotient.wrapping_mul(b) != a;
            quotient - i32::from(inexact && (a < 0) != (b < 0))
        }
        "%=" => {
            let rest = a.wrapping_rem(b);
            if rest != 0 && (rest < 0) != (b < 0) {
                rest + b
            } else {
                rest
            }
        }
        "<" => a.min(b),
        ">" => a.max(b),
        _ => return Err(failure("arguments.operation.invalid", Vec::new())),
    })
}

fn operate(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let targets = holders(ctx, "targets")?;
    let sources = holders(ctx, "source")?;
    let target_objective = ctx.string("targetObjective").unwrap_or_default().to_owned();
    let source_objective = ctx.string("sourceObjective").unwrap_or_default().to_owned();
    let operation = ctx.string("operation").unwrap_or_default().to_owned();
    let mut swapped = Vec::new();
    let mut tracker = Tracker::default();
    {
        let mut state = ctx.source().state.lock().unwrap();
        require_writable(&state, &target_objective)?;
        require_objective(&state, &source_objective)?;
        for target in &targets {
            let key = (target.clone(), target_objective.clone());
            for source in &sources {
                let source_key = (source.clone(), source_objective.clone());
                let a = *state.scores.entry(key.clone()).or_insert(0);
                let b = *state.scores.entry(source_key.clone()).or_insert(0);
                if operation == "><" {
                    state.scores.insert(key.clone(), b);
                    state.scores.insert(source_key, a);
                    swapped.push((source.clone(), a));
                } else {
                    state
                        .scores
                        .insert(key.clone(), calculate(&operation, a, b)?);
                }
            }
            tracker.track(target, state.scores.get(&key).copied().unwrap_or(0));
        }
    }
    for (source, value) in &swapped {
        send_score(ctx, source, &source_objective, *value)?;
    }
    for (target, value) in &tracker.values {
        send_score(ctx, target, &target_objective, *value)?;
    }
    let (shown, single) = tracker.any();
    let mut args = vec![target_objective, shown];
    if single {
        args.push(tracker.total().to_string());
    }
    feedback(
        ctx,
        if single {
            "commands.scoreboard.players.operation.success.single"
        } else {
            "commands.scoreboard.players.operation.success.multiple"
        },
        args,
    )?;
    Ok(tracker.total())
}

fn enable_trigger(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let targets = holders(ctx, "targets")?;
    let objective = objective_name(ctx);
    let mut tracker = Tracker::default();
    {
        let mut state = ctx.source().state.lock().unwrap();
        let entry = require_objective(&state, &objective)?;
        if !entry.criteria.ends_with("trigger") {
            return Err(CommandError::failed(
                "Enable only works on trigger-objectives",
            ));
        }
        // `/trigger` only accepts scores a player primed for that objective.
        for target in &targets {
            let primed = state
                .trigger_enabled
                .insert((objective.clone(), target.clone()));
            // `getOrCreatePlayerScore`.
            state
                .scores
                .entry((target.clone(), objective.clone()))
                .or_insert(0);
            if primed {
                tracker.track(target, 1);
            }
        }
    }
    if tracker.values.is_empty() {
        return Err(failure(
            "commands.scoreboard.players.enable.failed",
            Vec::new(),
        ));
    }
    let (shown, single) = tracker.non_zero();
    answer(
        ctx,
        if single {
            "commands.scoreboard.players.enable.success.single"
        } else {
            "commands.scoreboard.players.enable.success.multiple"
        },
        vec![objective, shown],
        tracker.values.len(),
    )
}

// ---------------------------------------------------------------------------------------------
// /bossbar
// ---------------------------------------------------------------------------------------------

fn bossbar_id(ctx: &CommandContext<Source>) -> String {
    namespaced(ctx.string("id").unwrap_or_default())
}

fn bossbar_tree() -> NodeBuilder<Source> {
    literal::<Source>("bossbar")
        .requires(gamemasters())
        .restricted(true)
        .then(
            literal("add").then(
                argument("id", ArgumentType::ResourceLocation)
                    .then(argument("name", ArgumentType::Component).executes(add_bossbar)),
            ),
        )
        .then(
            literal("get").then(
                argument("id", ArgumentType::ResourceLocation)
                    .then(literal("max").executes(|ctx| get_bossbar(ctx, BossBarKind::Max)))
                    .then(literal("value").executes(|ctx| get_bossbar(ctx, BossBarKind::Value)))
                    .then(literal("players").executes(|ctx| get_bossbar(ctx, BossBarKind::Players)))
                    .then(
                        literal("visible").executes(|ctx| get_bossbar(ctx, BossBarKind::Visible)),
                    ),
            ),
        )
        .then(literal("list").executes(list_bossbars))
        .then(
            literal("remove")
                .then(argument("id", ArgumentType::ResourceLocation).executes(remove_bossbar)),
        )
        .then(
            literal("set").then(
                argument("id", ArgumentType::ResourceLocation)
                    .then({
                        let mut color = literal("color");
                        for (name, id) in [
                            ("blue", 1),
                            ("green", 3),
                            ("pink", 0),
                            ("purple", 5),
                            ("red", 2),
                            ("white", 6),
                            ("yellow", 4),
                        ] {
                            color = color.then(
                                literal::<Source>(name)
                                    .executes(move |ctx| set_bossbar_color(ctx, id)),
                            );
                        }
                        color
                    })
                    .then(
                        literal("max").then(
                            argument("max", ArgumentType::integer_range(1, i32::MAX))
                                .executes(set_bossbar_max),
                        ),
                    )
                    .then(
                        literal("name").then(
                            argument("name", ArgumentType::Component).executes(set_bossbar_name),
                        ),
                    )
                    .then(literal("players").executes(clear_bossbar_players).then(
                        argument("targets", ArgumentType::players()).executes(set_bossbar_players),
                    ))
                    .then({
                        let mut style = literal("style");
                        for (name, id) in [
                            ("notched_6", 1),
                            ("notched_10", 2),
                            ("notched_12", 3),
                            ("notched_20", 4),
                            ("progress", 0),
                        ] {
                            style = style.then(
                                literal::<Source>(name)
                                    .executes(move |ctx| set_bossbar_style(ctx, id)),
                            );
                        }
                        style
                    })
                    .then(
                        literal("value").then(
                            argument("value", ArgumentType::integer_range(0, i32::MAX))
                                .executes(set_bossbar_value),
                        ),
                    )
                    .then(literal("visible").then(
                        argument("visible", ArgumentType::bool()).executes(set_bossbar_visible),
                    )),
            ),
        )
}

#[derive(Debug, Clone, Copy)]
enum BossBarKind {
    Max,
    Value,
    Players,
    Visible,
}

fn add_bossbar(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let id = bossbar_id(ctx);
    let name = component_arg(ctx, "name")?;
    let count = {
        let mut state = ctx.source().state.lock().unwrap();
        if state.bossbars.contains_key(&id) {
            return Err(CommandError::failed(format!(
                "A bossbar already exists with the ID '{id}'"
            )));
        }
        state.bossbars.insert(
            id.clone(),
            BossBarState {
                uuid: Uuid::new_v4(),
                name,
                progress: 0.0,
                value: 0,
                max: 100,
                color: 6,
                overlay: 0,
                visible: true,
                players: BTreeSet::new(),
            },
        );
        state.bossbars.len()
    };
    answer(ctx, "commands.bossbar.create.success", vec![id], count)
}

fn remove_bossbar(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let id = bossbar_id(ctx);
    let (bar, count) = {
        let mut state = ctx.source().state.lock().unwrap();
        let bar = state
            .bossbars
            .remove(&id)
            .ok_or_else(|| CommandError::failed(format!("No bossbar exists with the ID '{id}'")))?;
        (bar, state.bossbars.len())
    };
    if bar.visible {
        tell_bossbar(ctx, &bar, bar.viewers(), BossBarAction::Remove)?;
    }
    answer(
        ctx,
        "commands.bossbar.remove.success",
        vec![shown_text(&bar.name)],
        count,
    )
}

fn list_bossbars(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let names = {
        let state = ctx.source().state.lock().unwrap();
        java_order::identifier_map(state.bossbars.keys().cloned().collect())
    };
    if names.is_empty() {
        answer(ctx, "commands.bossbar.list.bars.none", Vec::new(), 0)
    } else {
        answer(
            ctx,
            "commands.bossbar.list.bars.some",
            vec![names.len().to_string(), names.join(", ")],
            names.len(),
        )
    }
}

fn bossbar_state(ctx: &CommandContext<Source>, id: &str) -> Result<BossBarState, CommandError> {
    ctx.source()
        .state
        .lock()
        .unwrap()
        .bossbars
        .get(id)
        .cloned()
        .ok_or_else(|| CommandError::failed(format!("No bossbar exists with the ID '{id}'")))
}

fn get_bossbar(ctx: &CommandContext<Source>, kind: BossBarKind) -> Result<i32, CommandError> {
    let id = bossbar_id(ctx);
    let bar = bossbar_state(ctx, &id)?;
    match kind {
        BossBarKind::Max => answer(
            ctx,
            "commands.bossbar.get.max",
            vec![id, bar.max.to_string()],
            bar.max as usize,
        ),
        BossBarKind::Value => answer(
            ctx,
            "commands.bossbar.get.value",
            vec![id, bar.value.to_string()],
            bar.value as usize,
        ),
        BossBarKind::Players => {
            let names: Vec<_> = {
                let state = ctx.source().state.lock().unwrap();
                bar.players
                    .iter()
                    .filter_map(|uuid| {
                        state
                            .players
                            .iter()
                            .find(|player| player.uuid == *uuid)
                            .map(|player| player.name.clone())
                    })
                    .collect()
            };
            if names.is_empty() {
                answer(ctx, "commands.bossbar.get.players.none", vec![id], 0)
            } else {
                answer(
                    ctx,
                    "commands.bossbar.get.players.some",
                    vec![id, names.len().to_string(), names.join(", ")],
                    names.len(),
                )
            }
        }
        BossBarKind::Visible => answer(
            ctx,
            if bar.visible {
                "commands.bossbar.get.visible.visible"
            } else {
                "commands.bossbar.get.visible.hidden"
            },
            vec![id],
            usize::from(bar.visible),
        ),
    }
}

fn set_bossbar_color(ctx: &CommandContext<Source>, color: i32) -> Result<i32, CommandError> {
    let id = bossbar_id(ctx);
    let bar = {
        let mut state = ctx.source().state.lock().unwrap();
        let bar = state
            .bossbars
            .get_mut(&id)
            .ok_or_else(|| CommandError::failed(format!("No bossbar exists with the ID '{id}'")))?;
        if bar.color == color {
            return Err(CommandError::failed(
                "Nothing changed. That's already the color of this bossbar",
            ));
        }
        bar.color = color;
        bar.clone()
    };
    tell_bossbar(
        ctx,
        &bar,
        bar.viewers(),
        BossBarAction::UpdateStyle {
            color: VarInt(bar.color),
            overlay: bar.overlay as u8,
        },
    )?;
    answer(ctx, "commands.bossbar.set.color.success", vec![id], 0)
}

fn set_bossbar_style(ctx: &CommandContext<Source>, overlay: i32) -> Result<i32, CommandError> {
    let id = bossbar_id(ctx);
    let bar = {
        let mut state = ctx.source().state.lock().unwrap();
        let bar = state
            .bossbars
            .get_mut(&id)
            .ok_or_else(|| CommandError::failed(format!("No bossbar exists with the ID '{id}'")))?;
        if bar.overlay == overlay {
            return Err(CommandError::failed(
                "Nothing changed. That's already the style of this bossbar",
            ));
        }
        bar.overlay = overlay;
        bar.clone()
    };
    tell_bossbar(
        ctx,
        &bar,
        bar.viewers(),
        BossBarAction::UpdateStyle {
            color: VarInt(bar.color),
            overlay: bar.overlay as u8,
        },
    )?;
    answer(ctx, "commands.bossbar.set.style.success", vec![id], 0)
}

fn set_bossbar_max(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let id = bossbar_id(ctx);
    let max = ctx.integer("max").unwrap_or(1);
    let bar = {
        let mut state = ctx.source().state.lock().unwrap();
        let bar = state
            .bossbars
            .get_mut(&id)
            .ok_or_else(|| CommandError::failed(format!("No bossbar exists with the ID '{id}'")))?;
        if bar.max == max {
            return Err(failure("commands.bossbar.set.max.unchanged", Vec::new()));
        }
        bar.max = max;
        bar.progress = (bar.value as f32 / max as f32).clamp(0.0, 1.0);
        bar.clone()
    };
    tell_bossbar(
        ctx,
        &bar,
        bar.viewers(),
        BossBarAction::UpdateProgress(bar.progress),
    )?;
    answer(
        ctx,
        "commands.bossbar.set.max.success",
        vec![id, max.to_string()],
        max as usize,
    )
}

fn set_bossbar_value(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let id = bossbar_id(ctx);
    let value = ctx.integer("value").unwrap_or(0);
    let bar = {
        let mut state = ctx.source().state.lock().unwrap();
        let bar = state
            .bossbars
            .get_mut(&id)
            .ok_or_else(|| CommandError::failed(format!("No bossbar exists with the ID '{id}'")))?;
        if bar.value == value {
            return Err(failure("commands.bossbar.set.value.unchanged", Vec::new()));
        }
        bar.value = value;
        bar.progress = (value as f32 / bar.max as f32).clamp(0.0, 1.0);
        bar.clone()
    };
    tell_bossbar(
        ctx,
        &bar,
        bar.viewers(),
        BossBarAction::UpdateProgress(bar.progress),
    )?;
    answer(
        ctx,
        "commands.bossbar.set.value.success",
        vec![id, value.to_string()],
        value as usize,
    )
}

fn set_bossbar_name(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let id = bossbar_id(ctx);
    let name = component_arg(ctx, "name")?;
    let bar = {
        let mut state = ctx.source().state.lock().unwrap();
        let bar = state
            .bossbars
            .get_mut(&id)
            .ok_or_else(|| CommandError::failed(format!("No bossbar exists with the ID '{id}'")))?;
        if bar.name == name {
            return Err(CommandError::failed(
                "Nothing changed. That's already the name of this bossbar",
            ));
        }
        bar.name = name;
        bar.clone()
    };
    tell_bossbar(
        ctx,
        &bar,
        bar.viewers(),
        BossBarAction::UpdateName(styled(&bar.name)),
    )?;
    answer(ctx, "commands.bossbar.set.name.success", vec![id], 0)
}

fn clear_bossbar_players(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    show_bossbar_to(ctx, Vec::new())
}

fn set_bossbar_players(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    // `getOptionalPlayers`: a selector that finds nobody empties the bar.
    let targets = super::commands_exec::resolve_in_optional(ctx, "targets")?;
    show_bossbar_to(ctx, targets)
}

/// `CustomBossEvent.setPlayers`: only those who come and go are told.
fn show_bossbar_to(
    ctx: &CommandContext<Source>,
    targets: Vec<EntityView>,
) -> Result<i32, CommandError> {
    let id = bossbar_id(ctx);
    let (bar, added, removed) = {
        let mut state = ctx.source().state.lock().unwrap();
        let bar = state
            .bossbars
            .get_mut(&id)
            .ok_or_else(|| CommandError::failed(format!("No bossbar exists with the ID '{id}'")))?;
        let players: BTreeSet<Uuid> = targets.iter().map(|target| target.uuid).collect();
        let added: Vec<_> = players.difference(&bar.players).copied().collect();
        let removed: Vec<_> = bar.players.difference(&players).copied().collect();
        if added.is_empty() && removed.is_empty() {
            return Err(failure(
                "commands.bossbar.set.players.unchanged",
                Vec::new(),
            ));
        }
        bar.players = players;
        (bar.clone(), added, removed)
    };
    if bar.visible {
        tell_bossbar(ctx, &bar, removed, BossBarAction::Remove)?;
        tell_bossbar(ctx, &bar, added, bar.add_action())?;
    }
    if targets.is_empty() {
        return answer(
            ctx,
            "commands.bossbar.set.players.success.none",
            vec![id],
            0,
        );
    }
    let names: Vec<_> = targets.into_iter().map(|target| target.name).collect();
    answer(
        ctx,
        "commands.bossbar.set.players.success.some",
        vec![id, names.len().to_string(), names.join(", ")],
        bar.players.len(),
    )
}

/// Sends a change of the bar to `players`; nobody else has it on their screen.
fn tell_bossbar(
    ctx: &CommandContext<Source>,
    bar: &BossBarState,
    players: Vec<Uuid>,
    action: BossBarAction,
) -> Result<(), CommandError> {
    if !players.is_empty() {
        packets(
            ctx,
            players,
            PlayerPacket::BossBar(BossBar {
                uuid: bar.uuid,
                action,
            }),
        )?;
    }
    Ok(())
}

fn set_bossbar_visible(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let id = bossbar_id(ctx);
    let visible = ctx
        .argument("visible")
        .and_then(ArgumentValue::as_bool)
        .ok_or_else(|| CommandError::failed("Missing visibility"))?;
    let bar = {
        let mut state = ctx.source().state.lock().unwrap();
        let bar = state
            .bossbars
            .get_mut(&id)
            .ok_or_else(|| CommandError::failed(format!("No bossbar exists with the ID '{id}'")))?;
        if bar.visible == visible {
            return Err(CommandError::failed(if visible {
                "Nothing changed. The bossbar is already visible"
            } else {
                "Nothing changed. The bossbar is already hidden"
            }));
        }
        bar.visible = visible;
        bar.clone()
    };
    let action = if visible {
        bar.add_action()
    } else {
        BossBarAction::Remove
    };
    tell_bossbar(ctx, &bar, bar.players.iter().copied().collect(), action)?;
    answer(
        ctx,
        if visible {
            "commands.bossbar.set.visible.success.visible"
        } else {
            "commands.bossbar.set.visible.success.hidden"
        },
        vec![id],
        0,
    )
}

// ---------------------------------------------------------------------------------------------
// /tag
// ---------------------------------------------------------------------------------------------

fn tag_tree() -> NodeBuilder<Source> {
    literal::<Source>("tag")
        .requires(gamemasters())
        .restricted(true)
        .then(
            argument("targets", ArgumentType::entities()).then(
                literal("add").then(argument("name", ArgumentType::word()).executes(add_tag)),
            ),
        )
        .then(
            argument("targets", ArgumentType::entities())
                .then(literal("list").executes(list_tags))
                .then(
                    literal("remove")
                        .then(argument("name", ArgumentType::word()).executes(remove_tag)),
                ),
        )
}

/// `/tag` takes any entity, not only players.
fn tag_targets(ctx: &CommandContext<Source>) -> Result<Vec<EntityView>, CommandError> {
    super::commands_exec::resolve_in(ctx, "targets")
}

/// Adds or removes one tag on every target; returns the names of those that changed.
fn change_tags(
    ctx: &CommandContext<Source>,
    targets: &[EntityView],
    name: &str,
    add: bool,
) -> Result<Vec<String>, CommandError> {
    let mut changed = Vec::new();
    let mut entities = Vec::new();
    {
        let mut state = ctx.source().state.lock().unwrap();
        for target in targets {
            if target.player {
                let Some(player) = state
                    .players
                    .iter_mut()
                    .find(|player| player.uuid == target.uuid)
                else {
                    continue;
                };
                let did = if add {
                    player.tags.insert(name.to_owned())
                } else {
                    player.tags.remove(name)
                };
                if did {
                    changed.push(target);
                }
            } else if state
                .entities
                .lock()
                .unwrap()
                .set_tag(target.uuid, name, add)
            {
                changed.push(target);
                entities.push((target.uuid, target.pos, target.dimension));
            }
        }
    }
    // The region that owns the entity holds the tags that are saved.
    for (uuid, pos, dimension) in entities {
        send(
            ctx.source(),
            Action::EntityTag {
                uuid,
                pos,
                dimension,
                name: name.to_owned(),
                add,
            },
        )?;
    }
    let shown = |target: &EntityView| super::names::shown(ctx.source(), target);
    Ok(changed.into_iter().map(shown).collect())
}

fn add_tag(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let targets = tag_targets(ctx)?;
    let name = ctx.string("name").unwrap_or_default().to_owned();
    let changed = change_tags(ctx, &targets, &name, true)?;
    if changed.is_empty() {
        return Err(CommandError::failed(
            "Target either already has the tag or has too many tags",
        ));
    }
    tag_feedback(
        ctx,
        &changed,
        &name,
        "commands.tag.add.success.single",
        "commands.tag.add.success.multiple",
    )
}

fn remove_tag(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let targets = tag_targets(ctx)?;
    let name = ctx.string("name").unwrap_or_default().to_owned();
    let changed = change_tags(ctx, &targets, &name, false)?;
    if changed.is_empty() {
        return Err(CommandError::failed("Target does not have this tag"));
    }
    tag_feedback(
        ctx,
        &changed,
        &name,
        "commands.tag.remove.success.single",
        "commands.tag.remove.success.multiple",
    )
}

fn tag_feedback(
    ctx: &CommandContext<Source>,
    changed: &[String],
    name: &str,
    single: &'static str,
    multiple: &'static str,
) -> Result<i32, CommandError> {
    let (key, shown) = match changed {
        [target] => (single, target.clone()),
        _ => (multiple, changed.len().to_string()),
    };
    answer(ctx, key, vec![name.to_owned(), shown], changed.len())
}

fn list_tags(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let targets = tag_targets(ctx)?;
    let (tags, tagged) = {
        let state = ctx.source().state.lock().unwrap();
        let entities = state.entities.lock().unwrap();
        let mut tags = BTreeSet::new();
        // Only entities with tags count (`ElementType.NON_ZERO`).
        let mut tagged = Vec::new();
        for target in &targets {
            let found = match state.players.iter().find(|p| p.uuid == target.uuid) {
                Some(player) => Some(&player.tags),
                None => entities.get(target.uuid).map(|entity| &*entity.tags),
            };
            if let Some(found) = found.filter(|found| !found.is_empty()) {
                tags.extend(found.iter().cloned());
                tagged.push(super::names::of(&state, &entities, target.uuid).unwrap_or_default());
            }
        }
        (java_order::string_set(tags.into_iter().collect()), tagged)
    };
    if tags.is_empty() {
        return answer(
            ctx,
            "commands.tag.list.multiple.empty",
            vec!["0".to_owned()],
            0,
        );
    }
    let (key, shown) = match tagged.as_slice() {
        [target] => ("commands.tag.list.single.success", target.clone()),
        _ => (
            "commands.tag.list.multiple.success",
            tagged.len().to_string(),
        ),
    };
    answer(
        ctx,
        key,
        vec![shown, tags.len().to_string(), tags.join(", ")],
        tags.len(),
    )
}
// ---------------------------------------------------------------------------------------------
// /team
// ---------------------------------------------------------------------------------------------

fn team_name(ctx: &CommandContext<Source>) -> String {
    ctx.string("team").unwrap_or_default().to_owned()
}

fn team_tree() -> NodeBuilder<Source> {
    literal::<Source>("team")
        .requires(gamemasters())
        .restricted(true)
        .then(
            literal("add").then(
                argument("team", ArgumentType::word())
                    .executes(add_team)
                    .then(argument("displayName", ArgumentType::Component).executes(add_team)),
            ),
        )
        .then(
            literal("empty").then(
                argument("team", ArgumentType::opaque("minecraft:team")).executes(empty_team),
            ),
        )
        .then(
            literal("join").then(
                argument("team", ArgumentType::opaque("minecraft:team"))
                    // `/team join <team>` joins the executing entity.
                    .executes(join_team)
                    .then(
                        argument("members", ArgumentType::ScoreHolder { multiple: true })
                            .executes(join_team),
                    ),
            ),
        )
        .then(literal("leave").then(
            argument("members", ArgumentType::ScoreHolder { multiple: true }).executes(leave_team),
        ))
        .then(
            literal("list")
                .executes(list_teams)
                .then(argument("team", ArgumentType::opaque("minecraft:team")).executes(list_team)),
        )
        .then(
            literal("modify").then(
                argument("team", ArgumentType::opaque("minecraft:team"))
                    .then(
                        literal("color")
                            .then(
                                literal::<Source>("reset")
                                    .executes(|ctx| team_modify(ctx, TeamModify::ColorReset)),
                            )
                            .then(
                                argument("value", ArgumentType::opaque("minecraft:team_color"))
                                    .suggests(|_ctx, builder| {
                                        for (name, _) in TEAM_COLORS {
                                            builder.suggest_matching(name);
                                        }
                                    })
                                    .executes(|ctx| team_modify(ctx, TeamModify::ColorValue)),
                            ),
                    )
                    .then(
                        literal("displayName").then(
                            argument("displayName", ArgumentType::Component)
                                .executes(|ctx| team_modify(ctx, TeamModify::DisplayName)),
                        ),
                    )
                    .then(
                        literal("friendlyFire").then(
                            argument("allowed", ArgumentType::bool())
                                .executes(|ctx| team_modify(ctx, TeamModify::FriendlyFire)),
                        ),
                    )
                    .then(
                        literal("prefix").then(
                            argument("prefix", ArgumentType::Component)
                                .executes(|ctx| team_modify(ctx, TeamModify::Prefix)),
                        ),
                    )
                    .then(
                        literal("suffix").then(
                            argument("suffix", ArgumentType::Component)
                                .executes(|ctx| team_modify(ctx, TeamModify::Suffix)),
                        ),
                    )
                    .then(
                        literal("seeFriendlyInvisibles").then(
                            argument("allowed", ArgumentType::bool()).executes(|ctx| {
                                team_modify(ctx, TeamModify::SeeFriendlyInvisibles)
                            }),
                        ),
                    )
                    .then(rule_literal(
                        "nametagVisibility",
                        &VISIBILITY,
                        TeamModify::NametagVisibility,
                    ))
                    .then(rule_literal(
                        "collisionRule",
                        &COLLISION,
                        TeamModify::CollisionRule,
                    ))
                    .then(rule_literal(
                        "deathMessageVisibility",
                        &VISIBILITY,
                        TeamModify::DeathMessageVisibility,
                    )),
            ),
        )
        .then(
            literal("remove").then(
                argument("team", ArgumentType::opaque("minecraft:team")).executes(remove_team),
            ),
        )
}

/// One literal per accepted value under `nametagVisibility`, `deathMessageVisibility` or
/// `collisionRule`: siblings, as in commands.json (they used to be nested under the first one,
/// which made every value but the first unreachable).
fn rule_literal(
    name: &'static str,
    values: &[&'static str],
    make: fn(&'static str) -> TeamModify,
) -> NodeBuilder<Source> {
    let mut node = literal::<Source>(name);
    for value in values {
        let value: &'static str = value;
        node =
            node.then(literal::<Source>(value).executes(move |ctx| team_modify(ctx, make(value))));
    }
    node
}

const VISIBILITY: [&str; 4] = ["always", "hideForOtherTeams", "hideForOwnTeam", "never"];
const COLLISION: [&str; 4] = ["always", "never", "pushOtherTeams", "pushOwnTeam"];

#[derive(Debug, Clone, Copy)]
enum TeamModify {
    ColorReset,
    ColorValue,
    DisplayName,
    FriendlyFire,
    Prefix,
    Suffix,
    SeeFriendlyInvisibles,
    NametagVisibility(&'static str),
    CollisionRule(&'static str),
    DeathMessageVisibility(&'static str),
}

/// The wire id of a name tag visibility or collision rule (`always`, `never`, then the two
/// team-relative values in vanilla order).
fn rule_id(value: &str) -> i32 {
    match value {
        "never" => 1,
        "hideForOtherTeams" | "pushOtherTeams" => 2,
        "hideForOwnTeam" | "pushOwnTeam" => 3,
        _ => 0,
    }
}

/// `Team.Visibility.getDisplayName` and `Team.CollisionRule.getDisplayName`.
fn rule_name(value: &str) -> &'static str {
    match value {
        "never" => "Never",
        "hideForOtherTeams" => "Hide for other teams",
        "hideForOwnTeam" => "Hide for own team",
        "pushOtherTeams" => "Push other teams",
        "pushOwnTeam" => "Push own team",
        _ => "Always",
    }
}

pub(super) fn team_params(team: &TeamState) -> TeamParams {
    TeamParams {
        display_name: styled(&team.display_name),
        prefix: styled(&team.prefix),
        suffix: styled(&team.suffix),
        nametag_visibility: VarInt(rule_id(&team.nametag_visibility)),
        collision_rule: VarInt(rule_id(&team.collision_rule)),
        color: (0..=15).contains(&team.color).then_some(VarInt(team.color)),
        options: u8::from(team.friendly_fire) | (u8::from(team.see_friendly_invisibles) << 1),
    }
}

/// A new, empty team; its members are sent with separate join packets.
fn team_add_packet(name: &str, team: &TeamState) -> PlayerTeam {
    PlayerTeam {
        name: name.to_owned(),
        action: TeamAction::Add {
            params: team_params(team),
            players: Vec::new(),
        },
    }
}

/// New settings for a team the client already has.
fn team_packet(name: &str, team: &TeamState) -> PlayerTeam {
    PlayerTeam {
        name: name.to_owned(),
        action: TeamAction::Change(team_params(team)),
    }
}

fn add_team(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let name = team_name(ctx);
    let display = ctx
        .string("displayName")
        .map(|raw| resolved(ctx, raw))
        .transpose()?
        .unwrap_or_else(|| name.clone());
    let (team, count) = {
        let mut state = ctx.source().state.lock().unwrap();
        if state.teams.contains_key(&name) {
            return Err(CommandError::failed("A team already exists by that name"));
        }
        let team = TeamState {
            display_name: display,
            color: -1,
            prefix: String::new(),
            suffix: String::new(),
            friendly_fire: true,
            see_friendly_invisibles: true,
            nametag_visibility: "always".into(),
            collision_rule: "always".into(),
            death_message_visibility: "always".into(),
            members: BTreeSet::new(),
        };
        state.teams.insert(name.clone(), team.clone());
        (team, state.teams.len())
    };
    packets(
        ctx,
        Vec::new(),
        PlayerPacket::PlayerTeam(team_add_packet(&name, &team)),
    )?;
    answer(ctx, "commands.team.add.success", vec![name], count)
}

fn remove_team(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let name = team_name(ctx);
    let (display, count) = {
        let mut state = ctx.source().state.lock().unwrap();
        let team = state
            .teams
            .remove(&name)
            .ok_or_else(|| CommandError::failed(format!("Unknown team '{name}'")))?;
        for player in &mut state.players {
            if team.members.contains(&player.name) {
                player.team = None;
            }
        }
        (team.display_name, state.teams.len())
    };
    packets(
        ctx,
        Vec::new(),
        PlayerPacket::PlayerTeam(PlayerTeam {
            name,
            action: TeamAction::Remove,
        }),
    )?;
    answer(ctx, "commands.team.remove.success", vec![display], count)
}

fn empty_team(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let name = team_name(ctx);
    let members = {
        let mut state = ctx.source().state.lock().unwrap();
        let team = state
            .teams
            .get_mut(&name)
            .ok_or_else(|| CommandError::failed(format!("Unknown team '{name}'")))?;
        if team.members.is_empty() {
            return Err(CommandError::failed(
                "Nothing changed. That team is already empty",
            ));
        }
        let members = std::mem::take(&mut team.members);
        for player in &mut state.players {
            if members.contains(&player.name) {
                player.team = None;
            }
        }
        members
    };
    let count = members.len();
    packets(
        ctx,
        Vec::new(),
        PlayerPacket::PlayerTeam(PlayerTeam {
            name: name.clone(),
            action: TeamAction::Leave(members.into_iter().collect()),
        }),
    )?;
    answer(
        ctx,
        "commands.team.empty.success",
        vec![count.to_string(), name],
        count,
    )
}

/// The scoreboard names a team command acts on; without any, whoever runs it.
fn team_members(ctx: &CommandContext<Source>) -> Result<Vec<String>, CommandError> {
    if ctx.argument("members").is_some() {
        return holders(ctx, "members");
    }
    let source = ctx.source();
    let myself = (source.uuid).ok_or_else(|| failure("permissions.requires.entity", Vec::new()))?;
    let state = source.state.lock().unwrap();
    let player = state.players.iter().find(|player| player.uuid == myself);
    Ok(vec![player.map_or_else(
        || myself.to_string(),
        |player| player.name.clone(),
    )])
}

fn join_team(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let name = team_name(ctx);
    if !ctx.source().state.lock().unwrap().teams.contains_key(&name) {
        return Err(failure("team.notFound", vec![name]));
    }
    let members = team_members(ctx)?;
    {
        let mut state = ctx.source().state.lock().unwrap();
        for (other, team) in &mut state.teams {
            team.members.retain(|member| !members.contains(member));
            if *other == name {
                team.members.extend(members.iter().cloned());
            }
        }
        for player in &mut state.players {
            if members.contains(&player.name) {
                player.team = Some(name.clone());
            }
        }
    }
    packets(
        ctx,
        Vec::new(),
        PlayerPacket::PlayerTeam(PlayerTeam {
            name: name.clone(),
            action: TeamAction::Join(members.clone()),
        }),
    )?;
    let (shown, single) = Tracker::of(&members, 1).non_zero();
    answer(
        ctx,
        if single {
            "commands.team.join.success.single"
        } else {
            "commands.team.join.success.multiple"
        },
        vec![shown, name],
        members.len(),
    )
}

fn leave_team(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let members = team_members(ctx)?;
    // Clients drop a name from the team the packet names, so each team gets its own.
    let mut left: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut tracker = Tracker::default();
    {
        let mut state = ctx.source().state.lock().unwrap();
        for member in &members {
            let team = (state.teams.iter_mut())
                .find_map(|(name, team)| team.members.remove(member).then(|| name.clone()));
            tracker.track(member, i32::from(team.is_some()));
            if let Some(team) = team {
                left.entry(team).or_default().push(member.clone());
            }
        }
        for player in &mut state.players {
            if members.contains(&player.name) {
                player.team = None;
            }
        }
    }
    for (name, members) in left {
        packets(
            ctx,
            Vec::new(),
            PlayerPacket::PlayerTeam(PlayerTeam {
                name,
                action: TeamAction::Leave(members),
            }),
        )?;
    }
    let (shown, single) = tracker.non_zero();
    feedback(
        ctx,
        if single {
            "commands.team.leave.success.single"
        } else {
            "commands.team.leave.success.multiple"
        },
        vec![shown],
    )?;
    Ok(tracker.total())
}

fn list_teams(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let names = {
        let state = ctx.source().state.lock().unwrap();
        java_order::open_map(state.teams.keys().cloned().collect(), 0.75)
    };
    if names.is_empty() {
        answer(ctx, "commands.team.list.teams.empty", Vec::new(), 0)
    } else {
        answer(
            ctx,
            "commands.team.list.teams.success",
            vec![names.len().to_string(), names.join(", ")],
            names.len(),
        )
    }
}

fn list_team(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let name = team_name(ctx);
    let names = {
        let state = ctx.source().state.lock().unwrap();
        let team = state
            .teams
            .get(&name)
            .ok_or_else(|| CommandError::failed(format!("Unknown team '{name}'")))?;
        java_order::string_set(team.members.iter().cloned().collect())
    };
    if names.is_empty() {
        answer(ctx, "commands.team.list.members.empty", vec![name], 0)
    } else {
        answer(
            ctx,
            "commands.team.list.members.success",
            vec![name, names.len().to_string(), names.join(", ")],
            names.len(),
        )
    }
}

fn team_modify(ctx: &CommandContext<Source>, option: TeamModify) -> Result<i32, CommandError> {
    let name = team_name(ctx);
    let key = match option {
        TeamModify::ColorReset | TeamModify::ColorValue => "commands.team.option.color.success",
        TeamModify::DisplayName => "commands.team.option.name.success",
        TeamModify::FriendlyFire => "commands.team.option.friendlyfire.enabled",
        TeamModify::Prefix => "commands.team.option.prefix.success",
        TeamModify::Suffix => "commands.team.option.suffix.success",
        TeamModify::SeeFriendlyInvisibles => "commands.team.option.seeFriendlyInvisibles.enabled",
        TeamModify::NametagVisibility(_) => "commands.team.option.nametagVisibility.success",
        TeamModify::CollisionRule(_) => "commands.team.option.collisionRule.success",
        TeamModify::DeathMessageVisibility(_) => {
            "commands.team.option.deathMessageVisibility.success"
        }
    };
    // Filling in a component looks at the state, which the change below holds.
    let shown = match option {
        TeamModify::DisplayName => component_arg(ctx, "displayName")?,
        TeamModify::Prefix => component_arg(ctx, "prefix")?,
        TeamModify::Suffix => component_arg(ctx, "suffix")?,
        _ => String::new(),
    };
    let args;
    let team = {
        let mut state = ctx.source().state.lock().unwrap();
        let team = state
            .teams
            .get_mut(&name)
            .ok_or_else(|| CommandError::failed(format!("Unknown team '{name}'")))?;
        match option {
            TeamModify::ColorReset => {
                if team.color == -1 {
                    return Err(CommandError::failed(
                        "Nothing changed. That team already has that color",
                    ));
                }
                team.color = -1;
                args = vec![name.clone()];
            }
            TeamModify::ColorValue => {
                let raw = ctx.string("value").unwrap_or_default();
                let Some(color) = color_id(raw) else {
                    return Err(CommandError::Syntax(
                        ferrite_command::CommandSyntaxError::new(
                            "argument.color.invalid",
                            vec![raw.to_owned()],
                            format!("Unknown color '{raw}'"),
                        ),
                    ));
                };
                if team.color == color {
                    return Err(CommandError::failed(
                        "Nothing changed. That team already has that color",
                    ));
                }
                team.color = color;
                args = vec![name.clone(), raw.to_owned()];
            }
            TeamModify::DisplayName => {
                let display = shown;
                if team.display_name == display {
                    return Err(failure("commands.team.option.name.unchanged", Vec::new()));
                }
                team.display_name = display;
                args = vec![name.clone()];
            }
            TeamModify::FriendlyFire => {
                let allowed = ctx
                    .argument("allowed")
                    .and_then(ArgumentValue::as_bool)
                    .unwrap_or(true);
                if team.friendly_fire == allowed {
                    let key = if allowed {
                        "commands.team.option.friendlyfire.alreadyEnabled"
                    } else {
                        "commands.team.option.friendlyfire.alreadyDisabled"
                    };
                    return Err(failure(key, Vec::new()));
                }
                team.friendly_fire = allowed;
                args = vec![name.clone()];
            }
            TeamModify::Prefix => {
                team.prefix = shown;
                args = vec![styled(&team.prefix).0];
            }
            TeamModify::Suffix => {
                team.suffix = shown;
                args = vec![styled(&team.suffix).0];
            }
            TeamModify::SeeFriendlyInvisibles => {
                let allowed = ctx
                    .argument("allowed")
                    .and_then(ArgumentValue::as_bool)
                    .unwrap_or(true);
                if team.see_friendly_invisibles == allowed {
                    let key = if allowed {
                        "commands.team.option.seeFriendlyInvisibles.alreadyEnabled"
                    } else {
                        "commands.team.option.seeFriendlyInvisibles.alreadyDisabled"
                    };
                    return Err(failure(key, Vec::new()));
                }
                team.see_friendly_invisibles = allowed;
                args = vec![name.clone()];
            }
            TeamModify::NametagVisibility(value) => {
                if team.nametag_visibility == value {
                    return Err(failure(
                        "commands.team.option.nametagVisibility.unchanged",
                        Vec::new(),
                    ));
                }
                team.nametag_visibility = value.to_owned();
                args = vec![name.clone(), rule_name(value).to_owned()];
            }
            TeamModify::CollisionRule(value) => {
                if team.collision_rule == value {
                    return Err(failure(
                        "commands.team.option.collisionRule.unchanged",
                        Vec::new(),
                    ));
                }
                team.collision_rule = value.to_owned();
                args = vec![name.clone(), rule_name(value).to_owned()];
            }
            TeamModify::DeathMessageVisibility(value) => {
                if team.death_message_visibility == value {
                    return Err(failure(
                        "commands.team.option.deathMessageVisibility.unchanged",
                        Vec::new(),
                    ));
                }
                team.death_message_visibility = value.to_owned();
                args = vec![name.clone(), rule_name(value).to_owned()];
            }
        }
        team.clone()
    };
    let key = match option {
        TeamModify::ColorReset => "commands.team.option.color.clear.success",
        TeamModify::FriendlyFire if !team.friendly_fire => {
            "commands.team.option.friendlyfire.disabled"
        }
        TeamModify::SeeFriendlyInvisibles if !team.see_friendly_invisibles => {
            "commands.team.option.seeFriendlyInvisibles.disabled"
        }
        _ => key,
    };
    packets(
        ctx,
        Vec::new(),
        PlayerPacket::PlayerTeam(team_packet(&name, &team)),
    )?;
    // Only the prefix and suffix count as a success with a value.
    let result = matches!(option, TeamModify::Prefix | TeamModify::Suffix);
    answer(ctx, key, args, usize::from(result))
}

#[cfg(test)]
mod tests {
    use super::super::commands::{Action, GameState};
    use super::*;
    use ferrite_protocol::types::PlainText;
    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

    const ALICE: u128 = 1;

    fn source(permission: u8) -> (Source, UnboundedReceiver<Action>) {
        let mut state = GameState::default();
        state.join(Uuid::from_u128(ALICE), "Alice".into(), 1, 20);
        let (actions, received) = unbounded_channel();
        (
            Source {
                permission,
                origin: [0.0, 64.0, 0.0],
                yaw: 0.0,
                pitch: 0.0,
                uuid: Some(Uuid::from_u128(ALICE)),
                name: Some("Alice".into()),
                state: std::sync::Arc::new(std::sync::Mutex::new(state)),
                actions,
                anchor: ferrite_command::EntityAnchor::Feet,
                dimension: crate::game::Dimension::Overworld,
                world: None,
                dimensions: None,
                admin: None,
                tree: None,
                function_depth: 0,
                silent: false,
                editor: None,
            },
            received,
        )
    }

    fn execute(
        tree: &CommandDispatcher<Source>,
        source: Source,
        received: &mut UnboundedReceiver<Action>,
        input: &str,
    ) -> Vec<Action> {
        tree.execute(input, source)
            .unwrap_or_else(|error| panic!("{input}: {error}"));
        std::iter::from_fn(|| received.try_recv().ok()).collect()
    }

    fn feedback_text(actions: &[Action]) -> Vec<&str> {
        actions
            .iter()
            .filter_map(|action| match action {
                Action::Feedback(feedback) => Some(feedback.text.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn scoreboard_objectives_and_players() {
        let tree = super::super::commands::dispatcher();
        let (source, mut received) = source(2);
        let actions = execute(
            &tree,
            source.clone(),
            &mut received,
            "scoreboard objectives add points dummy",
        );
        assert_eq!(
            feedback_text(&actions),
            vec!["Created new objective [points]"]
        );
        assert!(actions.iter().any(|action| matches!(
            action,
            Action::Packets {
                packet: PlayerPacket::SetObjective(_),
                ..
            }
        )));
        let state = source.state.clone();
        assert!(state.lock().unwrap().objectives.contains_key("points"));

        let actions = execute(
            &tree,
            source.clone(),
            &mut received,
            "scoreboard players set @s points 7",
        );
        assert_eq!(feedback_text(&actions), vec!["Set [points] for Alice to 7"]);
        assert!(actions.iter().any(|action| matches!(
            action,
            Action::Packets {
                packet: PlayerPacket::SetScore(_),
                ..
            }
        )));

        let actions = execute(
            &tree,
            source.clone(),
            &mut received,
            "scoreboard objectives list",
        );
        assert_eq!(
            feedback_text(&actions),
            vec!["There are 1 objective(s): [points]"]
        );

        let error = tree
            .execute("scoreboard objectives add points dummy", source.clone())
            .unwrap_err();
        assert!(error.to_string().contains("already exists"));
        let error = tree
            .execute("scoreboard players set @s missing 1", source)
            .unwrap_err();
        assert!(error.to_string().contains("Unknown scoreboard objective"));
        let (guest, _) = self::source(1);
        assert!(tree.execute("scoreboard objectives list", guest).is_err());
    }

    #[test]
    fn bossbar_creates_updates_and_lists() {
        let tree = super::super::commands::dispatcher();
        let (source, mut received) = source(2);
        let actions = execute(
            &tree,
            source.clone(),
            &mut received,
            "bossbar add minecraft:test {\"text\":\"Boss\"}",
        );
        assert_eq!(
            feedback_text(&actions),
            vec!["Created custom bossbar [Boss]"]
        );
        // Nobody has it on their screen until the command names players.
        assert!(
            !(actions.iter()).any(|action| matches!(action, Action::Packets { .. })),
            "{actions:?}"
        );
        let actions = execute(
            &tree,
            source.clone(),
            &mut received,
            "bossbar set minecraft:test players @a",
        );
        assert_eq!(
            feedback_text(&actions),
            vec!["Custom bossbar [Boss] now has 1 player(s): Alice"]
        );
        let alice = source.uuid.unwrap();
        assert!(actions.iter().any(|action| matches!(
            action,
            Action::Packets {
                targets,
                packet: PlayerPacket::BossBar(BossBar { action: BossBarAction::Add { color, .. }, .. }),
            } if *targets == [alice] && color.0 == 6
        )));
        let error = tree
            .execute("bossbar set minecraft:test players @a", source.clone())
            .unwrap_err();
        assert!(error.to_string().contains("already on the bossbar"));
        let actions = execute(
            &tree,
            source.clone(),
            &mut received,
            "bossbar set minecraft:test value 50",
        );
        assert_eq!(
            feedback_text(&actions),
            vec!["Custom bossbar [Boss] has changed value to 50"]
        );
        let actions = execute(&tree, source.clone(), &mut received, "bossbar list");
        assert_eq!(
            feedback_text(&actions),
            vec!["There are 1 custom bossbar(s) active: [Boss]"]
        );
        let error = tree
            .execute("bossbar remove minecraft:missing", source)
            .unwrap_err();
        assert!(error.to_string().contains("No bossbar exists"));
    }

    #[test]
    fn names_and_prefixes_keep_their_style_for_clients_and_read_plainly_in_answers() {
        let tree = super::super::commands::dispatcher();
        let (source, mut received) = source(2);
        let actions = execute(
            &tree,
            source.clone(),
            &mut received,
            "scoreboard objectives add points dummy {text:\"Points\",color:\"red\"}",
        );
        assert_eq!(
            feedback_text(&actions),
            vec!["Created new objective [Points]"]
        );
        let red = PlainText::rich("{text:\"Points\",color:\"red\"}");
        assert!(actions.iter().any(|action| matches!(
            action,
            Action::Packets { packet: PlayerPacket::SetObjective(packet), .. }
                if packet.display_name.as_ref() == Some(&red)
        )));
        execute(
            &tree,
            source.clone(),
            &mut received,
            "team add a \"A team\"",
        );
        let actions = execute(
            &tree,
            source,
            &mut received,
            "team modify a prefix [\"[\",{text:\"VIP\",bold:true},\"] \"]",
        );
        assert_eq!(feedback_text(&actions), vec!["Team prefix set to [VIP] "]);
    }

    #[test]
    fn tags_reach_entities_that_are_not_players() {
        let tree = super::super::commands::dispatcher();
        let (source, mut received) = source(2);
        let pig = Uuid::from_u128(0x7a6);
        source
            .state
            .lock()
            .unwrap()
            .entities
            .lock()
            .unwrap()
            .insert(super::super::entity_index::CommandEntity {
                called: Default::default(),
                uuid: pig,
                network_id: 7,
                kind: ferrite_data::entity_props::by_name("minecraft:pig")
                    .unwrap()
                    .id,
                pos: [1.0, 64.0, 1.0],
                yaw: 0.0,
                pitch: 0.0,
                dimension: super::super::Dimension::Overworld,
                tags: Default::default(),
                custom_name: None,
                health: Some(10.0),
                attacker: None,
                owner: None,
                leasher: None,
                target: None,
            });
        let actions = execute(
            &tree,
            source.clone(),
            &mut received,
            "tag @e[type=pig] add herd",
        );
        assert!(actions.iter().any(|action| matches!(
            action,
            Action::EntityTag { uuid, name, add: true, .. } if *uuid == pig && name == "herd"
        )));
        let state = source.state.lock().unwrap();
        assert!(state.players[0].tags.is_empty());
        assert!(
            state
                .entities
                .lock()
                .unwrap()
                .get(pig)
                .unwrap()
                .tags
                .contains("herd")
        );
    }

    #[test]
    fn tags_add_list_and_remove() {
        let tree = super::super::commands::dispatcher();
        let (source, mut received) = source(2);
        let actions = execute(&tree, source.clone(), &mut received, "tag @s add veteran");
        assert_eq!(
            feedback_text(&actions),
            vec!["Added tag 'veteran' to Alice"]
        );
        let actions = execute(&tree, source.clone(), &mut received, "tag @s list");
        assert_eq!(feedback_text(&actions), vec!["Alice has 1 tag(s): veteran"]);
        let error = tree
            .execute("tag @s add veteran", source.clone())
            .unwrap_err();
        assert!(error.to_string().contains("already has the tag"));
        let actions = execute(&tree, source, &mut received, "tag @s remove veteran");
        assert_eq!(
            feedback_text(&actions),
            vec!["Removed tag 'veteran' from Alice"]
        );
    }

    #[test]
    fn teams_add_join_and_modify() {
        let tree = super::super::commands::dispatcher();
        let (source, mut received) = source(2);
        let actions = execute(&tree, source.clone(), &mut received, "team add red");
        assert_eq!(feedback_text(&actions), vec!["Created team [red]"]);
        let actions = execute(&tree, source.clone(), &mut received, "team join red @s");
        assert_eq!(feedback_text(&actions), vec!["Added Alice to team [red]"]);
        let state = source.state.clone();
        assert_eq!(
            state
                .lock()
                .unwrap()
                .players
                .iter()
                .find(|player| player.uuid == Uuid::from_u128(ALICE))
                .unwrap()
                .team
                .as_deref(),
            Some("red")
        );
        let actions = execute(
            &tree,
            source.clone(),
            &mut received,
            "team modify red color dark_red",
        );
        assert_eq!(
            feedback_text(&actions),
            vec!["Updated the color for team [red] to dark_red"]
        );
        let error = tree.execute("team add red", source.clone()).unwrap_err();
        assert!(error.to_string().contains("already exists"));
        let error = tree.execute("team join missing @s", source).unwrap_err();
        assert!(error.to_string().contains("Unknown team"));
    }

    /// What `/execute store result` reads and what is said, as a vanilla 26.3 server has them.
    #[test]
    fn results_and_answers_match_vanilla() {
        let tree = super::super::commands::dispatcher();
        let (source, mut received) = source(2);
        for (command, result, said) in [
            (
                "scoreboard objectives add hp health \"Life\"",
                1,
                "Created new objective [Life]",
            ),
            (
                "scoreboard objectives add n dummy",
                2,
                "Created new objective [n]",
            ),
            ("scoreboard objectives modify n displayname \"n\"", 0, ""),
            ("scoreboard players set a n 7", 7, "Set [n] for a to 7"),
            (
                "scoreboard players set b n 0",
                0,
                "Set [n] for 0 entities to 0",
            ),
            (
                "scoreboard players add * n 2",
                11,
                "Added 2 to [n] for 2 entities",
            ),
            ("scoreboard players get b n", 2, "b has 2 [n]"),
            ("scoreboard players reset a", 1, "Reset all scores for a"),
            ("scoreboard objectives remove n", 1, "Removed objective [n]"),
            ("team add red \"Reds\"", 1, "Created team [Reds]"),
            ("team join red abc", 1, "Added abc to team [Reds]"),
            ("team list red", 1, "Team [Reds] has 1 member(s): abc"),
            ("team leave abc", 1, "Removed abc from any team"),
            ("team leave abc", 0, "Removed 0 members from any team"),
            (
                "team modify red collisionRule never",
                0,
                "Collision rule for team [Reds] is now \"Never\"",
            ),
            ("team remove red", 0, "Removed team [Reds]"),
            ("bossbar add a \"A\"", 1, "Created custom bossbar [A]"),
            (
                "bossbar set a max 50",
                50,
                "Custom bossbar [A] has changed maximum to 50",
            ),
            ("bossbar remove a", 0, "Removed custom bossbar [A]"),
        ] {
            assert_eq!(
                tree.execute(command, source.clone()).unwrap(),
                result,
                "{command}"
            );
            let actions: Vec<_> = std::iter::from_fn(|| received.try_recv().ok()).collect();
            assert_eq!(feedback_text(&actions).concat(), said, "{command}");
        }
        for (command, error) in [
            (
                "scoreboard players set a hp 1",
                "Scoreboard objective 'hp' is read-only",
            ),
            (
                "scoreboard players get a hp",
                "Can't get value of hp for a; none is set",
            ),
            ("team join nope a", "Unknown team 'nope'"),
        ] {
            let said = tree.execute(command, source.clone()).unwrap_err();
            assert_eq!(said.to_string(), error, "{command}");
        }
    }

    #[test]
    fn team_options_accept_every_value_and_join_defaults_to_self() {
        let tree = super::super::commands::dispatcher();
        let (source, mut received) = source(2);
        execute(&tree, source.clone(), &mut received, "team add red");
        // Regression: the 2nd..4th value of each option used to be nested under the first
        // literal (`nametagVisibility always never`), so `... never` did not parse.
        for input in [
            "team modify red nametagVisibility hideForOtherTeams",
            "team modify red nametagVisibility hideForOwnTeam",
            "team modify red nametagVisibility never",
            "team modify red nametagVisibility always",
            "team modify red deathMessageVisibility never",
            "team modify red deathMessageVisibility hideForOwnTeam",
            "team modify red collisionRule never",
            "team modify red collisionRule pushOtherTeams",
            "team modify red collisionRule pushOwnTeam",
        ] {
            execute(&tree, source.clone(), &mut received, input);
        }
        assert_eq!(
            source.state.lock().unwrap().teams["red"].collision_rule,
            "pushOwnTeam"
        );
        assert!(
            tree.execute(
                "team modify red nametagVisibility always never",
                source.clone()
            )
            .is_err(),
            "the nested forms are gone"
        );
        // `team join <team>` joins the executing entity.
        let actions = execute(&tree, source.clone(), &mut received, "team join red");
        assert_eq!(feedback_text(&actions), vec!["Added Alice to team [red]"]);
    }

    #[test]
    fn scoreboard_display_settings_are_stored_and_reported() {
        let tree = super::super::commands::dispatcher();
        let (source, mut received) = source(2);
        let mut run = |command: &str| {
            let actions = execute(&tree, source.clone(), &mut received, command);
            feedback_text(&actions)
                .into_iter()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        run("scoreboard objectives add points dummy");
        assert_eq!(
            run("scoreboard objectives modify points displayautoupdate true"),
            vec!["Enabled display auto-update for objective points"]
        );
        assert!(
            source
                .state
                .lock()
                .unwrap()
                .more
                .objective_auto_update
                .contains("points")
        );
        assert_eq!(
            run("scoreboard objectives modify points displayautoupdate false"),
            vec!["Disabled display auto-update for objective points"]
        );
        assert_eq!(
            run("scoreboard objectives modify points numberformat blank"),
            vec!["Changed default number format of objective points"]
        );
        assert_eq!(
            source.state.lock().unwrap().more.objective_number_format["points"],
            NumberFormat::Blank
        );
        assert_eq!(
            run("scoreboard objectives modify points numberformat"),
            vec!["Cleared default number format of objective points"]
        );
        assert_eq!(
            run("scoreboard players display name Alice points \"Boss\""),
            vec!["Changed display name to Boss for Alice in [points]"]
        );
        assert_eq!(
            source.state.lock().unwrap().more.score_display_name
                [&("Alice".to_owned(), "points".to_owned())],
            "Boss"
        );
        assert_eq!(
            run("scoreboard players display name Alice points"),
            vec!["Cleared display name for Alice in [points]"]
        );
        assert_eq!(
            run("scoreboard players display numberformat Alice points fixed \"x\""),
            vec!["Changed number format for Alice in [points]"]
        );
        assert_eq!(
            run("scoreboard players display numberformat Alice points"),
            vec!["Cleared number format for Alice in [points]"]
        );
        assert!(
            source
                .state
                .lock()
                .unwrap()
                .more
                .score_number_format
                .is_empty()
        );
    }

    #[test]
    fn number_formats_reach_the_wire() {
        let tree = super::super::commands::dispatcher();
        let (source, mut received) = source(2);
        let mut packets = |command: &str| {
            execute(&tree, source.clone(), &mut received, command)
                .into_iter()
                .filter_map(|action| match action {
                    Action::Packets { packet, .. } => Some(packet),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        packets("scoreboard objectives add points dummy");
        let sent = packets("scoreboard objectives modify points numberformat fixed \"n/a\"");
        assert!(sent.iter().any(|p| matches!(p,
            PlayerPacket::SetObjective(o) if o.mode == 2
                && o.number_format == Some(NumberFormat::Fixed(PlainText("n/a".into()))))));
        let sent = packets(
            "scoreboard objectives modify points numberformat styled {color:\"red\",bold:true}",
        );
        assert!(sent.iter().any(|p| matches!(p,
            PlayerPacket::SetObjective(o) if o.number_format == Some(NumberFormat::Styled(
                NumberStyle { color: Some("red".into()), bold: Some(true), ..NumberStyle::default() })))));
        let sent = packets("scoreboard players display numberformat Alice points blank");
        assert!(sent.iter().any(|p| matches!(p,
            PlayerPacket::SetScore(s) if s.entity == "Alice" && s.number_format == Some(NumberFormat::Blank))));
        let sent = packets("scoreboard players display name Alice points \"Boss\"");
        assert!(sent.iter().any(|p| matches!(p,
            PlayerPacket::SetScore(s) if s.display_name == Some(PlainText("Boss".into()))
                && s.number_format == Some(NumberFormat::Blank))));
        // Clearing sends no format.
        let sent = packets("scoreboard players display numberformat Alice points");
        assert!(sent.iter().any(|p| matches!(p,
            PlayerPacket::SetScore(s) if s.number_format.is_none())));
        // A plain score update keeps the stored display settings.
        let sent = packets("scoreboard players set Alice points 5");
        assert!(sent.iter().any(|p| matches!(p,
            PlayerPacket::SetScore(s) if s.display_name == Some(PlainText("Boss".into())))));
    }

    #[test]
    fn team_color_uses_team_color_argument_and_reset_literal() {
        let tree = super::super::commands::dispatcher();
        let (source, mut received) = source(2);
        execute(&tree, source.clone(), &mut received, "team add red");
        let suggestions = tree.suggest("team modify red color ", source.clone());
        assert!(suggestions.texts().contains(&"dark_red"), "{suggestions:?}");
        let actions = execute(
            &tree,
            source.clone(),
            &mut received,
            "team modify red color dark_red",
        );
        assert_eq!(
            feedback_text(&actions),
            vec!["Updated the color for team [red] to dark_red"]
        );
        assert_eq!(source.state.lock().unwrap().teams["red"].color, 4);
        let actions = execute(
            &tree,
            source.clone(),
            &mut received,
            "team modify red color reset",
        );
        assert_eq!(
            feedback_text(&actions),
            vec!["Cleared the color for team [red]"]
        );
        assert_eq!(source.state.lock().unwrap().teams["red"].color, -1);
        let error = tree
            .execute("team modify red color bogus", source)
            .unwrap_err();
        assert!(
            error.to_string().starts_with("Unknown color 'bogus'"),
            "{error}"
        );
    }
}
