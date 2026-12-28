//! `/item replace|fill|override|modify` on block containers and entities.
//!
//! The slots are read and written in `slot_ops.rs`. Components in the
//! `item[...]` argument of `with` are parsed like `/give` does and set on the stack. No item
//! modifiers ship with vanilla data: `modify` and `from ... <modifier>` run a modifier from a data
//! pack (`item_modifier/*.json`) or inline JSON, and an unknown id reports
//! `argument.id.unknown` (see `item_modifier.rs` for the supported functions).

use ferrite_command::arguments::item::ItemArgument;
use ferrite_command::{
    ArgumentType, ArgumentValue, CommandContext, CommandDispatcher, CommandError, NodeBuilder,
    argument,
    arguments::{Coordinates, RegistryParser, WorldCoordinate},
    literal,
};
use ferrite_item::ItemStack;

use super::item_modifier::ItemModifier;
use super::structure_template::{Mirror, Rotation, Template};

use super::commands::{Feedback, SlotMode, SlotTarget, Source, item_display, parse_item};
use super::commands_exec_more::normalized;
use super::slot_ops;

/// The block position of a `<pos>` argument (relative coordinates resolved).
pub(super) fn block_pos(
    ctx: &CommandContext<Source>,
    name: &str,
) -> Result<[i32; 3], CommandError> {
    match ctx.argument(name) {
        Some(ArgumentValue::BlockPos(coords)) | Some(ArgumentValue::Vec3(coords)) => {
            let source = ctx.source();
            let pos = source.locate(coords);
            Ok([
                pos[0].floor() as i32,
                pos[1].floor() as i32,
                pos[2].floor() as i32,
            ])
        }
        _ => Err(CommandError::failed(format!("Missing position '{name}'"))),
    }
}

fn target(
    ctx: &CommandContext<Source>,
    name: &str,
    block: bool,
) -> Result<SlotTarget, CommandError> {
    if block {
        Ok(SlotTarget::Block(block_pos(ctx, name)?))
    } else {
        super::commands_exec::resolve_in(ctx, name).map(SlotTarget::Entities)
    }
}

fn run_with(
    ctx: &CommandContext<Source>,
    mode: SlotMode,
    block: bool,
) -> Result<i32, CommandError> {
    let target = target(ctx, "target", block)?;
    let raw = ctx
        .string("item")
        .ok_or_else(|| CommandError::failed("Missing item"))?;
    let stack = stack_for(raw, ctx.integer("count").unwrap_or(1))?;
    slot_ops::set(
        ctx.source(),
        mode,
        &target,
        ctx.string("slots").unwrap_or_default(),
        std::slice::from_ref(&stack),
        Some(&stack),
    )
}

/// The stack `with <item>[components] <count>` describes: the count is checked against the item's
/// stack size and each component is parsed exactly as `/give` parses it.
pub(super) fn stack_for(raw: &str, count: i32) -> Result<ItemStack, CommandError> {
    let stack = described(raw)?;
    let max = ferrite_item::item_defaults(stack.item).map_or(64, |it| it.max_stack_size);
    if !(1..=max).contains(&count) {
        return Err(CommandError::failed(format!(
            "{} can only stack up to {max}",
            item_display(stack.item)
        )));
    }
    Ok(stack.copy_with_count(count))
}

/// One of the item an `item_stack` argument describes, with the changes to its components.
pub(super) fn described(raw: &str) -> Result<ItemStack, CommandError> {
    let read = ItemArgument::parse(&mut ferrite_command::StringReader::new(raw))?;
    let mut stack = ItemStack::with_count(parse_item(&read.item)?, 1);
    let id = |name: &str| {
        ferrite_item::component_id(name)
            .ok_or_else(|| CommandError::failed(format!("Unknown item component '{name}'")))
    };
    for (name, value) in &read.set {
        let id = id(name)?;
        let component = ferrite_item::Component::from_nbt(id, value);
        // What the item already is does not count as a change.
        if stack.effective_component(id).as_ref() != Some(&component) {
            stack.components.insert(id, component);
        }
    }
    for name in &read.removed {
        let id = id(name)?;
        if stack.effective_component(id).is_some() {
            stack.components.remove(id);
        }
    }
    Ok(stack)
}

/// The modifier a `<modifier>` argument names: inline JSON, or `ns:path` of a data-pack file.
fn resolve_modifier(
    ctx: &CommandContext<Source>,
    raw: &str,
) -> Result<std::sync::Arc<ItemModifier>, CommandError> {
    const NAME: &str = "modifier";
    let bad = |reason: &str| super::commands::unreadable_element(ctx, NAME, reason);
    if raw.starts_with(['{', '[']) {
        return ItemModifier::parse_inline(raw)
            .map(std::sync::Arc::new)
            .map_err(|reason| bad(&reason));
    }
    let state = ctx.source().state.lock().unwrap();
    match state.functions.item_modifier(&normalized(raw)) {
        Some(Ok(modifier)) => Ok(modifier.clone()),
        Some(Err(reason)) => Err(bad(reason)),
        None => Err(super::commands::missing_element(
            ctx,
            NAME,
            "minecraft:item_modifier",
        )),
    }
}

/// Whether the data-driven `registry` has `id`, or the tag `#id`.
pub(super) fn has_entry(registry: &str, id: &str) -> bool {
    match id.strip_prefix('#') {
        Some(tag) => super::block_tags::has_tag(registry, tag),
        None => ferrite_data::registries::data_entries(&format!("minecraft:{registry}"))
            .is_none_or(|entries| entries.contains(&id)),
    }
}

fn run_from(
    ctx: &CommandContext<Source>,
    mode: SlotMode,
    block: bool,
    from_block: bool,
) -> Result<i32, CommandError> {
    let modifier = ctx
        .string("modifier")
        .map(|raw| resolve_modifier(ctx, raw))
        .transpose()?;
    let target = target(ctx, "target", block)?;
    let from = self::target(ctx, "source", from_block)?;
    let source = ctx.source();
    let slots = ctx.string("sourceSlots").unwrap_or_default();
    let stacks = slot_ops::copied(source, &from, slots, modifier.as_deref())?;
    let slots = ctx.string("slots").unwrap_or_default();
    slot_ops::set(source, mode, &target, slots, &stacks, None)
}

fn from_node(from_block: bool, mode: SlotMode, block: bool) -> NodeBuilder<Source> {
    let source = if from_block {
        argument::<Source>("source", ArgumentType::BlockPos)
    } else {
        argument::<Source>("source", ArgumentType::entities())
    };
    let tail = argument::<Source>("sourceSlots", ArgumentType::opaque("minecraft:slot_source"))
        .executes(move |ctx| run_from(ctx, mode, block, from_block))
        .then(
            argument::<Source>("modifier", ArgumentType::opaque("minecraft:loot_modifier"))
                .executes(move |ctx| run_from(ctx, mode, block, from_block)),
        );
    literal::<Source>(if from_block { "block" } else { "entity" }).then(source.then(tail))
}

fn slot_node(mode: SlotMode, block: bool) -> NodeBuilder<Source> {
    let with = move |ctx: &CommandContext<Source>| run_with(ctx, mode, block);
    argument::<Source>("slots", ArgumentType::opaque("minecraft:slot_source"))
        .then(
            literal::<Source>("from")
                .then(from_node(true, mode, block))
                .then(from_node(false, mode, block)),
        )
        .then(
            literal::<Source>("with").then(
                argument::<Source>("item", ArgumentType::opaque("minecraft:item_stack"))
                    .executes(with)
                    .then(
                        argument::<Source>("count", ArgumentType::integer_range(1, 99))
                            .executes(with),
                    ),
            ),
        )
}

fn modify_node(block: bool) -> NodeBuilder<Source> {
    argument::<Source>("slots", ArgumentType::opaque("minecraft:slot_source")).then(
        argument::<Source>("modifier", ArgumentType::opaque("minecraft:loot_modifier")).executes(
            move |ctx| {
                let modifier = resolve_modifier(ctx, ctx.string("modifier").unwrap_or_default())?;
                let target = target(ctx, "target", block)?;
                let slots = ctx.string("slots").unwrap_or_default();
                slot_ops::modify(ctx.source(), &target, slots, &modifier)
            },
        ),
    )
}

fn item_tree() -> NodeBuilder<Source> {
    let mut root = literal::<Source>("item").requires(|s| s.permission >= 2);
    for (name, mode) in [
        ("replace", Some(SlotMode::Replace)),
        ("modify", None),
        ("fill", Some(SlotMode::Fill)),
        ("override", Some(SlotMode::Override)),
    ] {
        let node = |block: bool| match mode {
            Some(mode) => slot_node(mode, block),
            None => modify_node(block),
        };
        root =
            root.then(
                literal::<Source>(name)
                    .then(literal::<Source>("block").then(
                        argument::<Source>("target", ArgumentType::BlockPos).then(node(true)),
                    ))
                    .then(literal::<Source>("entity").then(
                        argument::<Source>("target", ArgumentType::entities()).then(node(false)),
                    )),
            );
    }
    root
}

/// `/place`: the syntax is registered so it completes and validates, but placing needs chunk
/// state in the worldgen host (features, jigsaw, structures) or the structure template files,
/// which the extracted data does not include.
fn place_tree() -> NodeBuilder<Source> {
    let pos = |run: fn(&CommandContext<Source>) -> Result<i32, CommandError>| {
        argument::<Source>("pos", ArgumentType::BlockPos).executes(run)
    };
    let resource = |name: &'static str| argument::<Source>(name, ArgumentType::ResourceLocation);
    let registry_key = |name: &'static str, registry: &'static str| {
        argument::<Source>(
            name,
            ArgumentType::Registry {
                parser: RegistryParser::ResourceKey,
                registry: registry.into(),
            },
        )
    };
    literal::<Source>("place")
        .requires(|s| s.permission >= 2)
        .then(
            literal::<Source>("feature").then(
                argument::<Source>("feature", ArgumentType::opaque("minecraft:feature"))
                    .executes(|ctx| host_place(ctx, "feature"))
                    .then(pos(|ctx| host_place(ctx, "feature"))),
            ),
        )
        .then(
            literal::<Source>("jigsaw").then(
                registry_key("pool", "minecraft:worldgen/template_pool").then(
                    resource("target").then(
                        argument::<Source>("max_depth", ArgumentType::integer_range(1, 20))
                            .executes(|ctx| host_place(ctx, "jigsaw"))
                            .then(
                                argument::<Source>("position", ArgumentType::BlockPos)
                                    .executes(|ctx| host_place(ctx, "jigsaw")),
                            ),
                    ),
                ),
            ),
        )
        .then(
            literal::<Source>("structure").then(
                registry_key("structure", "minecraft:worldgen/structure")
                    .executes(|ctx| host_place(ctx, "structure"))
                    .then(pos(|ctx| host_place(ctx, "structure"))),
            ),
        )
        .then(
            literal::<Source>("template").then(
                resource("template").executes(template).then(
                    argument::<Source>("pos", ArgumentType::BlockPos)
                        .executes(template)
                        .then(
                            argument::<Source>(
                                "rotation",
                                ArgumentType::opaque("minecraft:template_rotation"),
                            )
                            .executes(template)
                            .then(
                                argument::<Source>(
                                    "mirror",
                                    ArgumentType::opaque("minecraft:template_mirror"),
                                )
                                .executes(template)
                                .then(
                                    argument::<Source>(
                                        "integrity",
                                        ArgumentType::Float { min: 0.0, max: 1.0 },
                                    )
                                    .executes(template)
                                    .then(
                                        argument::<Source>("seed", ArgumentType::integer())
                                            .executes(template)
                                            .then(literal::<Source>("strict").executes(template)),
                                    ),
                                ),
                            ),
                        ),
                ),
            ),
        )
}

/// `/place feature|structure|jigsaw`: the worldgen host runs vanilla's own placement on its
/// world and Ferrite applies the blocks that changed.
fn host_place(ctx: &CommandContext<Source>, kind: &'static str) -> Result<i32, CommandError> {
    let source = ctx.source();
    let id = |name: &str| normalized(ctx.string(name).unwrap_or_default());
    match kind {
        "feature" if !has_entry("worldgen/feature", &id("feature")) => {
            let registry = "minecraft:worldgen/feature";
            return Err(super::commands::missing_element(ctx, "feature", registry));
        }
        "jigsaw" if !has_entry("worldgen/template_pool", &id("pool")) => {
            let error = Feedback::new("commands.place.jigsaw.invalid", vec![id("pool")]);
            return Err(CommandError::failed(error.text));
        }
        "structure" if !has_entry("worldgen/structure", &id("structure")) => {
            let error = Feedback::new("commands.place.structure.invalid", vec![id("structure")]);
            return Err(CommandError::failed(error.text));
        }
        _ => {}
    }
    let position_name = if kind == "jigsaw" { "position" } else { "pos" };
    // Vanilla defaults to the source position when no position is given.
    let coords = match ctx.argument(position_name) {
        Some(ArgumentValue::BlockPos(coords)) => *coords,
        _ => Coordinates::World([
            WorldCoordinate::relative(0.0),
            WorldCoordinate::relative(0.0),
            WorldCoordinate::relative(0.0),
        ]),
    };
    let at = source.locate(&coords);
    let base = [
        at[0].floor() as i32,
        at[1].floor() as i32,
        at[2].floor() as i32,
    ];
    let name = |key: &str| ctx.string(key).unwrap_or_default().to_owned();
    let position = format!("{};{};{}", base[0], base[1], base[2]);
    let (argument, label) = match kind {
        "feature" => (
            format!("feature;{};{position}", name("feature")),
            format!("feature {}", name("feature")),
        ),
        "structure" => (
            format!("structure;{};{position}", name("structure")),
            format!("structure {}", name("structure")),
        ),
        _ => (
            format!(
                "jigsaw;{};{};{};{position}",
                name("pool"),
                name("target"),
                ctx.integer("max_depth").unwrap_or(1)
            ),
            format!("jigsaw {}", name("pool")),
        ),
    };
    let Some(world) = source.world.as_ref() else {
        return Err(CommandError::failed(
            "Ferrite: /place needs a world with generator = rust",
        ));
    };
    let Some(result) = world.place(&argument) else {
        return Err(CommandError::failed(
            "Ferrite: /place needs generator = rust",
        ));
    };
    let placed = result.map_err(|error| {
        let key = match kind {
            "feature" => "commands.place.feature.failed",
            "jigsaw" => "commands.place.jigsaw.failed",
            _ => "commands.place.structure.failed",
        };
        let text = error.to_string();
        if text.contains("nothing changed") || text.contains("Failed") {
            CommandError::failed(Feedback::new(key, vec![]).text)
        } else {
            CommandError::failed(text)
        }
    })?;
    let blocks: Vec<([i32; 3], u16)> = placed
        .blocks
        .into_iter()
        .map(|([x, y, z], state)| ([x - base[0], y - base[1], z - base[2]], state))
        .collect();
    let entities: Vec<([i32; 3], ferrite_nbt::Compound)> = placed
        .entities
        .into_iter()
        .map(|([x, y, z], data)| ([x - base[0], y - base[1], z - base[2]], data))
        .collect();
    super::commands_world::dispatch(
        source,
        super::commands_world::WorldCommand::Template {
            pos: Coordinates::World([
                WorldCoordinate::absolute(f64::from(base[0])),
                WorldCoordinate::absolute(f64::from(base[1])),
                WorldCoordinate::absolute(f64::from(base[2])),
            ]),
            name: label,
            blocks: std::sync::Arc::new(blocks),
            entities: std::sync::Arc::new(entities),
            spawns: std::sync::Arc::default(),
            // Features, structures and jigsaws are placed by their own generators, which do not
            // run the template's edge fix-up.
            strict: true,
        },
    )
}

/// `/place template <id> <pos> [rotation] [mirror] [integrity] [seed] [strict]`.
///
/// `strict` sets `StructurePlaceSettings.knownShape`, which in `StructureTemplate.placeInWorld`
/// only gates the neighbour shape updates at the template's edge (`updateShapeAtEdge`) and per
/// placed block (`Block.updateFromNeighbourShapes`). A strict placement writes the blocks as
/// stored. A non-strict one runs [`commands_world::fix_template_edges`], which reproduces the
/// support rules (a block that cannot survive becomes air) and the fence/wall/pane connection
/// rules; stairs shapes are not recomputed.
fn template(ctx: &CommandContext<Source>) -> Result<i32, CommandError> {
    let id = ctx.string("template").unwrap_or_default().to_owned();
    let Some(template) = Template::load(&id) else {
        return Err(CommandError::failed(
            Feedback::new("commands.place.template.invalid", vec![id]).text,
        ));
    };
    let rotation = match ctx.string("rotation") {
        Some(name) => Rotation::parse(name)
            .ok_or_else(|| CommandError::failed(format!("Unknown rotation '{name}'")))?,
        None => Rotation::None,
    };
    let mirror = match ctx.string("mirror") {
        Some(name) => Mirror::parse(name)
            .ok_or_else(|| CommandError::failed(format!("Unknown mirror '{name}'")))?,
        None => Mirror::None,
    };
    let integrity = match ctx.argument("integrity") {
        Some(ArgumentValue::Float(value)) => *value,
        _ => 1.0,
    };
    let seed = ctx.integer("seed").map_or_else(
        || {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(1, |d| d.as_nanos() as u64)
        },
        |seed| seed as u64,
    );
    let (blocks, entities) = template.place_with_entities(rotation, mirror, integrity, seed);
    let coords = match ctx.argument("pos") {
        Some(ArgumentValue::BlockPos(coords)) => *coords,
        _ => Coordinates::World([
            WorldCoordinate::relative(0.0),
            WorldCoordinate::relative(0.0),
            WorldCoordinate::relative(0.0),
        ]),
    };
    super::commands_world::dispatch(
        ctx.source(),
        super::commands_world::WorldCommand::Template {
            pos: coords,
            name: id,
            blocks: std::sync::Arc::new(blocks),
            entities: std::sync::Arc::new(entities),
            spawns: std::sync::Arc::new(template.place_entities(rotation, mirror)),
            // The last word of the command, `strict`, is a literal that follows the seed.
            strict: ctx.input().split_whitespace().last() == Some("strict"),
        },
    )
}

pub fn register(tree: &mut CommandDispatcher<Source>) {
    tree.register(item_tree());
    tree.register(place_tree());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_applies_the_components_in_the_item_argument() {
        let stack = stack_for("minecraft:diamond_pickaxe[minecraft:damage=5]", 1).unwrap();
        assert_eq!(stack.damage(), 5);
        assert_eq!(stack.count, 1);
        assert_eq!(stack_for("minecraft:stone", 3).unwrap().count, 3);
    }

    #[test]
    fn with_rejects_unknown_components_bad_syntax_and_bad_counts() {
        assert!(stack_for("minecraft:stone[minecraft:not_a_component=1]", 1).is_err());
        assert!(stack_for("minecraft:stone[minecraft:damage=1", 1).is_err());
        assert!(stack_for("minecraft:not_an_item", 1).is_err());
        assert!(stack_for("minecraft:stone", 0).is_err());
        assert!(stack_for("minecraft:stone", 65).is_err());
        assert!(
            stack_for("minecraft:diamond_pickaxe", 2).is_err(),
            "unstackable"
        );
    }

    #[test]
    fn item_target_place_template_no_pos_and_fillbiome_tag_rejection() {
        use super::super::commands::GameState;
        use std::sync::{Arc, Mutex};

        let tree = super::super::commands::dispatcher();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let state = Arc::new(Mutex::new(GameState::new(1, 0, 20)));
        state
            .lock()
            .unwrap()
            .join(uuid::Uuid::nil(), "Alice".into(), 1, 20);
        let source = Source {
            permission: 2,
            origin: [1.0, 64.0, 2.0],
            yaw: 0.0,
            pitch: 0.0,
            uuid: Some(uuid::Uuid::nil()),
            name: Some("Alice".into()),
            anchor: ferrite_command::EntityAnchor::Feet,
            dimension: crate::game::Dimension::Overworld,
            world: None,
            dimensions: None,
            admin: None,
            tree: None,
            function_depth: 0,
            silent: false,
            editor: None,
            state,
            actions: tx,
        };

        // `/item replace entity <target> ...` uses the `target` node and parses cleanly.
        assert!(
            tree.execute(
                "item replace entity @s weapon.mainhand with minecraft:stone 1",
                source.clone()
            )
            .is_ok()
        );

        // `/place template <id>` is executable without `<pos>` (defaults to source origin).
        let err = tree
            .execute("place template minecraft:missing_template", source.clone())
            .unwrap_err();
        assert!(!err.to_string().contains("Unknown or incomplete"), "{err}");

        // `/fillbiome ... <biome>` uses RegistryParser::Resource and rejects `#tag` syntax.
        assert!(
            tree.execute("fillbiome 0 64 0 0 64 0 #minecraft:is_ocean", source)
                .is_err()
        );
    }
}
