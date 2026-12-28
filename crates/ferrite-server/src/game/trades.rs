//! What merchants offer (vanilla `VillagerTrade` and `TradeSet`), with everything the data asks
//! for: the villager variant an offer is limited to, enchantments and the price they add,
//! potions, dyes, stews and explorer maps.
//!
//! `ferrite-entity` drafts offers from compiled tables the moment a villager needs them. The
//! region then draws them again here, where the loot engine and the world are at hand.

use std::{
    collections::HashMap,
    sync::{Arc, OnceLock},
};

use ferrite_entity::{
    EntityStore, Rng,
    villager::{Profession, VillagerState},
};
use ferrite_inventory::Trade;
use ferrite_item::ItemStack;
use ferrite_loot::{LootContext, LootTable};
use serde_json::{Value, json};

use super::anvil::AnvilChunkSource;

/// One `villager_trade` file.
struct Offer {
    wants: ItemStack,
    /// Its price before anything is added; an enchanted book has none of its own.
    price: i32,
    second_wants: Option<ItemStack>,
    /// `gives` with its `given_item_modifier`, as a table of one item.
    gives: LootTable,
    max_uses: i32,
    xp: i32,
    price_multiplier: f32,
    /// Villager variants the offer is limited to; empty for every variant.
    variants: Vec<String>,
    /// Tag of the enchantments that double what enchanting adds to the price.
    doubled: Option<String>,
}

/// One `trade_set` file: how many offers of which trades.
struct Set {
    amount: usize,
    trades: Vec<String>,
}

struct Trades {
    offers: HashMap<String, Offer>,
    /// By path without the namespace: `farmer/level_1`, `wandering_trader/common`.
    sets: HashMap<String, Set>,
}

/// The trades of the extracted vanilla data, loaded on first use; `None` without the data.
fn trades() -> Option<&'static Trades> {
    static TRADES: OnceLock<Option<Trades>> = OnceLock::new();
    TRADES.get_or_init(load).as_ref()
}

fn load() -> Option<Trades> {
    let data = ferrite_protocol::vanilla_generated_dir(Some(std::path::Path::new(env!(
        "CARGO_MANIFEST_DIR"
    ))))
    .join("data/minecraft");
    let mut offers = HashMap::new();
    for (name, json) in json_files(&data.join("villager_trade")) {
        match offer(&json) {
            Some(offer) => {
                offers.insert(format!("minecraft:{name}"), offer);
            }
            None => tracing::warn!("ignoring the villager trade {name}: it cannot be read"),
        }
    }
    let sets: HashMap<_, _> = json_files(&data.join("trade_set"))
        .into_iter()
        .filter_map(|(name, json)| {
            let tag = json.get("trades")?.as_str()?.strip_prefix('#')?;
            Some((
                name,
                Set {
                    amount: json.get("amount")?.as_u64()? as usize,
                    trades: tag_values(&data, tag),
                },
            ))
        })
        .collect();
    (!offers.is_empty() && !sets.is_empty()).then_some(Trades { offers, sets })
}

/// Every JSON file below `root`, by its path without the extension.
fn json_files(root: &std::path::Path) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else if let Ok(relative) = path.strip_prefix(root)
                && relative.extension().is_some_and(|end| end == "json")
                && let Some(json) = read_json(&path)
            {
                let name = relative.with_extension("");
                out.push((name.to_string_lossy().replace('\\', "/"), json));
            }
        }
    }
    out
}

fn read_json(path: &std::path::Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// The entries of a `villager_trade` tag, in the order of the file.
fn tag_values(data: &std::path::Path, tag: &str) -> Vec<String> {
    let tag = tag.trim_start_matches("minecraft:");
    let path = data.join(format!("tags/villager_trade/{tag}.json"));
    let mut out = Vec::new();
    for value in read_json(&path)
        .as_ref()
        .and_then(|json| json.get("values")?.as_array())
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        match value.strip_prefix('#') {
            Some(inner) => out.extend(tag_values(data, inner)),
            None => out.push(value.to_owned()),
        }
    }
    out
}

fn offer(json: &Value) -> Option<Offer> {
    let int = |key: &str, default: i32| {
        (json.get(key)).map_or(Some(default), |value| Some(value.as_i64()? as i32))
    };
    let gives = json.get("gives")?;
    let mut functions = vec![json!({
        "type": "minecraft:set_count",
        "count": gives.get("count").cloned().unwrap_or(json!(1)),
    })];
    if let Some(components) = gives.get("components") {
        functions.push(json!({"type": "minecraft:set_components", "components": components}));
    }
    match json.get("given_item_modifier") {
        Some(Value::Array(modifiers)) => functions.extend(modifiers.iter().cloned()),
        Some(modifier) => functions.push(modifier.clone()),
        None => {}
    }
    let table = json!({
        "type": "minecraft:generic",
        "pools": [{
            "rolls": 1,
            "entries": [{
                "type": "minecraft:item",
                "name": gives.get("id")?,
                "modifier": functions,
            }],
        }],
    });
    Some(Offer {
        wants: cost(json.get("wants")?)?,
        price: json
            .pointer("/wants/count")
            .map_or(Some(1), Value::as_i64)? as i32,
        second_wants: match json.get("additional_wants") {
            Some(wants) => Some(cost(wants)?),
            None => None,
        },
        gives: super::drops::tables()?.parse_table(&table).ok()?,
        max_uses: int("max_uses", 4)?.max(1),
        xp: int("xp", 1)?.max(0),
        price_multiplier: (json.get("reputation_discount"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
            .max(0.0) as f32,
        variants: match json.get("merchant_predicate") {
            None => Vec::new(),
            Some(predicate) => {
                match predicate
                    .pointer("/predicate/minecraft:predicates/minecraft:villager~1variant")?
                {
                    Value::String(variant) => vec![variant.clone()],
                    Value::Array(variants) => variants
                        .iter()
                        .filter_map(|variant| Some(variant.as_str()?.to_owned()))
                        .collect(),
                    _ => return None,
                }
            }
        },
        doubled: match json.get("double_trade_price_enchantments") {
            Some(Value::String(tag)) => tag.strip_prefix('#').map(str::to_owned),
            _ => None,
        },
    })
}

/// Vanilla `TradeCost`.
fn cost(json: &Value) -> Option<ItemStack> {
    let count = json.get("count").map_or(Some(1), Value::as_i64)?;
    let mut stack =
        ItemStack::from_name(json.get("id")?.as_str()?)?.copy_with_count(count.max(1) as i32);
    for (name, value) in json
        .get("components")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        let id = ferrite_item::component_id(name)?;
        let tag = super::item_modifier::tag_of(value).ok()?;
        stack
            .components
            .insert(id, ferrite_item::Component::from_nbt(id, &tag));
    }
    Some(stack)
}

/// Vanilla `VillagerTrade.getOffer`.
fn make(offer: &Offer, variant: &str, context: &LootContext, rng: &mut Rng) -> Option<Trade> {
    if !offer.variants.is_empty() && !offer.variants.iter().any(|only| only == variant) {
        return None;
    }
    let mut rolled = offer
        .gives
        .roll_stacks(context, &mut super::drops::LootRng(rng))
        .into_iter()
        .next()?;
    let mut added = match rolled.components.remove("minecraft:additional_trade_cost") {
        Some(ferrite_nbt::Tag::Int(added)) => added,
        _ => 0,
    };
    if let Some(tag) = &offer.doubled
        && let Some(ferrite_nbt::Tag::Compound(stored)) =
            rolled.components.get("minecraft:stored_enchantments")
        && stored
            .keys()
            .any(|name| ferrite_data::tags::contains("enchantment", tag, name))
    {
        added *= 2;
    }
    let max = offer.wants.max_stack_size();
    let price = (offer.price + added).clamp(0, max);
    if price < 1 {
        return None;
    }
    let wants = offer.wants.copy_with_count(price);
    let gives = super::drops::loot_stack_to_item(rolled)?;
    let mut trade = Trade::new(wants, gives, offer.max_uses, offer.xp);
    trade.second_wants = offer.second_wants.clone();
    trade.price_multiplier = offer.price_multiplier;
    Some(trade)
}

/// Vanilla `AbstractVillager.addOffersFromTradeSet`.
fn draw(
    trades: &Trades,
    set: &str,
    variant: &str,
    context: &LootContext,
    rng: &mut Rng,
    out: &mut Vec<Trade>,
) {
    let Some(set) = trades.sets.get(set) else {
        return;
    };
    let mut left: Vec<&String> = set.trades.iter().collect();
    let mut found = 0;
    while found < set.amount && !left.is_empty() {
        let pick = left.remove(rng.next_int(left.len() as i32) as usize);
        if let Some(offer) = trades.offers.get(pick)
            && let Some(trade) = make(offer, variant, context, rng)
        {
            out.push(trade);
            found += 1;
        }
    }
}

/// Draws the offers of every merchant that only has drafts for some of its levels.
pub fn draw_drafted(
    store: &mut EntityStore,
    source: Option<&Arc<AnvilChunkSource>>,
    rng: &mut Rng,
) {
    for key in store.keys().to_vec() {
        let Some(at) = store.pos(key) else { continue };
        let Some(data) = store.data_mut(key) else {
            continue;
        };
        let uuid = data.uuid;
        let Some(state) = data.villager.as_mut() else {
            continue;
        };
        if state.drafted.is_empty() {
            continue;
        }
        if let Some(trades) = trades() {
            let context = LootContext {
                origin: Some([at.x, at.y, at.z]),
                host: Some(super::drops::ServerLootHost::with_world(source.cloned())),
                trade: true,
                ..LootContext::default()
            };
            let mut offers = state.without_drafts(uuid).to_vec();
            for set in drafted_sets(state) {
                draw(
                    trades,
                    &set,
                    state.villager_type.name(),
                    &context,
                    rng,
                    &mut offers,
                );
            }
            state.offers = offers;
        }
        state.drafted.clear();
    }
}

fn drafted_sets(state: &VillagerState) -> Vec<String> {
    let trader = state.profession == Profession::None;
    let name = state.profession.name().trim_start_matches("minecraft:");
    state
        .drafted
        .iter()
        .map(|&level| match level {
            1 if trader => "wandering_trader/common".to_owned(),
            2 if trader => "wandering_trader/uncommon".to_owned(),
            _ if trader => "wandering_trader/buying".to_owned(),
            level => format!("{name}/level_{level}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrite_item::component_ids as ids;

    fn context() -> LootContext {
        LootContext {
            origin: Some([0.0, 64.0, 0.0]),
            host: Some(super::super::drops::default_host()),
            trade: true,
            ..LootContext::default()
        }
    }

    fn one(name: &str, variant: &str, seed: u64) -> Option<Trade> {
        let trades = trades().expect("vanilla data");
        make(
            &trades.offers[name],
            variant,
            &context(),
            &mut Rng::new(seed),
        )
    }

    #[test]
    fn every_vanilla_trade_and_set_is_read() {
        let trades = trades().expect("vanilla data");
        assert_eq!(trades.offers.len(), 391);
        assert_eq!(trades.sets.len(), 68);
        for (name, set) in &trades.sets {
            assert!(set.trades.len() >= set.amount.min(1), "{name} is empty");
            for trade in &set.trades {
                assert!(trades.offers.contains_key(trade), "{name}: {trade}");
            }
        }
    }

    #[test]
    fn enchanted_offers_cost_what_the_enchantment_is_worth() {
        let name = trades()
            .unwrap()
            .offers
            .keys()
            .find(|name| name.contains("librarian") && name.contains("enchanted_book"))
            .unwrap();
        for seed in 0..200 {
            let trade = one(name, "minecraft:plains", seed).unwrap();
            let Some(ferrite_item::Component::StoredEnchantments(stored)) =
                trade.gives.effective_component(ids::STORED_ENCHANTMENTS)
            else {
                panic!("{:?} has no enchantment", trade.gives);
            };
            let (_, level) = stored.levels.iter().next().unwrap();
            assert!(trade.wants.count >= 2 + 3 * level && trade.wants.count <= 64);
            assert!(
                trade
                    .gives
                    .components
                    .get(ids::ADDITIONAL_TRADE_COST)
                    .is_none()
            );
        }
    }

    #[test]
    fn offers_keep_to_their_variants() {
        let trades = trades().unwrap();
        let (name, offer) = trades
            .offers
            .iter()
            .find(|(_, offer)| offer.variants == ["minecraft:desert"])
            .unwrap();
        assert!(offer.max_uses > 0);
        assert!(one(name, "minecraft:swamp", 1).is_none());
        // Explorer maps need a world to look for structures in.
        let map = "minecraft:cartographer/2/emerald_and_compass_explorer_jungle_map";
        assert!(one(map, "minecraft:swamp", 1).is_none());
    }

    #[test]
    fn a_drafted_merchant_is_drawn_once_and_keeps_its_older_offers() {
        let mut store = EntityStore::new(0);
        let mut rng = Rng::new(3);
        let mob = |kind, rng: &mut Rng| {
            ferrite_entity::mob::new_mob(kind, ferrite_math::Vec3::new(0.0, 64.0, 0.0), rng)
        };
        let trader = store.insert(mob(ferrite_entity::mob::MobKind::WanderingTrader, &mut rng));
        let smith = store.insert(mob(ferrite_entity::mob::MobKind::Villager, &mut rng));
        let uuid = store.data(smith).unwrap().uuid;
        let state = |store: &EntityStore, key| store.data(key).unwrap().villager.clone().unwrap();
        {
            let villager = store.data_mut(smith).unwrap().villager.as_mut().unwrap();
            villager.profession = Profession::Weaponsmith;
            villager.draft_offers(uuid);
        }
        draw_drafted(&mut store, None, &mut rng);
        assert_eq!(state(&store, trader).offers.len(), 9);
        let first = state(&store, smith).offers;
        assert_eq!(first.len(), 2);
        ferrite_entity::villager::add_trade_xp(&mut store, smith, 10);
        assert_eq!(state(&store, smith).drafted, [2]);
        draw_drafted(&mut store, None, &mut rng);
        let both = state(&store, smith);
        assert!(both.drafted.is_empty());
        assert_eq!(both.offers[..2], first);
        assert_eq!(both.offers.len(), 4);
    }
}
