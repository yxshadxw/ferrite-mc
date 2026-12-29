//! What data says about brewing stands and furnaces: the `minecraft:brewing` recipes, and how long
//! a fuel burns (`context_int_provider`).

use ferrite_datapack::{Entry, Source, full_id};
use ferrite_item::{Component, ItemStack, component_ids};
use ferrite_nbt::Tag;
use serde_json::Value;
use std::collections::HashMap;

/// `PotionIngredient`: items, and the potions that may be in them.
#[derive(Debug, Clone)]
struct Ingredient {
    items: Vec<String>,
    /// `None` where any contents do.
    potions: Option<Vec<String>>,
}

impl Ingredient {
    fn test(&self, stack: &ItemStack) -> bool {
        let Some(name) = stack.name() else {
            return false;
        };
        self.items.iter().any(|item| item == name)
            && self.potions.as_ref().is_none_or(|potions| {
                match stack.effective_component(component_ids::POTION_CONTENTS) {
                    Some(Component::PotionContents(contents)) => (contents.potion.as_deref())
                        .is_some_and(|potion| potions.contains(&full_id(potion))),
                    _ => false,
                }
            })
    }
}

#[derive(Debug, Clone)]
struct Recipe {
    input: Ingredient,
    reagent: Ingredient,
    output: ItemStack,
}

/// The brewing recipes and burn times of one set of data packs.
#[derive(Debug, Default)]
pub(super) struct BrewRecipes {
    /// By the item that goes in at the top.
    by_reagent: HashMap<String, Vec<Recipe>>,
    /// Ticks per number provider, in a furnace and in a block of `#fast_cooking`.
    burn: HashMap<String, [i32; 2]>,
}

/// The names behind an id, a tag or a list of ids.
fn names(value: &Value, tags: &HashMap<String, Vec<String>>) -> Option<Vec<String>> {
    match value {
        Value::String(name) => match name.strip_prefix('#') {
            Some(tag) => tags.get(&full_id(tag)).cloned(),
            None => Some(vec![full_id(name)]),
        },
        Value::Array(all) => (all.iter())
            .map(|name| Some(full_id(name.as_str()?)))
            .collect(),
        _ => None,
    }
}

type TagMap = HashMap<String, Vec<String>>;

fn tags(source: &dyn Source, kind: &str) -> TagMap {
    let (tags, _) = ferrite_datapack::resolve_tags(&source.entries(kind), &|_| true);
    (tags.into_iter())
        .map(|(name, members)| (name, members.into_iter().collect()))
        .collect()
}

fn parse(file: &Value, items: &TagMap, potions: &TagMap) -> Result<Recipe, String> {
    let ingredient = |field: &str| -> Result<Ingredient, String> {
        let value = &file[field];
        let wanted = &value["potion_contents"];
        Ok(Ingredient {
            items: names(&value["item"], items).ok_or_else(|| format!("no item in `{field}`"))?,
            potions: match wanted {
                Value::Null => None,
                wanted => Some(
                    names(&wanted["potions"], potions)
                        .ok_or_else(|| format!("no potions in `{field}`"))?,
                ),
            },
        })
    };
    let Tag::Compound(mut output) = super::pack_startup::nbt(&file["output"]) else {
        return Err("no `output`".into());
    };
    if output.get("count").is_none() {
        output.insert("count".into(), Tag::Int(1));
    }
    let output = ItemStack::from_nbt(&output).map_err(|error| format!("`output`: {error}"))?;
    if output.is_empty() {
        return Err("`output` is no item".into());
    }
    Ok(Recipe {
        input: ingredient("input")?,
        reagent: ingredient("reagent")?,
        output,
    })
}

/// The value of a number provider that depends on nothing but the kind of furnace.
fn number(value: &Value, all: &HashMap<String, &Value>, fast: bool, depth: u8) -> Option<i64> {
    if depth > 16 {
        return None;
    }
    if let Some(number) = value.as_i64() {
        return Some(number);
    }
    if let Some(name) = value.as_str() {
        return number(all.get(&full_id(name))?, all, fast, depth + 1);
    }
    let of = |field: &str| number(value.get(field)?, all, fast, depth + 1);
    let kind = full_id(value["type"].as_str()?);
    match kind.strip_prefix("minecraft:")? {
        "constant" => of("value"),
        "sub" => of("left")?.checked_sub(of("right")?),
        "div" => of("left")?.checked_div(of("right")?),
        "add" | "mul" => {
            let inputs = match value.get("inputs")? {
                Value::Array(all) => all.as_slice(),
                one => std::slice::from_ref(one),
            };
            let mut inputs = (inputs.iter()).map(|input| number(input, all, fast, depth + 1));
            if kind.ends_with("add") {
                inputs.try_fold(0_i64, |sum, input| sum.checked_add(input?))
            } else {
                inputs.try_fold(1_i64, |product, input| product.checked_mul(input?))
            }
        }
        "conditional" if full_id(value["condition"].as_str()?) == FAST => {
            of(if fast { "on_true" } else { "on_false" })
        }
        _ => None,
    }
}

const FAST: &str = "minecraft:block/fast_cooking";

impl BrewRecipes {
    /// Reads `source`. `recipes` are its recipe files. The second value says what is wrong with
    /// files that cannot be used.
    pub(super) fn read(source: &dyn Source, recipes: &[Entry]) -> (Self, Vec<String>) {
        let (items, potions) = (tags(source, "tags/item"), tags(source, "tags/potion"));
        let mut made = Self::default();
        let mut failures = Vec::new();
        for (id, file) in recipes {
            if file["type"].as_str().map(full_id).as_deref() != Some("minecraft:brewing") {
                continue;
            }
            match parse(file, &items, &potions) {
                Ok(recipe) => {
                    for item in &recipe.reagent.items {
                        let list = made.by_reagent.entry(item.clone()).or_default();
                        list.push(recipe.clone());
                    }
                }
                Err(reason) => failures.push(format!("recipe {id}: {reason}")),
            }
        }
        let files = source.entries("context_int_provider");
        let all: HashMap<String, &Value> = (files.iter())
            .map(|(id, file)| (id.clone(), &**file))
            .collect();
        for (id, file) in &files {
            let ticks = |fast| i32::try_from(number(file, &all, fast, 0)?).ok();
            if let (Some(slow), Some(fast)) = (ticks(false), ticks(true)) {
                made.burn.insert(id.clone(), [slow, fast]);
            }
        }
        (made, failures)
    }

    /// `BrewingRecipe.assemble` of the recipe for `bottle` with `reagent`.
    pub(super) fn brew(&self, reagent: &ItemStack, bottle: &ItemStack) -> Option<ItemStack> {
        let list = self.by_reagent.get(reagent.name()?)?;
        let recipe = (list.iter())
            .find(|recipe| recipe.input.test(bottle) && recipe.reagent.test(reagent))?;
        Some(recipe.output.clone())
    }

    pub(super) fn is_reagent(&self, item: &ItemStack) -> bool {
        item.name()
            .is_some_and(|name| self.by_reagent.contains_key(name))
    }

    /// How long the fuel burns whose component names the number provider `provider`, or is a number
    /// itself. `fast` is for blast furnaces and smokers.
    pub(super) fn burn_time(&self, provider: &Tag, fast: bool) -> i32 {
        match provider {
            Tag::String(name) => {
                (self.burn.get(&full_id(name.as_str()))).map_or(0, |ticks| ticks[usize::from(fast)])
            }
            Tag::Int(ticks) => *ticks,
            _ => 0,
        }
    }
}
