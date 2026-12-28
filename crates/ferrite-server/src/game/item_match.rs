//! Item predicates of commands (`#swords[damage=1|enchantments~[...]]`): `ItemPredicateArgument`
//! and the data component predicates of `net.minecraft.core.component.predicates`.
//!
//! The predicates look at components as they are saved. A predicate vanilla would not have
//! accepted matches nothing.

use ferrite_command::arguments::item::{ItemKind, ItemPredicateArgument, ItemTest};
use ferrite_item::{Component, ItemStack, component_id, item_name};
use ferrite_nbt::{Compound, Tag};

use super::block_tags::members_of;
use super::nbt_path::elements;
use super::selectors::nbt_matches;

/// The predicate `text` spells; `None` for one that does not parse.
pub(super) fn parse(text: &str) -> Option<ItemPredicateArgument> {
    ItemPredicateArgument::parse(&mut ferrite_command::StringReader::new(text)).ok()
}

pub(super) fn matches(predicate: &ItemPredicateArgument, stack: &ItemStack) -> bool {
    let of_kind = match &predicate.kind {
        ItemKind::Any => true,
        ItemKind::Item(id) => item_name(stack.item).is_some_and(|name| id == name),
        ItemKind::Tag(tag) => in_set("item", &Tag::String(format!("#{tag}")), item_of(stack)),
    };
    of_kind
        && predicate.conditions.iter().all(|alternatives| {
            (alternatives.iter()).any(|(negated, test)| passes(test, stack) != *negated)
        })
}

fn item_of(stack: &ItemStack) -> &'static str {
    item_name(stack.item).unwrap_or_default()
}

fn passes(test: &ItemTest, stack: &ItemStack) -> bool {
    match test {
        ItemTest::Has(name) => name == "minecraft:count" || has(stack, name),
        ItemTest::Is(name, value) | ItemTest::Matches(name, value) if name == "minecraft:count" => {
            within(Some(value), f64::from(stack.count))
        }
        ItemTest::Is(name, value) => is_exactly(stack, name, value),
        ItemTest::Matches(name, value) => component_predicate(stack, name, value),
    }
}

fn has(stack: &ItemStack, component: &str) -> bool {
    component_id(component).is_some_and(|id| stack.effective_component(id).is_some())
}

fn is_exactly(stack: &ItemStack, component: &str, value: &Tag) -> bool {
    let Some(id) = component_id(component) else {
        return false;
    };
    match (
        stack.effective_component(id),
        Component::from_nbt(id, value),
    ) {
        (Some(Component::Opaque(actual)), Component::Opaque(expected)) => same(&expected, &actual),
        (Some(actual), expected) => actual == expected,
        (None, _) => false,
    }
}

/// Equality of values whose number types a codec would even out.
fn same(expected: &Tag, actual: &Tag) -> bool {
    match (expected, actual) {
        (Tag::Compound(a), Tag::Compound(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(key, value)| b.get(key).is_some_and(|there| same(value, there)))
        }
        (Tag::List(a), Tag::List(b)) => {
            let (a, b) = (elements(a), elements(b));
            a.len() == b.len() && a.iter().zip(&b).all(|(a, b)| same(a, b))
        }
        _ => match (number(expected), number(actual)) {
            (Some(a), Some(b)) => a as f32 == b as f32,
            _ => expected == actual,
        },
    }
}

fn number(tag: &Tag) -> Option<f64> {
    Some(match tag {
        Tag::Byte(v) => f64::from(*v),
        Tag::Short(v) => f64::from(*v),
        Tag::Int(v) => f64::from(*v),
        Tag::Long(v) => *v as f64,
        Tag::Float(v) => f64::from(*v),
        Tag::Double(v) => *v,
        _ => return None,
    })
}

/// Whether `value` is in the range `bounds` (a number, or `{min,max}`); no range is any.
fn within(bounds: Option<&Tag>, value: f64) -> bool {
    match bounds {
        None => true,
        Some(Tag::Compound(ends)) => {
            let end = |key: &str| ends.get(key).and_then(number);
            end("min").is_none_or(|min| min <= value) && end("max").is_none_or(|max| value <= max)
        }
        Some(exact) => number(exact) == Some(value),
    }
}

fn full_id(id: &str) -> String {
    match id.contains(':') {
        true => id.to_owned(),
        false => format!("minecraft:{id}"),
    }
}

fn is_id(wanted: &Tag, id: &str) -> bool {
    matches!(wanted, Tag::String(wanted) if full_id(wanted) == full_id(id))
}

/// Whether the holder set `set` (an id, a `#tag` or a list of ids) has `id`.
fn in_set(registry: &'static str, set: &Tag, id: &str) -> bool {
    match set {
        Tag::String(tag) if tag.starts_with('#') => {
            members_of(registry, tag).is_some_and(|members| members.contains(&full_id(id)))
        }
        Tag::List(ids) => elements(ids).iter().any(|wanted| is_id(wanted, id)),
        one => is_id(one, id),
    }
}

/// `field` of `wanted` is absent, or a set with the id the component has at `actual`.
fn set_field(wanted: &Compound, field: &str, registry: &'static str, actual: Option<&Tag>) -> bool {
    wanted.get(field).is_none_or(|set| match actual {
        Some(Tag::String(id)) => in_set(registry, set, id),
        _ => false,
    })
}

fn flag(tag: Option<&Tag>) -> bool {
    tag.and_then(number).is_some_and(|value| value != 0.0)
}

/// `CollectionPredicate`: `{contains:[..],count:[{test:..,count:..}],size:..}`.
fn collection<T>(wanted: Option<&Tag>, items: &[T], test: impl Fn(&Tag, &T) -> bool) -> bool {
    let wanted = match wanted {
        None => return true,
        Some(Tag::Compound(wanted)) => wanted,
        Some(_) => return false,
    };
    let list = |key: &str| match wanted.get(key) {
        Some(Tag::List(list)) => elements(list),
        _ => Vec::new(),
    };
    let contains = list("contains")
        .iter()
        .all(|wanted| items.iter().any(|item| test(wanted, item)));
    let counts = list("count").iter().all(|entry| match entry {
        Tag::Compound(entry) => entry.get("test").is_some_and(|wanted| {
            let count = items.iter().filter(|item| test(wanted, item)).count();
            within(entry.get("count"), count as f64)
        }),
        _ => false,
    });
    contains && counts && within(wanted.get("size"), items.len() as f64)
}

/// The predicate `name` of the registry `data_component_predicate_type`; the name of any other
/// component only asks for that component.
fn component_predicate(stack: &ItemStack, name: &str, wanted: &Tag) -> bool {
    let id = component_id(name);
    let component = id.and_then(|id| stack.effective_component(id));
    let short = name.strip_prefix("minecraft:").unwrap_or(name);
    if short == "custom_data" {
        let wanted = match wanted {
            Tag::String(text) => ferrite_nbt::snbt::parse(text).ok(),
            tag => Some(tag.clone()),
        };
        let there = component.and_then(|component| component.to_nbt().ok());
        let there = there.unwrap_or_else(|| Tag::Compound(Compound::new()));
        return wanted.is_some_and(|wanted| nbt_matches(&wanted, &there));
    }
    let Some(component) = component else {
        return false;
    };
    let Ok(value) = component.to_nbt() else {
        return false;
    };
    let empty = Compound::new();
    let fields = match wanted {
        Tag::Compound(fields) => fields,
        _ => &empty,
    };
    let actual = match &value {
        Tag::Compound(actual) => actual,
        _ => &empty,
    };
    let list = |key: &str| match actual.get(key) {
        Some(Tag::List(list)) => elements(list),
        _ => Vec::new(),
    };
    match short {
        "damage" => {
            let damage = number(&value).unwrap_or_default();
            let left = f64::from(stack.max_damage().unwrap_or(0)) - damage;
            within(fields.get("durability"), left) && within(fields.get("damage"), damage)
        }
        "enchantments" | "stored_enchantments" => {
            let (Component::Enchantments(there) | Component::StoredEnchantments(there)) =
                &component
            else {
                return false;
            };
            let Tag::List(wanted) = wanted else {
                return false;
            };
            (elements(wanted).iter()).all(|wanted| enchantment(wanted, there))
        }
        "potion_contents" => {
            let Component::PotionContents(contents) = &component else {
                return false;
            };
            let potion = contents.potion.clone().map(Tag::String);
            let effects = ferrite_entity::potion::effects_from_component(contents);
            set_field(fields, "potions", "potion", potion.as_ref())
                && collection(fields.get("effects"), &effects, effect)
        }
        "container" => {
            let stacks = match &value {
                Tag::List(list) => elements(list),
                _ => Vec::new(),
            };
            let stacks: Vec<_> = (stacks.iter())
                .filter_map(|slot| match slot {
                    Tag::Compound(slot) => nested(slot.get("item")?),
                    _ => None,
                })
                .collect();
            collection(fields.get("items"), &stacks, item)
        }
        "bundle_contents" => {
            let stacks = match &value {
                Tag::List(list) => elements(list),
                _ => list("items"),
            };
            let stacks: Vec<_> = stacks.iter().filter_map(nested).collect();
            collection(fields.get("items"), &stacks, item)
        }
        "firework_explosion" => explosion(wanted, &value),
        "fireworks" => {
            let flight = actual
                .get("flight_duration")
                .and_then(number)
                .unwrap_or_default();
            collection(
                fields.get("explosions"),
                &list("explosions"),
                |wanted, there| explosion(wanted, there),
            ) && within(fields.get("flight_duration"), flight)
        }
        "writable_book_content" => {
            collection(fields.get("pages"), &list("pages"), |wanted, page| {
                wanted == raw(page)
            })
        }
        "written_book_content" => {
            let title = actual.get("title").map(raw);
            let equal = |key: &str, there: Option<&Tag>| {
                fields.get(key).is_none_or(|wanted| Some(wanted) == there)
            };
            let generation = actual
                .get("generation")
                .and_then(number)
                .unwrap_or_default();
            let resolved = flag(actual.get("resolved"));
            equal("author", actual.get("author"))
                && equal("title", title)
                && within(fields.get("generation"), generation)
                && (fields.get("resolved")).is_none_or(|wanted| flag(Some(wanted)) == resolved)
                && collection(fields.get("pages"), &list("pages"), |wanted, page| {
                    let text = |tag: &Tag| ferrite_text::Component::from_nbt(tag).ok();
                    text(wanted).is_some_and(|wanted| Some(wanted) == text(raw(page)))
                })
        }
        "attribute_modifiers" => {
            let modifiers = match &value {
                Tag::List(list) => elements(list),
                _ => list("modifiers"),
            };
            collection(fields.get("modifiers"), &modifiers, modifier)
        }
        "trim" => {
            set_field(fields, "material", "trim_material", actual.get("material"))
                && set_field(fields, "pattern", "trim_pattern", actual.get("pattern"))
        }
        "jukebox_playable" => {
            let song = actual.get("song").unwrap_or(&value);
            set_field(fields, "song", "jukebox_song", Some(song))
        }
        "villager/variant" => {
            matches!(&value, Tag::String(id) if in_set("villager_type", wanted, id))
        }
        _ => true,
    }
}

/// The text of a page or title, which may come with a filtered version.
fn raw(tag: &Tag) -> &Tag {
    match tag {
        Tag::Compound(both) => both.get("raw").unwrap_or(tag),
        _ => tag,
    }
}

fn nested(tag: &Tag) -> Option<ItemStack> {
    match tag {
        Tag::Compound(stack) => ItemStack::from_nbt(stack).ok(),
        _ => None,
    }
}

/// `ItemPredicate`: `{items:..,count:..,components:{..},predicates:{..}}`.
pub(super) fn item(wanted: &Tag, stack: &ItemStack) -> bool {
    let Tag::Compound(wanted) = wanted else {
        return false;
    };
    let each = |key: &str, test: &dyn Fn(&str, &Tag) -> bool| match wanted.get(key) {
        None => true,
        Some(Tag::Compound(entries)) => {
            (entries.iter()).all(|(name, value)| test(&full_id(name), value))
        }
        Some(_) => false,
    };
    (wanted.get("items")).is_none_or(|items| in_set("item", items, item_of(stack)))
        && within(wanted.get("count"), f64::from(stack.count))
        && each("components", &|name, value| is_exactly(stack, name, value))
        && each("predicates", &|name, value| {
            component_predicate(stack, name, value)
        })
}

/// `EnchantmentPredicate.containedIn`.
fn enchantment(wanted: &Tag, there: &ferrite_item::Enchantments) -> bool {
    let Tag::Compound(wanted) = wanted else {
        return false;
    };
    let levels = wanted.get("levels");
    there.levels.iter().any(|(id, level)| {
        (wanted.get("enchantments")).is_none_or(|set| in_set("enchantment", set, id))
            && within(levels, f64::from(*level))
    })
}

/// `MobEffectsPredicate.test`: the map names the effect, and what it says of it holds.
fn effect(wanted: &Tag, there: &ferrite_entity::effect::MobEffectInstance) -> bool {
    let Tag::Compound(wanted) = wanted else {
        return false;
    };
    let name = ferrite_entity::effect::Effect::from_id(there.effect).name();
    wanted.iter().any(|(id, wanted)| {
        let Tag::Compound(wanted) = wanted else {
            return false;
        };
        let is = |key: &str, there: bool| {
            (wanted.get(key)).is_none_or(|wanted| flag(Some(wanted)) == there)
        };
        full_id(id) == full_id(name)
            && within(wanted.get("amplifier"), f64::from(there.amplifier))
            && within(wanted.get("duration"), f64::from(there.duration))
            && is("ambient", there.ambient)
            && is("visible", there.visible)
    })
}

fn explosion(wanted: &Tag, there: &Tag) -> bool {
    let (Tag::Compound(wanted), Tag::Compound(there)) = (wanted, there) else {
        return false;
    };
    let is = |key: &str| {
        (wanted.get(key)).is_none_or(|wanted| flag(Some(wanted)) == flag(there.get(key)))
    };
    (wanted.get("shape")).is_none_or(|shape| Some(shape) == there.get("shape"))
        && is("has_twinkle")
        && is("has_trail")
}

/// `AttributeModifiersPredicate.EntryPredicate`.
fn modifier(wanted: &Tag, there: &Tag) -> bool {
    let (Tag::Compound(wanted), Tag::Compound(there)) = (wanted, there) else {
        return false;
    };
    let any_slot = Tag::String("any".to_owned());
    set_field(wanted, "attribute", "attribute", there.get("type"))
        && (wanted.get("id")).is_none_or(|wanted| match there.get("id") {
            Some(Tag::String(id)) => is_id(wanted, id),
            _ => false,
        })
        && within(
            wanted.get("amount"),
            there.get("amount").and_then(number).unwrap_or_default(),
        )
        && (wanted.get("operation")).is_none_or(|wanted| Some(wanted) == there.get("operation"))
        && (wanted.get("slot"))
            .is_none_or(|wanted| wanted == there.get("slot").unwrap_or(&any_slot))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stack(text: &str) -> ItemStack {
        super::super::commands_item::stack_for(text, 1).unwrap()
    }

    fn check(stack: &ItemStack, cases: &[(&str, bool)]) {
        for (text, expected) in cases {
            let predicate = parse(text).unwrap_or_else(|| panic!("{text} does not parse"));
            assert_eq!(matches(&predicate, stack), *expected, "{text}");
        }
    }

    #[test]
    fn components_are_compared_whole_and_predicates_in_part() {
        let sword = stack(
            "diamond_sword[damage=5,custom_data={a:1,b:'x'},enchantments={sharpness:3,unbreaking:1}]",
        );
        check(
            &sword,
            &[
                ("*", true),
                ("diamond_sword", true),
                ("dirt", false),
                ("*[damage]", true),
                ("*[!damage]", false),
                ("*[custom_name]", false),
                ("*[max_stack_size=1]", true),
                ("*[damage=5]", true),
                ("*[damage=6|damage=5]", true),
                ("*[damage=5,count=2]", false),
                ("*[count={min:1}]", true),
                ("*[custom_data={a:1}]", false),
                ("*[custom_data={a:1,b:'x'}]", true),
                ("*[custom_data~{a:1}]", true),
                ("*[custom_data~{a:2}]", false),
                ("*[damage~{damage:{min:4},durability:1556}]", true),
                ("*[damage~{durability:{max:10}}]", false),
                (
                    "*[enchantments~[{enchantments:'sharpness',levels:{min:3}}]]",
                    true,
                ),
                (
                    "*[enchantments~[{enchantments:'sharpness',levels:4}]]",
                    false,
                ),
                (
                    "*[enchantments~[{enchantments:['unbreaking']},{levels:3}]]",
                    true,
                ),
                ("*[enchantments~[{enchantments:'mending'}]]", false),
                (
                    "*[attribute_modifiers~{modifiers:{contains:[{slot:'mainhand',attribute:'attack_damage'}]}}]",
                    true,
                ),
                ("*[attribute_modifiers~{modifiers:{size:9}}]", false),
                ("*[max_stack_size~{}]", true),
                ("*[lore~{}]", true),
                ("*[custom_name~{}]", false),
            ],
        );
    }

    #[test]
    fn collections_are_searched_and_counted() {
        let bundle = stack(
            "bundle[bundle_contents=[{id:'dirt',count:3},{id:'stone',components:{damage:1}}]]",
        );
        check(
            &bundle,
            &[
                ("*[bundle_contents~{items:{size:2}}]", true),
                (
                    "*[bundle_contents~{items:{contains:[{items:'dirt',count:3}]}}]",
                    true,
                ),
                (
                    "*[bundle_contents~{items:{contains:[{items:'dirt',count:4}]}}]",
                    false,
                ),
                (
                    "*[bundle_contents~{items:{contains:[{components:{damage:1}}]}}]",
                    true,
                ),
                (
                    "*[bundle_contents~{items:{count:[{test:{items:['dirt','sand']},count:1}]}}]",
                    true,
                ),
                (
                    "*[bundle_contents~{items:{count:[{test:{items:['dirt','sand']},count:2}]}}]",
                    false,
                ),
            ],
        );
        let potion = stack("potion[potion_contents={potion:'swiftness'}]");
        check(
            &potion,
            &[
                ("*[potion_contents~{potions:'swiftness'}]", true),
                ("*[potion_contents~{potions:['water']}]", false),
                (
                    "*[potion_contents~{effects:{contains:[{speed:{amplifier:0}}]}}]",
                    true,
                ),
                (
                    "*[potion_contents~{effects:{contains:[{speed:{amplifier:1}}]}}]",
                    false,
                ),
            ],
        );
        let rocket = stack(
            "firework_rocket[fireworks={flight_duration:2,explosions:[{shape:'star',has_trail:true}]}]",
        );
        check(
            &rocket,
            &[
                ("*[fireworks~{flight_duration:2}]", true),
                (
                    "*[fireworks~{explosions:{contains:[{shape:'star',has_twinkle:false}]}}]",
                    true,
                ),
                (
                    "*[fireworks~{explosions:{contains:[{shape:'burst'}]}}]",
                    false,
                ),
            ],
        );
        let disc = stack("music_disc_cat");
        check(
            &disc,
            &[
                ("*[jukebox_playable~{song:'cat'}]", true),
                ("*[jukebox_playable~{song:'far'}]", false),
                ("*[jukebox_playable~{}]", true),
            ],
        );
    }
}
