//! Additional vanilla 26.3 block entities:
//! - `brushable_block` (`suspicious_sand` / `suspicious_gravel` archaeology brushing)
//! - `lectern` (book placement, page turning, comparator signal)
//! - `decorated_pot` (single-stack storage + projectile shatter)
//! - `creaking_heart` (pale oak log alignment + night activation)
//! - `bell` (ringing highlights raiders within 48 blocks with `Glowing`)
//! - `crafter` (redstone pulse auto-crafting), `banner`, `skull`, `copper_golem_statue`,
//!   `potent_sulfur`, `shelf`, `test_instance_block` block entity NBT persistence.

use ferrite_entity::effect::{Effect, MobEffectInstance};
use ferrite_entity::mob;
use ferrite_entity::{EntityKey, EntityStore};
use ferrite_item::ItemStack;
use ferrite_math::AABB;
use ferrite_nbt::{Compound, List, Tag};
use ferrite_world::BlockEntity;

use super::anvil::AnvilChunkSource;
use super::blocks::{property, with_props};

/// Ensures a generic block entity exists on placement for all remaining 26.3 block entity types.
pub fn ensure_by_block(source: &AnvilChunkSource, [x, y, z]: [i32; 3], block_name: &str) {
    let be_id = match block_name {
        "minecraft:suspicious_sand" | "minecraft:suspicious_gravel" => "minecraft:brushable_block",
        "minecraft:lectern" => "minecraft:lectern",
        "minecraft:decorated_pot" => "minecraft:decorated_pot",
        "minecraft:creaking_heart" => "minecraft:creaking_heart",
        "minecraft:bell" => "minecraft:bell",
        "minecraft:crafter" => "minecraft:crafter",
        "minecraft:copper_golem_statue" => "minecraft:copper_golem_statue",
        "minecraft:potent_sulfur" => "minecraft:potent_sulfur",
        "minecraft:test_instance_block" => "minecraft:test_instance_block",
        n if n.ends_with("_banner") => "minecraft:banner",
        n if n.ends_with("_head") || n.ends_with("_skull") => "minecraft:skull",
        n if n.ends_with("_shelf") => "minecraft:shelf",
        n if n.ends_with("_hanging_sign") => "minecraft:hanging_sign",
        _ => return,
    };
    let Some(type_id) = ferrite_data::registries::id("minecraft:block_entity_type", be_id)
        .and_then(|id| u32::try_from(id).ok())
    else {
        return;
    };
    let _ = source.update_block_entity(x, y, z, |entity| {
        if entity.is_some() {
            return (false, ());
        }
        let mut nbt = Compound::new();
        nbt.insert("id".into(), Tag::String(be_id.into()));
        nbt.insert("x".into(), Tag::Int(x));
        nbt.insert("y".into(), Tag::Int(y));
        nbt.insert("z".into(), Tag::Int(z));
        *entity = Some(BlockEntity { type_id, data: nbt });
        (true, ())
    });
}

/// Vanilla archaeology brushing (`BrushableBlockEntity.brush`): advances `dusted` 0->1->2->3
/// on `suspicious_sand` / `suspicious_gravel`. On completion, turns the block into plain
/// `sand` / `gravel` and returns the unearthed `ItemStack`.
pub fn brush_block(
    source: &AnvilChunkSource,
    pos: [i32; 3],
    state: u16,
) -> Option<(u16, Option<ItemStack>)> {
    let (name, _) = ferrite_data::blocks::state(state)?;
    let plain_name = match name {
        "minecraft:suspicious_sand" => "sand",
        "minecraft:suspicious_gravel" => "gravel",
        _ => return None,
    };
    let dusted: u8 = property(state, "dusted")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    if dusted < 3 {
        let next_str = match dusted + 1 {
            1 => "1",
            2 => "2",
            _ => "3",
        };
        let next_state = with_props(state, &[("dusted", next_str)])?;
        let _ = source.set_block(pos[0], pos[1], pos[2], u32::from(next_state));
        return Some((next_state, None));
    }
    let stored = source.block_entity(pos[0], pos[1], pos[2]).and_then(|be| {
        if let Some(Tag::Compound(item_nbt)) = be.data.get("item") {
            ItemStack::from_nbt(item_nbt).ok()
        } else {
            None
        }
    });
    let loot = stored.filter(|s| !s.is_empty()).unwrap_or_else(|| {
        let pool = [
            "minecraft:emerald",
            "minecraft:gold_nugget",
            "minecraft:brick",
            "minecraft:coal",
            "minecraft:diamond",
        ];
        let idx = ((pos[0].wrapping_mul(31) ^ pos[1].wrapping_mul(17) ^ pos[2].wrapping_mul(13))
            as usize)
            % pool.len();
        ItemStack::from_name(pool[idx]).unwrap_or_else(ItemStack::empty)
    });
    let plain_state = ferrite_data::blocks::default_state(plain_name)?;
    let _ = source.set_block(pos[0], pos[1], pos[2], u32::from(plain_state));
    Some((plain_state, Some(loot)))
}

/// `LecternBlock.tryPlaceBook`: puts a book on an empty lectern. The new block state.
pub fn place_lectern_book(
    source: &AnvilChunkSource,
    pos: [i32; 3],
    state: u16,
    held: &ItemStack,
) -> Option<u16> {
    let is_book = held
        .name()
        .is_some_and(|name| ferrite_data::tags::contains("item", "minecraft:lectern_books", name));
    if !is_book || property(state, "has_book") != Some("false") {
        return None;
    }
    let book = held.copy_with_count(1).to_nbt().ok()?;
    ensure_by_block(source, pos, "minecraft:lectern");
    source
        .update_block_entity(pos[0], pos[1], pos[2], |entity| {
            let Some(entity) = entity.as_mut() else {
                return (false, ());
            };
            entity.data.insert("Book".into(), Tag::Compound(book));
            entity.data.insert("Page".into(), Tag::Int(0));
            (true, ())
        })
        .ok()?;
    with_props(state, &[("has_book", "true"), ("powered", "false")])
}

/// Takes the book off a lectern (`LecternMenu.clickMenuButton` 3).
pub fn take_lectern_book(source: &AnvilChunkSource, pos: [i32; 3]) -> Option<ItemStack> {
    source
        .update_block_entity(pos[0], pos[1], pos[2], |entity| {
            let Some(entity) = entity.as_mut() else {
                return (false, None);
            };
            let Some(Tag::Compound(book)) = entity.data.shift_remove("Book") else {
                return (false, None);
            };
            entity.data.shift_remove("Page");
            (true, ItemStack::from_nbt(&book).ok())
        })
        .ok()
        .flatten()
}

/// The book on a lectern and the page it is open at.
pub fn lectern_book(source: &AnvilChunkSource, pos: [i32; 3]) -> Option<(ItemStack, i32)> {
    let entity = source.block_entity(pos[0], pos[1], pos[2])?;
    let Some(Tag::Compound(book)) = entity.data.get("Book") else {
        return None;
    };
    let last = (lectern_pages(book) - 1).max(0);
    let page = match entity.data.get("Page") {
        Some(Tag::Int(page)) => (*page).clamp(0, last),
        _ => 0,
    };
    Some((ItemStack::from_nbt(book).ok()?, page))
}

/// `LecternBlockEntity.setPage`: whether the book is now open at another page.
pub fn turn_lectern_page(source: &AnvilChunkSource, pos: [i32; 3], page: i32) -> bool {
    source
        .update_block_entity(pos[0], pos[1], pos[2], |entity| {
            let Some(entity) = entity.as_mut() else {
                return (false, false);
            };
            let Some(Tag::Compound(book)) = entity.data.get("Book") else {
                return (false, false);
            };
            let page = page.clamp(0, (lectern_pages(book) - 1).max(0));
            let old = match entity.data.get("Page") {
                Some(Tag::Int(old)) => *old,
                _ => 0,
            };
            if old == page {
                return (false, false);
            }
            entity.data.insert("Page".into(), Tag::Int(page));
            (true, true)
        })
        .unwrap_or(false)
}

/// Vanilla `DecoratedPotBlock.useItemOn`: stores up to one full stack of a single item type in
/// the pot's `item` NBT. Returns `Some(true)` if 1 held item was inserted.
pub fn insert_decorated_pot(
    source: &AnvilChunkSource,
    pos: [i32; 3],
    held: &ItemStack,
) -> Option<bool> {
    if held.is_empty() {
        return Some(false);
    }
    ensure_by_block(source, pos, "minecraft:decorated_pot");
    let mut inserted = false;
    let _ = source.update_block_entity(pos[0], pos[1], pos[2], |be| {
        let Some(be) = be.as_mut() else {
            return (false, ());
        };
        let mut current = match be.data.get("item") {
            Some(Tag::Compound(c)) => ItemStack::from_nbt(c).ok().unwrap_or_else(ItemStack::empty),
            _ => ItemStack::empty(),
        };
        if current.is_empty() {
            current = held.clone();
            current.count = 1;
            inserted = true;
        } else if current.item == held.item
            && current.components == held.components
            && current.count < current.max_stack_size()
        {
            current.count += 1;
            inserted = true;
        }
        if inserted && let Ok(nbt) = current.to_nbt() {
            be.data.insert("item".into(), Tag::Compound(nbt));
            return (true, ());
        }
        (false, ())
    });
    Some(inserted)
}

/// Takes the stack out of a decorated pot that breaks.
pub fn take_pot_item(source: &AnvilChunkSource, pos: [i32; 3]) -> Option<ItemStack> {
    source
        .update_block_entity(pos[0], pos[1], pos[2], |entity| {
            let stored = entity
                .as_mut()
                .and_then(|entity| entity.data.shift_remove("item"));
            match stored {
                Some(Tag::Compound(item)) => (true, ItemStack::from_nbt(&item).ok()),
                _ => (false, None),
            }
        })
        .ok()
        .flatten()
}

/// The comparator strength of a decorated pot.
pub fn pot_signal(source: &AnvilChunkSource, pos: [i32; 3]) -> u8 {
    let fill = pot_fill(source, pos);
    if fill <= 0.0 {
        0
    } else {
        1 + (fill * 14.0).floor().min(14.0) as u8
    }
}

/// `LecternBlockEntity.getRedstoneSignal`: how far the book is opened.
pub fn lectern_signal(source: &AnvilChunkSource, pos: [i32; 3]) -> u8 {
    let Some(entity) = source.block_entity(pos[0], pos[1], pos[2]) else {
        return 0;
    };
    let Some(Tag::Compound(book)) = entity.data.get("Book") else {
        return 0;
    };
    let pages = lectern_pages(book);
    let page = match entity.data.get("Page") {
        Some(Tag::Int(page)) => (*page).clamp(0, (pages - 1).max(0)),
        _ => 0,
    };
    let progress = if pages > 1 {
        page as f32 / (pages as f32 - 1.0)
    } else {
        1.0
    };
    (progress * 14.0).floor() as u8 + 1
}

/// `LecternBlockEntity.getPageCount` of a stored book.
pub fn lectern_pages(book: &Compound) -> i32 {
    let Some(Tag::Compound(components)) = book.get("components") else {
        return 0;
    };
    ["written_book_content", "writable_book_content"]
        .into_iter()
        .find_map(|key| match components.get(&format!("minecraft:{key}")) {
            Some(Tag::Compound(content)) => match content.get("pages") {
                Some(Tag::List(List::Compound(pages))) => i32::try_from(pages.len()).ok(),
                Some(Tag::List(List::String(pages))) => i32::try_from(pages.len()).ok(),
                _ => None,
            },
            _ => None,
        })
        .unwrap_or(0)
}

/// How full a decorated pot is, 0 to 1.
pub fn pot_fill(source: &AnvilChunkSource, pos: [i32; 3]) -> f32 {
    source
        .block_entity(pos[0], pos[1], pos[2])
        .and_then(|entity| match entity.data.get("item") {
            Some(Tag::Compound(item)) => ItemStack::from_nbt(item).ok(),
            _ => None,
        })
        .map_or(0.0, |item| item.count as f32 / item.max_stack_size() as f32)
}

/// Vanilla `CreakingHeartBlock.hasRequiredLogs`: checks aligned `pale_oak_log` (or wood) on both
/// sides of `axis` (`x`/`y`/`z`) and computes `uprooted` / `dormant` / `awake` (at night).
pub fn evaluate_creaking_heart(
    source: &AnvilChunkSource,
    pos: [i32; 3],
    state: u16,
    is_night: bool,
    has_creaking: bool,
) -> Option<(u16, bool)> {
    let (name, _) = ferrite_data::blocks::state(state)?;
    if name != "minecraft:creaking_heart" {
        return None;
    }
    let axis = property(state, "axis").unwrap_or("y");
    let (dx, dy, dz) = match axis {
        "x" => (1, 0, 0),
        "z" => (0, 0, 1),
        _ => (0, 1, 0),
    };
    let is_pale_log = |p: [i32; 3]| {
        source
            .block(p[0], p[1], p[2])
            .and_then(|s| u16::try_from(s).ok())
            .and_then(ferrite_data::blocks::state)
            .is_some_and(|(n, _)| {
                matches!(
                    n,
                    "minecraft:pale_oak_log"
                        | "minecraft:stripped_pale_oak_log"
                        | "minecraft:pale_oak_wood"
                        | "minecraft:stripped_pale_oak_wood"
                )
            })
    };
    let aligned = is_pale_log([pos[0] + dx, pos[1] + dy, pos[2] + dz])
        && is_pale_log([pos[0] - dx, pos[1] - dy, pos[2] - dz]);
    // `updateCreakingState`: a heart with a living creaking stays rooted.
    let target_state = if !aligned && !has_creaking {
        "uprooted"
    } else if is_night {
        "awake"
    } else {
        "dormant"
    };
    let next = with_props(state, &[("creaking_heart_state", target_state)])?;
    if next != state {
        let _ = source.set_block(pos[0], pos[1], pos[2], u32::from(next));
    }
    Some((next, target_state == "awake"))
}

const SIDES: [([i32; 3], &str); 6] = [
    ([0, -1, 0], "down"),
    ([0, 1, 0], "up"),
    ([0, 0, -1], "north"),
    ([0, 0, 1], "south"),
    ([-1, 0, 0], "west"),
    ([1, 0, 0], "east"),
];

fn shuffled_sides(rng: &mut ferrite_entity::Rng) -> [([i32; 3], &'static str); 6] {
    let mut sides = SIDES;
    for i in (1..sides.len()).rev() {
        sides.swap(i, rng.next_int(i as i32 + 1) as usize);
    }
    sides
}

/// `CreakingHeartBlockEntity.spreadResin`: the free side of a pale oak log up to two logs away
/// from the heart, and the resin clump that belongs there.
pub fn spread_resin(
    source: &AnvilChunkSource,
    heart: [i32; 3],
    rng: &mut ferrite_entity::Rng,
) -> Option<([i32; 3], u16)> {
    let state_at = |p: [i32; 3]| {
        source
            .block(p[0], p[1], p[2])
            .and_then(|s| u16::try_from(s).ok())
    };
    let is_log = |p: [i32; 3]| {
        state_at(p)
            .and_then(ferrite_data::blocks::state)
            .is_some_and(|(name, _)| {
                ferrite_data::tags::contains(
                    "block",
                    "pale_oak_logs",
                    name.trim_start_matches("minecraft:"),
                )
            })
    };
    let step = |p: [i32; 3], d: [i32; 3]| [p[0] + d[0], p[1] + d[1], p[2] + d[2]];
    let clump = ferrite_data::blocks::default_state("resin_clump")?;
    let mut queue = std::collections::VecDeque::from([(heart, 0)]);
    let mut seen = vec![heart];
    let mut visited = 0;
    while let Some((at, depth)) = queue.pop_front() {
        visited += 1;
        if visited > 64 {
            break;
        }
        if is_log(at) {
            for (offset, side) in shuffled_sides(rng) {
                let spot = step(at, offset);
                let face = match side {
                    "down" => "up",
                    "up" => "down",
                    "north" => "south",
                    "south" => "north",
                    "west" => "east",
                    _ => "west",
                };
                let Some(state) = state_at(spot) else {
                    continue;
                };
                let name = ferrite_data::blocks::state(state).map(|(name, _)| name);
                let base = match name {
                    Some("minecraft:air" | "minecraft:cave_air" | "minecraft:void_air") => {
                        Some(clump)
                    }
                    Some("minecraft:water") if property(state, "level") == Some("0") => {
                        with_props(clump, &[("waterlogged", "true")])
                    }
                    Some("minecraft:resin_clump") => Some(state),
                    _ => None,
                };
                if let Some(base) = base
                    && property(base, face) != Some("true")
                {
                    return Some((spot, with_props(base, &[(face, "true")])?));
                }
            }
        }
        if depth < 2 {
            for (offset, _) in shuffled_sides(rng) {
                let next = step(at, offset);
                if !seen.contains(&next) && is_log(next) {
                    seen.push(next);
                    queue.push_back((next, depth + 1));
                }
            }
        }
    }
    None
}

/// `SpawnUtil.trySpawnMob` for a creaking: five tries within 16 blocks, on solid ground that is
/// no leaves.
pub fn creaking_spot(
    source: &AnvilChunkSource,
    heart: [i32; 3],
    rng: &mut ferrite_entity::Rng,
) -> Option<[f64; 3]> {
    use ferrite_entity::physics::{BlockGetter, no_collision, shape_top};
    let blocks = super::bed::Blocks(source);
    (0..5).find_map(|_| {
        let x = heart[0] + rng.next_int(33) - 16;
        let z = heart[2] + rng.next_int(33) - 16;
        let y = (heart[1] - 9..heart[1] + 8).rev().find(|&y| {
            let ground = blocks.block_state(x, y, z);
            let above = blocks.block_state(x, y + 1, z);
            above.is_some()
                && shape_top(above).is_none()
                && ground.is_some_and(|state| {
                    ferrite_data::block_props::get(state).full_collision
                        && ferrite_data::blocks::state(state)
                            .is_some_and(|(name, _)| !name.ends_with("_leaves"))
                })
        })?;
        let at = [f64::from(x) + 0.5, f64::from(y) + 1.0, f64::from(z) + 0.5];
        let body = AABB::new(
            at[0] - 0.45,
            at[1],
            at[2] - 0.45,
            at[0] + 0.45,
            at[1] + 2.7,
            at[2] + 0.45,
        );
        no_collision(&blocks, body).then_some(at)
    })
}

/// Vanilla `BellBlockEntity.makeRaidersGlow`: highlights every raider within 48 blocks of the
/// rung bell with `Effect::Glowing` for 60 ticks. Returns the number of illuminated raiders.
pub fn ring_bell_highlight_raiders(store: &mut EntityStore, pos: [i32; 3]) -> usize {
    let cx = f64::from(pos[0]) + 0.5;
    let cy = f64::from(pos[1]) + 0.5;
    let cz = f64::from(pos[2]) + 0.5;
    let area = AABB::new(
        cx - 48.0,
        cy - 48.0,
        cz - 48.0,
        cx + 48.0,
        cy + 48.0,
        cz + 48.0,
    );
    let keys: Vec<EntityKey> = store
        .query_vec(area)
        .into_iter()
        .filter(|&k| mob::state(store, k).is_some_and(|m| !m.is_dead() && m.kind.is_raider()))
        .collect();
    let glow = MobEffectInstance::new(Effect::Glowing.id(), 60, 0);
    for key in &keys {
        mob::add_effect(store, *key, glow);
    }
    keys.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn archaeology_lectern_pot_creaking_heart_and_bell_work() {
        let source = AnvilChunkSource::new_memory();
        while source.get(0, 0, 0).is_none() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        // 1. Brushable suspicious sand (dusted 0->1->2->3->sand + loot).
        let sus = ferrite_data::blocks::default_state("suspicious_sand").unwrap();
        source.set_block(2, 64, 2, u32::from(sus)).unwrap();
        let mut st = sus;
        for step in 1..=3 {
            let (next, loot) = brush_block(&source, [2, 64, 2], st).unwrap();
            assert!(loot.is_none());
            assert_eq!(property(next, "dusted"), Some(step.to_string().as_str()));
            st = next;
        }
        let (final_st, loot) = brush_block(&source, [2, 64, 2], st).unwrap();
        assert_eq!(
            ferrite_data::blocks::state(final_st).map(|(n, _)| n),
            Some("minecraft:sand")
        );
        assert!(loot.is_some_and(|s| !s.is_empty()));

        // 2. A lectern takes a book, turns its pages and gives it back.
        let lectern = ferrite_data::blocks::default_state("lectern").unwrap();
        let at = [4, 64, 4];
        source.set_block(4, 64, 4, u32::from(lectern)).unwrap();
        let page = |text: &str| {
            let mut page = Compound::new();
            page.insert("raw".into(), Tag::String(text.into()));
            page
        };
        let mut content = Compound::new();
        content.insert(
            "pages".into(),
            Tag::List(List::Compound(vec![page("a"), page("b"), page("c")])),
        );
        let mut components = Compound::new();
        components.insert(
            "minecraft:writable_book_content".into(),
            Tag::Compound(content),
        );
        let mut book = Compound::new();
        book.insert("id".into(), Tag::String("minecraft:writable_book".into()));
        book.insert("count".into(), Tag::Int(1));
        book.insert("components".into(), Tag::Compound(components));
        let book = ItemStack::from_nbt(&book).unwrap();
        assert_eq!(
            place_lectern_book(
                &source,
                at,
                lectern,
                &ItemStack::from_name("minecraft:book").unwrap()
            ),
            None
        );
        let placed = place_lectern_book(&source, at, lectern, &book).unwrap();
        assert_eq!(property(placed, "has_book"), Some("true"));
        assert_eq!(place_lectern_book(&source, at, placed, &book), None);
        assert_eq!(lectern_signal(&source, at), 1);
        assert!(!turn_lectern_page(&source, at, -1));
        assert!(turn_lectern_page(&source, at, 1));
        assert_eq!(lectern_signal(&source, at), 8);
        assert!(turn_lectern_page(&source, at, 9));
        assert_eq!(lectern_book(&source, at), Some((book.clone(), 2)));
        assert_eq!(lectern_signal(&source, at), 15);
        assert_eq!(take_lectern_book(&source, at), Some(book.clone()));
        assert_eq!(lectern_book(&source, at), None);

        // Breaking the lectern spills the book.
        assert!(place_lectern_book(&source, at, lectern, &book).is_some());
        assert_eq!(
            super::super::block_container::take_all_contents(&source, at, u32::from(placed)),
            vec![book]
        );

        // 3. Decorated pot stores matching stack.
        let pot = ferrite_data::blocks::default_state("decorated_pot").unwrap();
        source.set_block(6, 64, 6, u32::from(pot)).unwrap();
        let emerald = ItemStack::from_name("minecraft:emerald").unwrap();
        assert_eq!(
            insert_decorated_pot(&source, [6, 64, 6], &emerald),
            Some(true)
        );
        assert_eq!(
            insert_decorated_pot(&source, [6, 64, 6], &emerald),
            Some(true)
        );

        // 4. Creaking heart wakes at night when sandwiched between pale oak logs.
        let log = ferrite_data::blocks::default_state("pale_oak_log").unwrap();
        let heart = ferrite_data::blocks::default_state("creaking_heart").unwrap();
        source.set_block(8, 63, 8, u32::from(log)).unwrap();
        source.set_block(8, 64, 8, u32::from(heart)).unwrap();
        source.set_block(8, 65, 8, u32::from(log)).unwrap();
        let (day_st, awake_day) =
            evaluate_creaking_heart(&source, [8, 64, 8], heart, false, false).unwrap();
        assert!(!awake_day);
        assert_eq!(property(day_st, "creaking_heart_state"), Some("dormant"));
        let (night_st, awake_night) =
            evaluate_creaking_heart(&source, [8, 64, 8], day_st, true, false).unwrap();
        assert!(awake_night);
        assert_eq!(property(night_st, "creaking_heart_state"), Some("awake"));

        // 5. Bell highlights nearby raiders with Glowing.
        let mut store = EntityStore::default();
        let mut rng = ferrite_entity::Rng::new(1);
        let pillager = store.insert(mob::new_mob(
            mob::MobKind::Pillager,
            ferrite_math::Vec3::new(10.0, 64.0, 10.0),
            &mut rng,
        ));
        assert_eq!(ring_bell_highlight_raiders(&mut store, [8, 64, 8]), 1);
        assert!(
            store
                .data(pillager)
                .unwrap()
                .effects
                .get(Effect::Glowing)
                .is_some()
        );
    }
}
