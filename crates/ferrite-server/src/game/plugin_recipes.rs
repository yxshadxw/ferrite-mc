//! Recipes that plugins add and remove. They stay on top of the data packs, also of those that
//! `/reload` reads.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use ferrite_datapack::{Entry, Source};
use ferrite_item::ItemStack;
use ferrite_recipe::{Ingredient, ItemTags, Recipe, RecipeKind};
use serde_json::Value;
use uuid::Uuid;

use super::commands::GameState;
use crate::plugin_host::item_of;

/// Fields of a recipe that data packs do not have.
const EXACT: &str = "ferrite:exact";
const RESULT: &str = "ferrite:result";
const FRESH: &str = "ferrite:fresh";

/// What plugins changed.
#[derive(Clone, Default)]
pub struct Overlay {
    pub(super) added: BTreeMap<String, Arc<Value>>,
    removed: BTreeSet<String>,
}

static OVERLAY: Mutex<Option<Arc<Overlay>>> = Mutex::new(None);
/// Whether the recipes in use lack a change.
static STALE: AtomicBool = AtomicBool::new(false);
/// Whether somebody is bringing them up to date.
static BUSY: AtomicBool = AtomicBool::new(false);

impl Overlay {
    /// What plugins changed, when they did.
    pub(super) fn current() -> Option<Arc<Self>> {
        OVERLAY
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// `files` with the changes.
    pub(super) fn apply(&self, files: &[Entry]) -> Vec<Entry> {
        let kept = files
            .iter()
            .filter(|(id, _)| !self.added.contains_key(id) && !self.removed.contains(id));
        let added = (self.added.iter()).map(|(id, file)| (id.clone(), Arc::clone(file)));
        let mut all: Vec<Entry> = kept.cloned().chain(added).collect();
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all
    }
}

/// Adds and removes recipes. Players can use them a moment later.
pub fn change(added: Vec<(String, Value)>, removed: Vec<String>, reset: bool) {
    {
        let mut overlay = OVERLAY.lock().unwrap_or_else(PoisonError::into_inner);
        let mut next = match &*overlay {
            Some(old) if !reset => Overlay::clone(old),
            _ => Overlay::default(),
        };
        for id in removed {
            next.added.remove(&id);
            next.removed.insert(id);
        }
        for (id, file) in added {
            next.removed.remove(&id);
            next.added.insert(id, Arc::new(file));
        }
        *overlay = Some(Arc::new(next));
    }
    STALE.store(true, Ordering::SeqCst);
    if BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    // Reading some thousand recipes takes a while, and plugins add many one by one.
    let work = || {
        loop {
            while STALE.swap(false, Ordering::SeqCst) {
                super::packs::refresh();
            }
            BUSY.store(false, Ordering::SeqCst);
            if !STALE.load(Ordering::SeqCst) || BUSY.swap(true, Ordering::SeqCst) {
                break;
            }
        }
    };
    if let Err(error) = std::thread::Builder::new()
        .name("ferrite-plugin-recipes".into())
        .spawn(work)
    {
        BUSY.store(false, Ordering::SeqCst);
        tracing::error!(%error, "the recipes of plugins cannot be read");
    }
}

/// The recipe files of a set of data packs, with the changes of plugins.
pub(super) struct Changed<'a> {
    pub recipes: Vec<Entry>,
    pub rest: &'a dyn Source,
}

impl Source for Changed<'_> {
    fn entries(&self, kind: &str) -> Vec<Entry> {
        if kind == "recipe" {
            self.recipes.clone()
        } else {
            self.rest.entries(kind)
        }
    }
}

/// What a plugin asks of a recipe that vanilla has no words for.
pub(super) struct Precise {
    /// The stacks an ingredient has to be one of, by its name in the recipe.
    exact: HashMap<String, Vec<ItemStack>>,
    pattern: Vec<Vec<char>>,
    /// The result with all its data.
    pub result: Option<ItemStack>,
    /// A smithing recipe whose result takes nothing over from the old item.
    pub fresh: bool,
}

impl Precise {
    /// Those among `files`, by id.
    pub fn read(files: &[Entry]) -> HashMap<String, Self> {
        files
            .iter()
            .filter(|(_, file)| {
                [EXACT, RESULT, FRESH]
                    .iter()
                    .any(|key| file.get(key).is_some())
            })
            .map(|(id, file)| (id.clone(), Self::of(file)))
            .collect()
    }

    fn of(file: &Value) -> Self {
        let exact = file.get(EXACT).and_then(Value::as_object);
        let rows = file.get("pattern").and_then(Value::as_array);
        Self {
            exact: exact
                .into_iter()
                .flatten()
                .map(|(name, stacks)| {
                    let stacks = stacks.as_array().into_iter().flatten();
                    (name.clone(), stacks.filter_map(item_of).collect())
                })
                .collect(),
            pattern: rows
                .into_iter()
                .flatten()
                .map(|row| row.as_str().unwrap_or_default().chars().collect())
                .collect(),
            result: file.get(RESULT).and_then(item_of),
            fresh: file.get(FRESH) == Some(&Value::Bool(true)),
        }
    }

    /// Whether such recipes have a say before the others.
    pub fn is_exact(&self) -> bool {
        !self.exact.is_empty()
    }

    /// Whether the stack will do for the ingredient, apart from its item.
    pub fn accepts(&self, name: &str, stack: &ItemStack) -> bool {
        self.exact.get(name).is_none_or(|stacks| {
            stacks
                .iter()
                .any(|wanted| wanted.is_same_item_same_components(stack))
        })
    }

    /// Whether the recipe makes something of the grid, whose items match it already.
    pub fn fits(&self, recipe: &Recipe, grid: &[ItemStack], width: usize, tags: &ItemTags) -> bool {
        match &recipe.kind {
            RecipeKind::CraftingShaped(shaped) => {
                let height = grid.len() / width.max(1);
                if shaped.width > width || shaped.height > height {
                    return false;
                }
                let place = |left: usize, top: usize, mirrored: bool| {
                    grid.iter().enumerate().all(|(cell, stack)| {
                        let (x, y) = (cell % width, cell / width);
                        let inside = x >= left
                            && x < left + shaped.width
                            && y >= top
                            && y < top + shaped.height;
                        if !inside {
                            return stack.is_empty();
                        }
                        let column = if mirrored {
                            shaped.width - 1 - (x - left)
                        } else {
                            x - left
                        };
                        let row = y - top;
                        let symbol = self.pattern.get(row).and_then(|row| row.get(column));
                        match (&shaped.pattern[row][column], symbol) {
                            (Some(ingredient), Some(symbol)) => {
                                self.takes(ingredient, &symbol.to_string(), stack, tags)
                            }
                            _ => stack.is_empty(),
                        }
                    })
                };
                (0..=height - shaped.height).any(|top| {
                    (0..=width - shaped.width)
                        .any(|left| place(left, top, false) || place(left, top, true))
                })
            }
            RecipeKind::CraftingShapeless(shapeless) => {
                let stacks: Vec<&ItemStack> = grid.iter().filter(|s| !s.is_empty()).collect();
                stacks.len() == shapeless.ingredients.len()
                    && self.assign(&shapeless.ingredients, &stacks, 0, &mut 0, tags)
            }
            _ => true,
        }
    }

    fn takes(
        &self,
        ingredient: &Ingredient,
        name: &str,
        stack: &ItemStack,
        tags: &ItemTags,
    ) -> bool {
        stack
            .name()
            .is_some_and(|item| !stack.is_empty() && ingredient.matches(item, tags))
            && self.accepts(name, stack)
    }

    /// Whether each ingredient from `next` on gets a stack of its own; `used` has a bit for each
    /// stack.
    fn assign(
        &self,
        ingredients: &[Ingredient],
        stacks: &[&ItemStack],
        next: usize,
        used: &mut u32,
        tags: &ItemTags,
    ) -> bool {
        let Some(ingredient) = ingredients.get(next) else {
            return true;
        };
        for (index, stack) in stacks.iter().enumerate() {
            let bit = 1 << index;
            if *used & bit != 0 || !self.takes(ingredient, &next.to_string(), stack, tags) {
                continue;
            }
            *used |= bit;
            if self.assign(ingredients, stacks, next + 1, used, tags) {
                return true;
            }
            *used &= !bit;
        }
        false
    }
}

/// Every recipe of the data packs, without what plugins changed.
pub fn of_packs() -> Value {
    let packs = super::packs::current();
    let all = (packs.recipe_files().iter()).map(|(id, file)| (id.clone(), Value::clone(file)));
    Value::Object(all.collect())
}

/// What a crafting grid of `width` columns makes: the recipe, the result, and the cell whose item
/// stays.
pub fn craft(grid: &[ItemStack], width: usize) -> Option<(String, ItemStack, Option<usize>)> {
    // A plugin asks about recipes it added just before.
    if STALE.swap(false, Ordering::SeqCst) {
        super::packs::refresh();
    } else {
        super::packs::settle();
    }
    let crafter = super::crafting::crafter();
    let id = crafter.recipe_id(grid, width)?;
    let result = crafter.craft(grid, width);
    Some((id, result, crafter.remainder(grid, width)))
}

/// The recipes in the book of a player.
pub fn learned(state: &Mutex<GameState>, who: Uuid) -> Vec<String> {
    let state = state.lock().unwrap_or_else(PoisonError::into_inner);
    let known = state.more.recipes.get(&who);
    known.map_or_else(Vec::new, |known| known.iter().cloned().collect())
}

/// Puts recipes into the book of a player or takes them out; tells how many that changed.
pub fn learn(state: &Mutex<GameState>, who: Uuid, recipes: &[String], take: bool) -> usize {
    let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
    if !take {
        return super::recipe_unlock::learn(&mut state.more, who, recipes).len();
    }
    let Some(known) = state.more.recipes.get_mut(&who) else {
        return 0;
    };
    let gone = recipes.iter().filter(|id| known.remove(*id)).count();
    if gone > 0 {
        state.more.recipes_rev = state.more.recipes_rev.wrapping_add(1);
    }
    gone
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin_host::item_json;
    use ferrite_inventory::{Crafter as _, FurnaceKind};
    use ferrite_item::{Component, component_ids};
    use serde_json::json;

    fn named(item: &str, damage: i32) -> ItemStack {
        let mut stack = ItemStack::from_name(item).unwrap();
        let damage = Component::Damage(damage);
        stack.components.insert(component_ids::DAMAGE, damage);
        stack
    }

    fn file(id: &str, file: Value) -> Entry {
        (id.to_owned(), Arc::new(file))
    }

    fn crafter(files: Vec<Entry>) -> Arc<super::super::crafting::RecipeCrafter> {
        struct Only(Vec<Entry>);
        impl Source for Only {
            fn entries(&self, kind: &str) -> Vec<Entry> {
                if kind == "recipe" {
                    self.0.clone()
                } else {
                    Vec::new()
                }
            }
        }
        super::super::crafting::load(&Only(files)).0.unwrap()
    }

    #[test]
    fn exact_ingredients_come_before_ordinary_ones() {
        let worn = named("minecraft:wooden_sword", 7);
        let plain = ItemStack::from_name("minecraft:wooden_sword").unwrap();
        let stick = ItemStack::from_name("minecraft:stick").unwrap();
        let none = ItemStack::empty();
        let made = named("minecraft:iron_sword", 3);
        let all = crafter(vec![
            file(
                "a:plain",
                json!({"type": "minecraft:crafting_shaped", "pattern": ["XY"],
                    "key": {"X": "minecraft:wooden_sword", "Y": "minecraft:stick"},
                    "result": {"id": "minecraft:dirt"}}),
            ),
            file(
                "b:exact",
                json!({"type": "minecraft:crafting_shaped", "pattern": ["XY"],
                    "key": {"X": "minecraft:wooden_sword", "Y": "minecraft:stick"},
                    "result": {"id": "minecraft:iron_sword"},
                    "ferrite:exact": {"X": [item_json(&worn)]},
                    "ferrite:result": item_json(&made)}),
            ),
            file(
                "b:mixed",
                json!({"type": "minecraft:crafting_shapeless",
                    "ingredients": ["minecraft:wooden_sword", "minecraft:wooden_sword"],
                    "result": {"id": "minecraft:diamond"},
                    "ferrite:exact": {"1": [item_json(&worn)]}}),
            ),
            file(
                "b:cook",
                json!({"type": "minecraft:smelting", "ingredient": "minecraft:wooden_sword",
                    "result": {"id": "minecraft:coal"}, "cookingtime": 10,
                    "ferrite:exact": {"ingredient": [item_json(&worn)]}}),
            ),
        ]);
        let id = |grid: &[&ItemStack], width: usize| {
            let grid: Vec<ItemStack> = grid.iter().map(|stack| (*stack).clone()).collect();
            all.recipe_id(&grid, width)
        };
        // Anywhere in the grid, and mirrored.
        for grid in [[&none, &none, &worn, &stick], [&stick, &worn, &none, &none]] {
            assert_eq!(id(&grid, 2).as_deref(), Some("b:exact"));
        }
        assert_eq!(id(&[&plain, &stick], 2).as_deref(), Some("a:plain"));
        assert_eq!(all.craft(&[worn.clone(), stick.clone()], 2), made);
        for grid in [[&worn, &plain], [&plain, &worn], [&worn, &worn]] {
            assert_eq!(id(&grid, 2).as_deref(), Some("b:mixed"));
        }
        assert_eq!(id(&[&plain, &plain], 2), None);
        assert!(all.cook(FurnaceKind::Furnace, &worn).is_some());
        assert!(all.cook(FurnaceKind::Furnace, &plain).is_none());
    }

    #[test]
    fn changes_lie_on_top_of_the_files() {
        let own = [file("a:one", json!(1)), file("a:two", json!(2))];
        let overlay = Overlay {
            added: BTreeMap::from([
                ("a:one".to_owned(), Arc::new(json!(10))),
                ("a:new".to_owned(), Arc::new(json!(3))),
            ]),
            removed: BTreeSet::from(["a:two".to_owned()]),
        };
        let all: Vec<_> = (overlay.apply(&own).into_iter())
            .map(|(id, file)| (id, file.as_i64()))
            .collect();
        assert_eq!(
            all,
            [
                ("a:new".to_owned(), Some(3)),
                ("a:one".to_owned(), Some(10))
            ]
        );
    }
}
