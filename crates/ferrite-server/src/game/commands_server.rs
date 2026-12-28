//! Server-facing commands: `/locate`, `/reload`, `/datapack`, `/help`, `/schedule` and
//! `/trigger`.
//!
//! `/locate biome`, `/locate structure`, and `/locate poi` query the configured chunk
//! generator and report vanilla's `not_found` translation key when absent or unconfigured.

use super::commands::{Action, Feedback, Source, failure, player_only, send};
use ferrite_command::{
    ArgumentType, CommandContext, CommandDispatcher, CommandError, NodeBuilder, argument,
    arguments::{ArgumentValue, RegistryParser},
    literal,
};
use ferrite_protocol::{VarInt, packets::play::SetScore};
use std::sync::Arc;

fn gamemasters() -> impl Fn(&Source) -> bool + Send + Sync + 'static {
    |source: &Source| source.permission >= 2
}

fn owners() -> impl Fn(&Source) -> bool + Send + Sync + 'static {
    |source: &Source| source.permission >= 4
}

fn namespaced(raw: &str) -> String {
    if raw.contains(':') {
        raw.to_owned()
    } else {
        format!("minecraft:{raw}")
    }
}

fn feedback(
    ctx: &CommandContext<Source>,
    key: &'static str,
    args: Vec<String>,
) -> Result<i32, CommandError> {
    send(ctx.source(), Action::Feedback(Feedback::new(key, args)))
}

fn not_found(key: &'static str, name: String) -> Result<i32, CommandError> {
    Err(super::commands::failure(key, vec![name]))
}

// ---------------------------------------------------------------------------------------------
// /locate
// ---------------------------------------------------------------------------------------------

fn locate_tree() -> NodeBuilder<Source> {
    literal::<Source>("locate")
        .requires(gamemasters())
        .restricted(true)
        .then(
            literal("biome").then(
                argument(
                    "biome",
                    ArgumentType::Registry {
                        parser: RegistryParser::ResourceOrTag,
                        registry: "minecraft:worldgen/biome".into(),
                    },
                )
                .executes(locate_biome),
            ),
        )
        .then(
            literal("poi").then(
                argument(
                    "poi",
                    ArgumentType::Registry {
                        parser: RegistryParser::ResourceOrTag,
                        registry: "minecraft:point_of_interest_type".into(),
                    },
                )
                .executes(locate_poi),
            ),
        )
        .then(
            literal("structure").then(
                argument(
                    "structure",
                    ArgumentType::Registry {
                        parser: RegistryParser::ResourceOrTagKey,
                        registry: "minecraft:worldgen/structure".into(),
                    },
                )
                .executes(locate_structure),
            ),
        )
}

// ---------------------------------------------------------------------------------------------
// /fillbiome
// ---------------------------------------------------------------------------------------------

/// Largest box `/fillbiome` accepts, in blocks (vanilla `commands.fillbiome.toobig`).
const FILLBIOME_LIMIT: u128 = 32768;

fn fillbiome_tree() -> NodeBuilder<Source> {
    let biome = |name: &'static str, parser: RegistryParser| {
        argument::<Source>(
            name,
            ArgumentType::Registry {
                parser,
                registry: "minecraft:worldgen/biome".into(),
            },
        )
    };
    literal::<Source>("fillbiome").requires(gamemasters()).then(
        argument("from", ArgumentType::BlockPos).then(
            argument("to", ArgumentType::BlockPos).then(
                biome("biome", RegistryParser::Resource)
                    .executes(|ctx| fillbiome(ctx, false))
                    .then(
                        literal("replace").then(
                            biome("filter", RegistryParser::ResourceOrTag)
                                .executes(|ctx| fillbiome(ctx, true)),
                        ),
                    ),
            ),
        ),
    )
}

/// The biome ids a `#tag` of `data/minecraft/tags/worldgen/biome` expands to.
pub(super) fn biome_tag_members(tag: &str, depth: u8) -> Vec<String> {
    let name = tag.trim_start_matches('#');
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    if depth > 8 || name.contains("..") {
        return Vec::new();
    }
    let path = ferrite_protocol::vanilla_generated_dir(Some(std::path::Path::new(env!(
        "CARGO_MANIFEST_DIR"
    ))))
    .join("data/minecraft/tags/worldgen/biome")
    .join(format!("{name}.json"));
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Vec::new();
    };
    let mut members = Vec::new();
    for value in json["values"].as_array().into_iter().flatten() {
        let id = value
            .as_str()
            .or_else(|| value["id"].as_str())
            .unwrap_or_default();
        if id.starts_with('#') {
            members.extend(biome_tag_members(id, depth + 1));
        } else if !id.is_empty() {
            members.push(namespaced(id));
        }
    }
    members
}

fn fillbiome(ctx: &CommandContext<Source>, filtered: bool) -> Result<i32, CommandError> {
    use super::commands_world::{Origin, resolve};
    let source = ctx.source();
    let origin = Origin {
        pos: source.origin,
        yaw: source.yaw,
        pitch: source.pitch,
    };
    let corner = |name: &str| match ctx.argument(name) {
        Some(ArgumentValue::BlockPos(coords)) => Ok(resolve(coords, &origin)),
        _ => Err(CommandError::failed(format!("missing {name}"))),
    };
    let (a, b) = (corner("from")?, corner("to")?);
    let min = [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])];
    let max = [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])];
    let side = |i: usize| u128::from(min[i].abs_diff(max[i])) + 1;
    let volume = side(0) * side(1) * side(2);
    if volume > FILLBIOME_LIMIT {
        return Err(CommandError::failed(
            Feedback::new(
                "commands.fillbiome.toobig",
                vec![FILLBIOME_LIMIT.to_string(), volume.to_string()],
            )
            .text,
        ));
    }
    let (target, _) = resource_target(ctx, "biome")?;
    if target.starts_with('#') {
        return Err(CommandError::failed("Biome must not be a tag"));
    }
    let accept: Box<dyn Fn(&str) -> bool> = if filtered {
        let (filter, _) = resource_target(ctx, "filter")?;
        if filter.starts_with('#') {
            let members = biome_tag_members(&filter, 0);
            Box::new(move |name| members.iter().any(|m| m == name))
        } else {
            Box::new(move |name| name == filter)
        }
    } else {
        Box::new(|_| true)
    };
    let Some(world) = source.world.clone() else {
        return Err(CommandError::failed(
            Feedback::new("argument.pos.unloaded", vec![]).text,
        ));
    };
    let (count, chunks) = world
        .fill_biome(min, max, &target, &*accept)
        .map_err(|_| CommandError::failed(Feedback::new("argument.pos.unloaded", vec![]).text))?;
    if count == 0 {
        return Err(CommandError::failed(
            Feedback::new("commands.fillbiome.no_changes", vec![]).text,
        ));
    }
    send(
        source,
        Action::ResendChunks {
            dimension: source.dimension,
            chunks,
        },
    )?;
    feedback(
        ctx,
        "commands.fillbiome.success.count",
        vec![
            count.to_string(),
            min[0].to_string(),
            min[1].to_string(),
            min[2].to_string(),
            max[0].to_string(),
            max[1].to_string(),
            max[2].to_string(),
        ],
    )
}

/// Tells where something is and answers how far away (`LocateCommand.showLocateResult`). `found`
/// is what a tag led to; only biomes are told and measured with their height.
fn located(
    ctx: &CommandContext<Source>,
    key: &'static str,
    name: String,
    found: Option<String>,
    at: (i32, i32, i32),
    with_height: bool,
) -> Result<i32, CommandError> {
    let origin = ctx.source().origin.map(|axis| axis.floor() as i32);
    let (x, y, z) = at;
    let away = |a: i32, b: i32| f64::from(a - b).powi(2);
    let mut distance = away(x, origin[0]) + away(z, origin[2]);
    let mut height = "~".to_owned();
    if with_height {
        distance += away(y, origin[1]);
        height = y.to_string();
    }
    let distance = f64::from(distance as f32).sqrt().floor() as i32;
    let name = match found {
        Some(found) if name.starts_with('#') => format!("{name} ({found})"),
        _ => name,
    };
    let at = format!("[{x}, {height}, {z}]");
    feedback(ctx, key, vec![name, at, distance.to_string()])?;
    Ok(distance)
}

/// The `id` or `#tag` text the host matches against, and the name shown in feedback.
fn resource_target(
    ctx: &CommandContext<Source>,
    argument: &str,
) -> Result<(String, String), CommandError> {
    let (tag, id) = match ctx.argument(argument) {
        Some(ArgumentValue::Resource { tag, id }) => (*tag, id.clone()),
        _ => {
            return Err(CommandError::failed(format!(
                "missing argument '{argument}'"
            )));
        }
    };
    let id = namespaced(&id);
    Ok(if tag {
        (format!("#{id}"), format!("#{id}"))
    } else {
        (id.clone(), id)
    })
}

fn locate_biome(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    const FOUND: &str = "commands.locate.biome.success";
    let (target, name) = resource_target(ctx, "biome")?;
    let missing = |name| not_found("commands.locate.biome.not_found", name);
    let Some(world) = ctx.source().block_world() else {
        return missing(name);
    };
    let origin = ctx.source().origin.map(|axis| axis.floor() as i32);
    if world.is_flat() {
        // One biome everywhere: it is where the search starts, or nowhere.
        let [x, y, z] = origin;
        let here = world.biome_name(x, y, z).unwrap_or_default();
        return if target == here || biome_tag_members(&target, 0).contains(&here) {
            located(ctx, FOUND, name, Some(here), (x, y, z), true)
        } else {
            missing(name)
        };
    }
    match world.locate_biome(&target, origin) {
        Some(Ok(Some(at))) => {
            let found = world.biome_at(at.0, at.1, at.2).and_then(Result::ok);
            located(ctx, FOUND, name, found, at, true)
        }
        _ => missing(name),
    }
}

/// The point of interest type a block state is (`PoiTypes`).
fn poi_type(name: &str, properties: &[(&str, &str)]) -> Option<&'static str> {
    let short = name.strip_prefix("minecraft:").unwrap_or(name);
    Some(match short {
        "blast_furnace" => "armorer",
        "smoker" => "butcher",
        "cartography_table" => "cartographer",
        "brewing_stand" => "cleric",
        "composter" => "farmer",
        "barrel" => "fisherman",
        "fletching_table" => "fletcher",
        "cauldron" | "water_cauldron" | "lava_cauldron" | "powder_snow_cauldron" => "leatherworker",
        "lectern" => "librarian",
        "stonecutter" => "mason",
        "loom" => "shepherd",
        "smithing_table" => "toolsmith",
        "grindstone" => "weaponsmith",
        "bell" => "meeting",
        "beehive" => "beehive",
        "bee_nest" => "bee_nest",
        "nether_portal" => "nether_portal",
        "lodestone" => "lodestone",
        "test_instance_block" => "test_instance",
        _ if short.ends_with("_bed") && properties.contains(&("part", "head")) => "home",
        _ if short.ends_with("lightning_rod") => "lightning_rod",
        _ => return None,
    })
}

/// Looks through the loaded and saved chunks; Ferrite keeps no record of the places apart.
fn locate_poi(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let (target, name) = resource_target(ctx, "poi")?;
    let wanted = |kind: &str| {
        let kind = format!("minecraft:{kind}");
        match target.strip_prefix('#') {
            Some(tag) => super::block_tags::members_of("point_of_interest_type", tag)
                .is_some_and(|members| members.contains(&kind)),
            None => target == kind,
        }
    };
    let states: Vec<bool> = (0..=u16::MAX)
        .map_while(ferrite_data::blocks::state)
        .map(|(name, properties)| poi_type(name, properties).is_some_and(wanted))
        .collect();
    let origin = ctx.source().origin.map(|axis| axis.floor() as i32);
    // Vanilla searches 256 blocks around the command source.
    let found =
        (ctx.source().block_world()).and_then(|world| world.nearest_block(origin, 256, &states));
    match found {
        Some(([x, y, z], state)) => {
            let kind = ferrite_data::blocks::state(state)
                .and_then(|(name, properties)| poi_type(name, properties))
                .map(|kind| format!("minecraft:{kind}"));
            let key = "commands.locate.poi.success";
            located(ctx, key, name, kind, (x, y, z), false)
        }
        None => not_found("commands.locate.poi.not_found", name),
    }
}

fn locate_structure(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let (target, name) = resource_target(ctx, "structure")?;
    if !super::commands_item::has_entry("worldgen/structure", &name) {
        return Err(failure("commands.locate.structure.invalid", vec![name]));
    }
    let Some(world) = ctx.source().block_world() else {
        return not_found("commands.locate.structure.not_found", name);
    };
    let origin = ctx.source().origin;
    match world.locate_structure(
        &target,
        origin[0].floor() as i32,
        origin[2].floor() as i32,
        super::generator::STRUCTURE_SEARCH_RADIUS,
    ) {
        Some(Ok(Some(at))) => {
            let members = super::block_tags::members_of("worldgen/structure", &target);
            let starts = world.structure_starts(at.0 >> 4, at.2 >> 4);
            let found = (starts.and_then(Result::ok).into_iter().flatten())
                .map(|(id, _)| id)
                .find(|id| members.as_ref().is_some_and(|members| members.contains(id)));
            let key = "commands.locate.structure.success";
            located(ctx, key, name, found, at, false)
        }
        Some(Ok(None)) | None | Some(Err(_)) => {
            not_found("commands.locate.structure.not_found", name)
        }
    }
}

// ---------------------------------------------------------------------------------------------
// /reload and /datapack
// ---------------------------------------------------------------------------------------------

fn reload_tree() -> NodeBuilder<Source> {
    literal::<Source>("reload")
        .requires(owners())
        .restricted(true)
        .executes(|ctx| {
            // The answer comes before the reload starts.
            super::commands_extras::feedback(ctx, "commands.reload.success", vec![])?;
            send(ctx.source(), Action::Reload)?;
            Ok(0)
        })
}

/// Which packs `/datapack list` reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatapackListKind {
    Both,
    Available,
    Enabled,
}

/// Where `/datapack enable` puts the pack in the load order (the last pack wins).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackPlacement {
    /// No position given: vanilla puts a pack on top, i.e. last.
    Last,
    First,
    Before(String),
    After(String),
}

fn datapack_tree() -> NodeBuilder<Source> {
    let pack = || argument("name", ArgumentType::string());
    let enable = |placement: PackPlacement| {
        move |ctx: &CommandContext<Source>| datapack_set(ctx, true, placement.clone())
    };
    literal::<Source>("datapack")
        .requires(owners())
        .restricted(true)
        .then(
            literal("list")
                .executes(|ctx| datapack_list(ctx, DatapackListKind::Both))
                .then(
                    literal("available")
                        .executes(|ctx| datapack_list(ctx, DatapackListKind::Available)),
                )
                .then(
                    literal("enabled")
                        .executes(|ctx| datapack_list(ctx, DatapackListKind::Enabled)),
                ),
        )
        .then(
            literal("enable").then(
                pack()
                    .executes(enable(PackPlacement::Last))
                    .then(literal("first").executes(enable(PackPlacement::First)))
                    .then(literal("last").executes(enable(PackPlacement::Last)))
                    .then(literal("before").then(
                        argument("existing", ArgumentType::string()).executes(|ctx| {
                            let other = ctx.string("existing").unwrap_or_default().to_owned();
                            datapack_set(ctx, true, PackPlacement::Before(other))
                        }),
                    ))
                    .then(literal("after").then(
                        argument("existing", ArgumentType::string()).executes(|ctx| {
                            let other = ctx.string("existing").unwrap_or_default().to_owned();
                            datapack_set(ctx, true, PackPlacement::After(other))
                        }),
                    )),
            ),
        )
        .then(
            literal("disable")
                .then(pack().executes(|ctx| datapack_set(ctx, false, PackPlacement::Last))),
        )
        .then(
            literal("create").then(
                argument("id", ArgumentType::string()).then(
                    argument("description", ArgumentType::Component).executes(datapack_create),
                ),
            ),
        )
}

/// The folder of the world, which holds its `datapacks`.
fn world_folder(ctx: &CommandContext<Source>) -> Option<std::path::PathBuf> {
    let source = ctx.source();
    match &source.dimensions {
        Some(all) => all.source(super::Dimension::Overworld).data_root(),
        None => source.world.as_ref().and_then(|world| world.data_root()),
    }
}

/// How many packs a line of `/datapack list` counts.
fn counted(lines: &[super::functions::PackFeedback]) -> i32 {
    (lines.iter())
        .filter_map(|(_, args)| args.first()?.parse::<i32>().ok())
        .sum()
}

fn datapack_list(
    ctx: &CommandContext<Source>,
    kind: DatapackListKind,
) -> Result<i32, CommandError> {
    let lines = super::functions::datapack_list(world_folder(ctx).as_deref(), kind);
    let count = counted(&lines);
    for (key, args) in lines {
        super::commands_extras::feedback(ctx, key, args)?;
    }
    Ok(count)
}

fn datapack_create(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let id = ctx.string("id").unwrap_or_default();
    let description = ctx.string("description").unwrap_or_default();
    let (key, args) = match world_folder(ctx) {
        Some(world) => super::functions::datapack_create(&world, id, description),
        None => ("commands.datapack.create.io_failure", vec![id.to_owned()]),
    };
    if key != "commands.datapack.create.success" {
        return Err(super::commands::failure(key, args));
    }
    super::commands_extras::feedback(ctx, key, args)
}

fn datapack_set(
    ctx: &CommandContext<Source>,
    enable: bool,
    placement: PackPlacement,
) -> Result<i32, CommandError> {
    let pack = ctx
        .string("name")
        .ok_or_else(|| CommandError::failed("missing data pack name"))?;
    let unknown = || super::commands::failure("commands.datapack.unknown", vec![pack.to_owned()]);
    let world = world_folder(ctx).ok_or_else(unknown)?;
    let (key, args) = super::functions::datapack_set(&world, pack, enable, &placement)
        .map_err(|(key, args)| super::commands::failure(key, args))?;
    super::commands_extras::feedback(ctx, key, args)?;
    send(ctx.source(), Action::Reload)?;
    Ok(counted(&super::functions::datapack_list(
        Some(&world),
        DatapackListKind::Enabled,
    )))
}

// ---------------------------------------------------------------------------------------------
// /help
// ---------------------------------------------------------------------------------------------

fn help_tree() -> NodeBuilder<Source> {
    literal::<Source>("help")
        .executes(help)
        .then(argument("command", ArgumentType::greedy_string()).executes(help))
}

fn help(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let tree: Arc<CommandDispatcher<Source>> = ctx
        .source()
        .tree
        .clone()
        .ok_or_else(|| CommandError::failed("help needs a running command dispatcher"))?;
    let usable = |node: ferrite_command::NodeId| tree.node(node).can_use(ctx.source());
    let (prefix, node) = match ctx.string("command") {
        None => ("/".to_owned(), tree.root()),
        Some(command) => {
            let found = tree.node(tree.root()).child(command).filter(|&n| usable(n));
            let node = found.ok_or_else(|| {
                CommandError::failed(Feedback::new("commands.help.failed", vec![]).text)
            })?;
            (format!("/{command} "), node)
        }
    };
    let lines = tree.smart_usage(node, ctx.source());
    for (_, line) in &lines {
        feedback(ctx, "commands.help.usage", vec![format!("{prefix}{line}")])?;
    }
    Ok(lines.len() as i32)
}

// ---------------------------------------------------------------------------------------------
// /schedule
// ---------------------------------------------------------------------------------------------

fn schedule_tree() -> NodeBuilder<Source> {
    literal::<Source>("schedule")
        .requires(gamemasters())
        .restricted(true)
        .then(
            literal("function").then(
                argument("function", ArgumentType::opaque("minecraft:function"))
                    .suggests(
                        |ctx: &CommandContext<Source>,
                         builder: &mut ferrite_command::suggestion::SuggestionsBuilder| {
                        let state = ctx.source().state.lock().unwrap();
                        for name in state.functions.function_names() {
                            builder.suggest(name.to_owned());
                        }
                        for name in state.functions.tag_names() {
                            builder.suggest(format!("#{name}"));
                        }
                    })
                    .then(
                        argument("time", ArgumentType::Time { min: 0 })
                            .executes(|ctx| schedule_function(ctx, true))
                            .then(literal("append").executes(|ctx| schedule_function(ctx, false)))
                            .then(literal("replace").executes(|ctx| schedule_function(ctx, true))),
                    ),
            ),
        )
        .then(
            literal("clear").then(
                argument("function", ArgumentType::ResourceLocation)
                    .suggests(
                        |ctx: &CommandContext<Source>,
                         builder: &mut ferrite_command::suggestion::SuggestionsBuilder| {
                        let state = ctx.source().state.lock().unwrap();
                        for name in state.functions.function_names() {
                            builder.suggest(name.to_owned());
                        }
                    })
                    .executes(clear_schedule),
            ),
        )
}

fn schedule_function(ctx: &CommandContext<Source>, replace: bool) -> Result<i32, CommandError> {
    let raw = ctx
        .string("function")
        .ok_or_else(|| CommandError::failed("missing function argument 'function'"))?;
    let tag = raw.starts_with('#');
    let name = namespaced(raw.trim_start_matches('#'));
    let ticks = ctx
        .integer("time")
        .ok_or_else(|| CommandError::failed("missing time argument 'time'"))?;
    let source = ctx.source();
    let due = {
        let mut state = source.state.lock().unwrap();
        // A tag may well be empty, or come with the next reload.
        let function = (!tag).then(|| state.functions.get(&name).map(|function| function.macros));
        if function == Some(None) {
            return Err(failure("arguments.function.unknown", vec![name]));
        }
        if ticks == 0 {
            return Err(failure("commands.schedule.same_tick", vec![]));
        }
        if function == Some(Some(true)) {
            return Err(failure("commands.schedule.macro", vec![]));
        }
        let due = state.game_time.saturating_add(i64::from(ticks));
        let id = if tag {
            format!("#{name}")
        } else {
            name.clone()
        };
        let times = state.schedules.entry(id).or_default();
        if replace {
            times.clear();
        }
        if !times.contains(&due) {
            times.push(due);
        }
        due
    };
    let key = match tag {
        true => "commands.schedule.created.tag",
        false => "commands.schedule.created.function",
    };
    feedback(ctx, key, vec![name, ticks.to_string(), due.to_string()])?;
    Ok(due.rem_euclid(i64::from(i32::MAX)) as i32)
}

fn clear_schedule(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let name = namespaced(ctx.string("function").unwrap_or_default());
    let source = ctx.source();
    let removed = (source.state.lock().unwrap().schedules.remove(&name)).map_or(0, |it| it.len());
    if removed == 0 {
        return Err(failure("commands.schedule.cleared.failure", vec![name]));
    }
    feedback(
        ctx,
        "commands.schedule.cleared.success",
        vec![removed.to_string(), name],
    )?;
    Ok(removed as i32)
}

// ---------------------------------------------------------------------------------------------
// /trigger
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum TriggerMode {
    /// `trigger <objective>`: adds one.
    Simple,
    Add,
    Set,
}

fn trigger_tree() -> NodeBuilder<Source> {
    // commands.json: `trigger <objective>` is executable and only `add|set <value>` take a
    // value; there is no bare `trigger <objective> <value>`.
    literal::<Source>("trigger").then(
        argument("objective", ArgumentType::opaque("minecraft:objective"))
            .executes(|ctx| trigger_value(ctx, TriggerMode::Simple))
            .then(
                literal("add").then(
                    argument("value", ArgumentType::integer())
                        .executes(|ctx| trigger_value(ctx, TriggerMode::Add)),
                ),
            )
            .then(
                literal("set").then(
                    argument("value", ArgumentType::integer())
                        .executes(|ctx| trigger_value(ctx, TriggerMode::Set)),
                ),
            ),
    )
}

fn trigger_value(ctx: &CommandContext<Source>, mode: TriggerMode) -> Result<i32, CommandError> {
    let source = ctx.source();
    let uuid = source.uuid.ok_or_else(player_only)?;
    // Scoreboard objectives are plain names, not namespaced ids: `trigger foo` is objective `foo`
    // (this used to look up `minecraft:foo` and never found an objective).
    let objective = ctx
        .string("objective")
        .ok_or_else(|| CommandError::failed("missing objective argument"))?
        .to_owned();
    let amount = if mode == TriggerMode::Simple {
        1
    } else {
        ctx.integer("value")
            .ok_or_else(|| CommandError::failed("missing value argument"))?
    };
    let mut state = source.state.lock().unwrap();
    let player = state.players.iter().find(|player| player.uuid == uuid);
    let holder = player.ok_or_else(player_only)?.name.clone();
    let Some(entry) = state.objectives.get(&objective) else {
        return Err(CommandError::failed(format!(
            "Unknown scoreboard objective '{objective}'"
        )));
    };
    // `commands.trigger.failed.invalid` / `commands.trigger.failed.unprimed` in en_us.
    if !entry.criteria.ends_with("trigger") {
        return Err(CommandError::failed(
            "You can only trigger objectives that are 'trigger' type",
        ));
    }
    let shown = super::names::objective(&objective, &entry.display_name);
    if !state
        .trigger_enabled
        .remove(&(objective.clone(), holder.clone()))
    {
        return Err(CommandError::failed(
            "You cannot trigger this objective yet",
        ));
    }
    let key = (holder.clone(), objective.clone());
    let current = *state.scores.get(&key).unwrap_or(&0);
    let value = if mode == TriggerMode::Set {
        amount
    } else {
        current.saturating_add(amount)
    };
    state.scores.insert(key, value);
    drop(state);
    send(
        source,
        Action::Packets {
            targets: vec![uuid],
            packet: super::commands_extras::PlayerPacket::SetScore(SetScore {
                entity: holder,
                objective: objective.clone(),
                value: VarInt(value),
                display_name: None,
                number_format: None,
            }),
        },
    )?;
    match mode {
        TriggerMode::Simple => feedback(ctx, "commands.trigger.simple.success", vec![shown]),
        TriggerMode::Add => feedback(
            ctx,
            "commands.trigger.add.success",
            vec![shown, amount.to_string()],
        ),
        TriggerMode::Set => feedback(
            ctx,
            "commands.trigger.set.success",
            vec![shown, value.to_string()],
        ),
    }?;
    Ok(value)
}

/// Adds every command family above to the server tree.
pub fn register(tree: &mut CommandDispatcher<Source>) {
    tree.register(locate_tree());
    tree.register(fillbiome_tree());
    tree.register(reload_tree());
    tree.register(datapack_tree());
    tree.register(help_tree());
    tree.register(schedule_tree());
    tree.register(trigger_tree());
}
