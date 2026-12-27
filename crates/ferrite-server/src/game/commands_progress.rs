//! `/advancement` and `/recipe`: per-player progress kept in [`super::commands_more::MoreState`].
//!
//! Ids and the advancement tree (parents, criteria) come from the locally extracted vanilla
//! data. Advancement progress is sent to the client by [`super::advancement_packets`] (tabs and
//! toast) and saved per player; unlocked recipes go through [`super::recipe_packets`].

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use ferrite_command::{
    ArgumentType, ArgumentValue, CommandContext, CommandDispatcher, CommandError, NodeBuilder,
    argument, arguments::RegistryParser, literal,
};

use super::commands::{Action, Feedback, Source, failure, resolved_targets, send};
use super::commands_meta::Tracker;

fn data_dir() -> Option<PathBuf> {
    let dir = ferrite_protocol::vanilla_generated_dir(Some(Path::new(env!("CARGO_MANIFEST_DIR"))))
        .join("data/minecraft");
    dir.join("advancement").is_dir().then_some(dir)
}

fn json_ids(dir: &Path, prefix: &str, out: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            json_ids(&path, &format!("{prefix}{name}/"), out);
        } else if let Some(stem) = name.strip_suffix(".json") {
            out.push((format!("minecraft:{prefix}{stem}"), path));
        }
    }
}

/// One advancement: its parent and criterion names.
#[derive(Debug, Clone, Default)]
pub struct Advancement {
    pub parent: Option<String>,
    pub criteria: Vec<String>,
    /// Groups of criteria: one of each group finishes the advancement.
    pub requirements: Vec<Vec<String>>,
}

impl Advancement {
    fn finished(&self, id: &str, owned: &BTreeSet<String>) -> bool {
        !self.requirements.is_empty()
            && (self.requirements.iter())
                .all(|group| (group.iter()).any(|name| owned.contains(&format!("{id}#{name}"))))
    }
}

fn advancements() -> &'static BTreeMap<String, Advancement> {
    static ALL: OnceLock<BTreeMap<String, Advancement>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut files = Vec::new();
        if let Some(dir) = data_dir() {
            json_ids(&dir.join("advancement"), "", &mut files);
        }
        files
            .into_iter()
            .filter_map(|(id, path)| {
                let json: serde_json::Value =
                    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
                let criteria: Vec<String> = json["criteria"]
                    .as_object()
                    .map(|c| c.keys().cloned().collect())
                    .unwrap_or_default();
                let requirements = serde_json::from_value(json["requirements"].clone())
                    .unwrap_or_else(|_| criteria.iter().map(|name| vec![name.clone()]).collect());
                let parent = json["parent"].as_str().map(str::to_owned);
                Some((
                    id,
                    Advancement {
                        parent,
                        criteria,
                        requirements,
                    },
                ))
            })
            .collect()
    })
}

/// Whether the extracted vanilla data is on this machine.
#[cfg(test)]
pub(super) fn has_data() -> bool {
    !advancements().is_empty()
}

fn recipes() -> &'static BTreeSet<String> {
    static ALL: OnceLock<BTreeSet<String>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut files = Vec::new();
        if let Some(dir) = data_dir() {
            json_ids(&dir.join("recipe"), "", &mut files);
        }
        // `Recipe.isSpecial`: players do not learn what the server works out itself.
        let special = |path: &Path| {
            let json = std::fs::read_to_string(path).unwrap_or_default();
            let json: serde_json::Value = serde_json::from_str(&json).unwrap_or_default();
            json["type"].as_str().is_none_or(|kind| {
                kind.contains("crafting_special_")
                    || kind.ends_with(":crafting_decorated_pot")
                    || kind.ends_with(":brewing")
            })
        };
        files
            .into_iter()
            .filter(|(_, path)| !special(path))
            .map(|(id, _)| id)
            .collect()
    })
}

fn namespaced(raw: &str) -> String {
    if raw.contains(':') {
        raw.to_owned()
    } else {
        format!("minecraft:{raw}")
    }
}

fn id_argument(ctx: &CommandContext<Source>, name: &str) -> Result<String, CommandError> {
    match ctx.argument(name) {
        Some(ArgumentValue::ResourceLocation(id) | ArgumentValue::Resource { id, .. }) => {
            Ok(namespaced(id))
        }
        _ => Err(CommandError::failed(format!("missing {name}"))),
    }
}

fn player_names(ctx: &CommandContext<Source>, uuids: &[uuid::Uuid]) -> Vec<String> {
    super::names::players(ctx.source(), uuids)
}

// ---------------------------------------------------------------------------------------------
// /advancement
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Span {
    Only,
    From,
    Until,
    Through,
    Everything,
}

fn descendants(root: &str, out: &mut BTreeSet<String>) {
    out.insert(root.to_owned());
    for (id, adv) in advancements() {
        if adv.parent.as_deref() == Some(root) && !out.contains(id) {
            descendants(id, out);
        }
    }
}

fn ancestors(id: &str, out: &mut BTreeSet<String>) {
    let mut current = Some(id.to_owned());
    while let Some(id) = current {
        if !out.insert(id.clone()) {
            break;
        }
        current = advancements().get(&id).and_then(|a| a.parent.clone());
    }
}

fn selected(span: Span, id: Option<&str>) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    match (span, id) {
        (Span::Everything, _) => set.extend(advancements().keys().cloned()),
        (Span::Only, Some(id)) => {
            set.insert(id.to_owned());
        }
        (Span::From, Some(id)) => descendants(id, &mut set),
        (Span::Until, Some(id)) => ancestors(id, &mut set),
        (Span::Through, Some(id)) => {
            descendants(id, &mut set);
            ancestors(id, &mut set);
        }
        _ => {}
    }
    set
}

fn advancement_run(
    ctx: &CommandContext<Source>,
    grant: bool,
    span: Span,
    criterion: bool,
) -> Result<i32, CommandError> {
    let id = if span == Span::Everything {
        None
    } else {
        let id = id_argument(ctx, "advancement")?;
        if !advancements().contains_key(&id) {
            return Err(failure("advancement.advancementNotFound", vec![id]));
        }
        Some(id)
    };
    let targets = resolved_targets(ctx, "targets")?;
    let names = player_names(ctx, &targets);
    let criterion = if criterion {
        let Some(ArgumentValue::String(name)) = ctx.argument("criterion") else {
            return Err(CommandError::failed("missing criterion"));
        };
        let id = id.clone().unwrap_or_default();
        if !advancements()
            .get(&id)
            .is_some_and(|a| a.criteria.contains(name))
        {
            return Err(failure(
                "commands.advancement.criterionNotFound",
                vec![super::names::advancement(&id), name.clone()],
            ));
        }
        Some(name.clone())
    } else {
        None
    };
    let set = selected(span, id.as_deref());
    let mut tracker = Tracker::default();
    let mut rewards = Vec::new();
    {
        let mut game = ctx.source().state.lock().unwrap();
        for (uuid, player) in targets.iter().zip(&names) {
            let owned = game.more.advancements.entry(*uuid).or_default();
            let mut changed = 0;
            for adv in &set {
                let known = &advancements()[adv];
                let criteria = match &criterion {
                    Some(name) => std::slice::from_ref(name),
                    None => &known.criteria[..],
                };
                let done = known.finished(adv, owned);
                if criterion.is_none() && grant && done {
                    continue;
                }
                let mut any = false;
                for name in criteria {
                    let key = format!("{adv}#{name}");
                    any |= match grant {
                        true => owned.insert(key),
                        false => owned.remove(&key),
                    };
                }
                changed += i32::from(any);
                if grant && !done && known.finished(adv, owned) {
                    rewards.push((*uuid, adv));
                }
            }
            tracker.track(player, changed);
        }
        // The rest of what an advancement gives follows once its completion is noticed; the
        // recipes are known at once, for the commands that ask next.
        for (uuid, adv) in rewards {
            let recipes = super::recipe_unlock::reward_recipes(adv);
            let known = game.more.recipes.entry(uuid).or_default();
            let before = known.len();
            known.extend(recipes);
            if known.len() != before {
                game.more.recipes_rev = game.more.recipes_rev.wrapping_add(1);
            }
        }
        if tracker.total() != 0 {
            game.more.advancements_rev = game.more.advancements_rev.wrapping_add(1);
        }
    }
    let verb = if grant { "grant" } else { "revoke" };
    let failed = tracker.total() == 0;
    let (who, single) = match failed {
        true => tracker.any(),
        false => tracker.non_zero(),
    };
    let to = if single { "to.one" } else { "to.many" };
    let end = if failed { "failure" } else { "success" };
    let (what, args) = match (criterion, id) {
        (Some(name), Some(id)) => ("criterion", vec![name, super::names::advancement(&id), who]),
        _ if set.len() == 1 => {
            let only = set.iter().next().map(|id| super::names::advancement(id));
            ("one", vec![only.unwrap_or_default(), who])
        }
        _ => ("many", vec![set.len().to_string(), who]),
    };
    let key = known_key(&format!("commands.advancement.{verb}.{what}.{to}.{end}"));
    if failed {
        return Err(failure(key, args));
    }
    send(ctx.source(), Action::Feedback(Feedback::new(key, args)))?;
    Ok(tracker.total())
}

/// The messages of `/advancement`, by what they are made of.
fn known_key(wanted: &str) -> &'static str {
    static KEYS: OnceLock<Vec<String>> = OnceLock::new();
    let keys = KEYS.get_or_init(|| {
        let mut keys = Vec::new();
        for verb in ["grant", "revoke"] {
            for what in ["criterion", "one", "many"] {
                for to in ["one", "many"] {
                    for end in ["success", "failure"] {
                        keys.push(format!("commands.advancement.{verb}.{what}.to.{to}.{end}"));
                    }
                }
            }
        }
        keys
    });
    keys.iter()
        .find(|key| *key == wanted)
        .map_or("", String::as_str)
}

fn advancement_tree() -> NodeBuilder<Source> {
    fn span(
        name: &'static str,
        grant: bool,
        which: Span,
        with_criterion: bool,
    ) -> NodeBuilder<Source> {
        let adv = argument::<Source>(
            "advancement",
            ArgumentType::Registry {
                parser: RegistryParser::ResourceKey,
                registry: "minecraft:advancement".into(),
            },
        )
        .executes(move |ctx| advancement_run(ctx, grant, which, false));
        let adv = if with_criterion {
            adv.then(
                argument::<Source>("criterion", ArgumentType::greedy_string())
                    .executes(move |ctx| advancement_run(ctx, grant, which, true)),
            )
        } else {
            adv
        };
        literal::<Source>(name).then(adv)
    }
    fn side(verb: &'static str, grant: bool) -> NodeBuilder<Source> {
        literal::<Source>(verb).then(
            argument::<Source>("targets", ArgumentType::players())
                .then(span("only", grant, Span::Only, true))
                .then(span("from", grant, Span::From, false))
                .then(span("until", grant, Span::Until, false))
                .then(span("through", grant, Span::Through, false))
                .then(
                    literal::<Source>("everything")
                        .executes(move |ctx| advancement_run(ctx, grant, Span::Everything, false)),
                ),
        )
    }
    literal::<Source>("advancement")
        .requires(|s| s.permission >= 2)
        .then(side("grant", true))
        .then(side("revoke", false))
}

// ---------------------------------------------------------------------------------------------
// /recipe
// ---------------------------------------------------------------------------------------------

fn recipe_run(ctx: &CommandContext<Source>, give: bool, all: bool) -> Result<i32, CommandError> {
    let wanted: BTreeSet<String> = if all {
        recipes().clone()
    } else {
        let id = id_argument(ctx, "recipe")?;
        if !recipes().contains(&id) {
            return Err(failure("recipe.notFound", vec![id]));
        }
        BTreeSet::from([id])
    };
    let targets = resolved_targets(ctx, "targets")?;
    let mut tracker = Tracker::default();
    let names = player_names(ctx, &targets);
    {
        let mut game = ctx.source().state.lock().unwrap();
        for (uuid, player) in targets.iter().zip(&names) {
            let known = game.more.recipes.entry(*uuid).or_default();
            let changed: usize = wanted
                .iter()
                .filter(|id| match give {
                    true => known.insert((*id).clone()),
                    false => known.remove(*id),
                })
                .map(|id| super::recipe_packets::entries_of(id))
                .sum();
            tracker.track(player, i32::try_from(changed).unwrap_or(i32::MAX));
        }
        if tracker.total() != 0 {
            game.more.recipes_rev = game.more.recipes_rev.wrapping_add(1);
        }
    }
    let [single, multiple, failed] = match give {
        true => [
            "commands.recipe.give.success.single",
            "commands.recipe.give.success.multiple",
            "commands.recipe.give.failed",
        ],
        false => [
            "commands.recipe.take.success.single",
            "commands.recipe.take.success.multiple",
            "commands.recipe.take.failed",
        ],
    };
    if tracker.total() == 0 {
        return Err(failure(failed, vec![]));
    }
    let (who, only) = tracker.non_zero();
    let key = if only { single } else { multiple };
    let line = Feedback::new(key, vec![tracker.total().to_string(), who]);
    send(ctx.source(), Action::Feedback(line))?;
    Ok(tracker.total())
}

fn recipe_tree() -> NodeBuilder<Source> {
    fn side(verb: &'static str, give: bool) -> NodeBuilder<Source> {
        literal::<Source>(verb).then(
            argument::<Source>("targets", ArgumentType::players())
                .then(literal::<Source>("*").executes(move |ctx| recipe_run(ctx, give, true)))
                .then(
                    argument::<Source>(
                        "recipe",
                        ArgumentType::Registry {
                            parser: RegistryParser::ResourceKey,
                            registry: "minecraft:recipe".into(),
                        },
                    )
                    .executes(move |ctx| recipe_run(ctx, give, false)),
                ),
        )
    }
    literal::<Source>("recipe")
        .requires(|s| s.permission >= 2)
        .then(side("give", true))
        .then(side("take", false))
}

pub fn register(tree: &mut CommandDispatcher<Source>) {
    tree.register(advancement_tree());
    tree.register(recipe_tree());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advancement_spans_follow_the_parent_chain() {
        let all = advancements();
        if all.is_empty() {
            return; // no extracted vanilla data on this machine
        }
        let from = selected(Span::From, Some("minecraft:story/root"));
        assert!(from.contains("minecraft:story/mine_stone"));
        let until = selected(Span::Until, Some("minecraft:story/mine_stone"));
        assert_eq!(
            until,
            BTreeSet::from([
                "minecraft:story/mine_stone".to_owned(),
                "minecraft:story/root".to_owned()
            ])
        );
        assert!(selected(Span::Everything, None).len() > 100);
    }

    #[test]
    fn granting_an_advancement_unlocks_its_recipes_at_once() {
        if !has_data() {
            return;
        }
        let world = super::super::entity_ops::tests::World::new();
        let run = |line: &str| world.run(line);
        let wall = "advancement grant Alice only recipes/decorations/crafting_table";
        assert_eq!(run(wall).0, Some(1));
        assert_eq!(run(wall).0, None);
        let known = |id: &str| {
            let state = world.0.lock().unwrap();
            let mut all = state.more.recipes.values();
            all.any(|recipes| recipes.contains(id))
        };
        assert!(known("minecraft:crafting_table"));
        assert!(run("advancement grant Alice everything").0 > Some(1000));
        assert_eq!(
            run("recipe give Alice *"),
            (None, "No new recipes were learned".to_owned())
        );
        assert!(run("recipe take Alice *").0 > Some(1000));
        // Taking an advancement back leaves its recipes alone.
        assert_eq!(run("recipe give Alice stick").0, Some(1));
        assert!(run("advancement revoke Alice everything").0 > Some(1000));
        assert!(known("minecraft:stick"));
    }
}
