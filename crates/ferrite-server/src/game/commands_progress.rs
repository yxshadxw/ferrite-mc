//! `/advancement` and `/recipe`: per-player progress kept in [`super::commands_more::MoreState`].
//!
//! Ids and the advancement tree (parents, criteria) come from the locally extracted vanilla
//! data. Advancement progress is sent to the client by [`super::advancement_packets`] (tabs and
//! toast) and saved per player; unlocked recipes go through [`super::recipe_packets`].

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use ferrite_command::{
    ArgumentType, ArgumentValue, CommandContext, CommandDispatcher, CommandError, NodeBuilder,
    argument, arguments::RegistryParser, literal,
};

use super::commands::{Action, Feedback, GameState, Source, failure, resolved_targets, send};
use super::commands_meta::Tracker;

/// One advancement: its parent and criterion names.
#[derive(Debug, Clone, Default)]
pub struct Advancement {
    pub parent: Option<String>,
    pub criteria: Vec<String>,
    /// Groups of criteria: one of each group finishes the advancement.
    pub requirements: Vec<Vec<String>>,
    /// How the client shows it, as the file has it.
    pub display: Option<serde_json::Value>,
}

impl Advancement {
    fn finished(&self, id: &str, owned: &BTreeSet<String>) -> bool {
        !self.requirements.is_empty()
            && (self.requirements.iter())
                .all(|group| (group.iter()).any(|name| owned.contains(&format!("{id}#{name}"))))
    }
}

/// What `/advancement` and `/recipe` can name.
#[derive(Debug, Default)]
pub struct Known {
    advancements: BTreeMap<String, Advancement>,
    recipes: BTreeSet<String>,
}

impl Known {
    pub fn read(source: &dyn ferrite_datapack::Source) -> Self {
        let advancement = |json: &serde_json::Value| {
            let criteria: Vec<String> = json["criteria"]
                .as_object()
                .map(|c| c.keys().cloned().collect())
                .unwrap_or_default();
            let requirements = serde_json::from_value(json["requirements"].clone())
                .unwrap_or_else(|_| criteria.iter().map(|name| vec![name.clone()]).collect());
            Advancement {
                parent: json["parent"].as_str().map(ferrite_datapack::full_id),
                criteria,
                requirements,
                display: json.get("display").cloned(),
            }
        };
        Self {
            advancements: (source.entries("advancement").into_iter())
                .map(|(id, json)| (id, advancement(&json)))
                .collect(),
            recipes: Self::recipes_of(source),
        }
    }

    fn recipes_of(source: &dyn ferrite_datapack::Source) -> BTreeSet<String> {
        // `Recipe.isSpecial`: players do not learn what the server works out itself.
        let special = |json: &serde_json::Value| {
            json["type"].as_str().is_none_or(|kind| {
                kind.contains("crafting_special_")
                    || kind.ends_with("crafting_decorated_pot")
                    || kind.ends_with("brewing")
            })
        };
        (source.entries("recipe").into_iter())
            .filter(|(_, json)| !special(json))
            .map(|(id, _)| id)
            .collect()
    }

    /// Every advancement, for plugins.
    pub fn described(&self) -> serde_json::Value {
        let all = self.advancements.iter().map(|(id, it)| {
            let it = serde_json::json!({
                "parent": it.parent,
                "criteria": it.criteria,
                "requirements": it.requirements,
                "display": it.display,
            });
            (id.clone(), it)
        });
        serde_json::Value::Object(all.collect())
    }

    /// The same with other recipes.
    pub fn with_recipes(&self, source: &dyn ferrite_datapack::Source) -> Self {
        Self {
            advancements: self.advancements.clone(),
            recipes: Self::recipes_of(source),
        }
    }
}

fn known() -> Arc<Known> {
    super::packs::current().known()
}

/// Every advancement, for plugins.
pub fn described() -> serde_json::Value {
    known().described()
}

/// Whether the extracted vanilla data is on this machine.
#[cfg(test)]
pub(super) fn has_data() -> bool {
    !known().advancements.is_empty()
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

/// The criteria of an advancement that a player has met.
pub fn criteria_met(state: &Mutex<GameState>, who: uuid::Uuid, id: &str) -> Vec<String> {
    let state = state.lock().unwrap_or_else(PoisonError::into_inner);
    let owned = state.more.advancements.get(&who).into_iter().flatten();
    owned
        .filter_map(|key| key.strip_prefix(id)?.strip_prefix('#'))
        .map(str::to_owned)
        .collect()
}

/// Gives a player a criterion or takes it away; tells whether that changed anything.
pub fn set_criterion(
    state: &Mutex<GameState>,
    who: uuid::Uuid,
    (id, criterion): (&str, &str),
    take: bool,
) -> bool {
    let known = known();
    if !(known.advancements.get(id)).is_some_and(|it| it.criteria.iter().any(|c| c == criterion)) {
        return false;
    }
    let key = format!("{id}#{criterion}");
    let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
    let more = &mut state.more;
    let owned = more.advancements.entry(who).or_default();
    if owned.contains(&key) != take {
        return false;
    }
    if take {
        owned.remove(&key);
        more.advancements_rev = more.advancements_rev.wrapping_add(1);
    } else {
        super::recipe_unlock::earn(more, who, [key]);
    }
    true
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

fn descendants(all: &Known, root: &str, out: &mut BTreeSet<String>) {
    out.insert(root.to_owned());
    for (id, adv) in &all.advancements {
        if adv.parent.as_deref() == Some(root) && !out.contains(id) {
            descendants(all, id, out);
        }
    }
}

fn ancestors(all: &Known, id: &str, out: &mut BTreeSet<String>) {
    let mut current = Some(id.to_owned());
    while let Some(id) = current {
        if !out.insert(id.clone()) {
            break;
        }
        current = all.advancements.get(&id).and_then(|a| a.parent.clone());
    }
}

fn selected(all: &Known, span: Span, id: Option<&str>) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    match (span, id) {
        (Span::Everything, _) => set.extend(all.advancements.keys().cloned()),
        (Span::Only, Some(id)) => {
            set.insert(id.to_owned());
        }
        (Span::From, Some(id)) => descendants(all, id, &mut set),
        (Span::Until, Some(id)) => ancestors(all, id, &mut set),
        (Span::Through, Some(id)) => {
            descendants(all, id, &mut set);
            ancestors(all, id, &mut set);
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
    let all = known();
    let id = if span == Span::Everything {
        None
    } else {
        let id = id_argument(ctx, "advancement")?;
        if !all.advancements.contains_key(&id) {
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
        if !all
            .advancements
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
    let set = selected(&all, span, id.as_deref());
    let mut tracker = Tracker::default();
    let mut rewards = Vec::new();
    {
        let mut game = ctx.source().state.lock().unwrap();
        for (uuid, player) in targets.iter().zip(&names) {
            let owned = game.more.advancements.entry(*uuid).or_default();
            let mut changed = 0;
            for adv in &set {
                let known = &all.advancements[adv];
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
            super::recipe_unlock::learn(&mut game.more, uuid, &recipes);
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
        known().recipes.clone()
    } else {
        let id = id_argument(ctx, "recipe")?;
        if !known().recipes.contains(&id) {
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
            let changed: Vec<&String> = match give {
                true => super::recipe_unlock::learn(&mut game.more, *uuid, &wanted),
                false => {
                    let known = game.more.recipes.entry(*uuid).or_default();
                    wanted.iter().filter(|id| known.remove(*id)).collect()
                }
            };
            let changed = changed
                .into_iter()
                .map(|id| super::recipe_packets::entries_of(id));
            let changed: usize = changed.sum();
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
        let all = known();
        if all.advancements.is_empty() {
            return; // no extracted vanilla data on this machine
        }
        let from = selected(&all, Span::From, Some("minecraft:story/root"));
        assert!(from.contains("minecraft:story/mine_stone"));
        let until = selected(&all, Span::Until, Some("minecraft:story/mine_stone"));
        assert_eq!(
            until,
            BTreeSet::from([
                "minecraft:story/mine_stone".to_owned(),
                "minecraft:story/root".to_owned()
            ])
        );
        assert!(selected(&all, Span::Everything, None).len() > 100);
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
