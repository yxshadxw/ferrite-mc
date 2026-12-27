//! The furnaces and brewing stands a region ticks.
//!
//! Vanilla's `AbstractFurnaceBlockEntity.serverTick` and `BrewingStandBlockEntity.serverTick` run
//! whether or not anybody looks at the block. The rules live in the menu of `ferrite-inventory`,
//! so each block keeps one here and ticks it; the block entity is written when an item changes
//! and otherwise once a second, not on every timer step.

use ferrite_inventory::{BrewingState, FurnaceState, Menu};
use ferrite_item::ItemStack;

use super::anvil::AnvilChunkSource;
use super::fx::FxMap;
use super::{brewing, container, furnace};

/// Ticks between two writes of a block whose timers alone changed.
const SAVE_EVERY: u32 = 20;
/// `LevelEvent.SOUND_BREWING_STAND_BREW`.
pub const BREWED_EVENT: i32 = 1035;

/// The timers of one block, as its block entity stores them.
#[derive(Clone, Debug, PartialEq)]
pub enum Timers {
    Furnace(FurnaceState),
    Brewing(BrewingState),
}

struct Cooker {
    block: &'static str,
    menu: Menu,
    /// The timers last read from or written to the block entity: while it still holds them,
    /// nobody else changed them and the ones in `menu` count.
    saved: Timers,
    /// The chunk's write epoch when the block entity was last in step.
    epoch: u64,
    unsaved: u32,
    /// The last tick changed nothing, so the next one cannot either.
    idle: bool,
}

/// What a tick asks the region to do.
#[derive(Debug, Default, PartialEq)]
pub struct Outcome {
    /// Block states that follow the contents (`lit`, `has_bottle_*`).
    pub states: Vec<([i32; 3], u16)>,
    /// Brewing stands that finished a brew.
    pub brewed: Vec<[i32; 3]>,
}

#[derive(Default)]
pub struct Cookers {
    live: FxMap<[i32; 3], Cooker>,
}

fn block_at(source: &AnvilChunkSource, [x, y, z]: [i32; 3]) -> Option<(u16, &'static str)> {
    let state = u16::try_from(source.block(x, y, z)?).ok()?;
    ferrite_data::blocks::state(state).map(|(name, _)| (state, name))
}

fn read(
    source: &AnvilChunkSource,
    pos: [i32; 3],
    block: &'static str,
) -> Option<(Vec<ItemStack>, Timers)> {
    if furnace::kind(block).is_some() {
        let data = furnace::load(source, pos);
        return Some((data.items, Timers::Furnace(data.state)));
    }
    (block == brewing::BLOCK).then(|| {
        let data = brewing::load(source, pos);
        (data.items, Timers::Brewing(data.state))
    })
}

impl Cooker {
    fn new(block: &'static str, items: &[ItemStack], timers: Timers) -> Option<Self> {
        let menu = match furnace::kind(block) {
            Some(kind) => Menu::furnace(0, kind),
            None => Menu::brewing_stand(0),
        };
        let mut cooker = Self {
            block,
            menu,
            saved: timers.clone(),
            epoch: 0,
            unsaved: 0,
            idle: false,
        };
        cooker.menu.set_station_items(items);
        cooker.set_timers(timers);
        Some(cooker)
    }

    fn set_timers(&mut self, timers: Timers) {
        match timers {
            Timers::Furnace(state) => self.menu.set_furnace_state(state),
            Timers::Brewing(state) => self.menu.set_brewing_state(state),
        }
    }

    fn timers(&self) -> Timers {
        match self.menu.furnace_state() {
            Some(state) => Timers::Furnace(state.clone()),
            None => Timers::Brewing(self.menu.brewing_state().cloned().unwrap_or_default()),
        }
    }

    fn save(&mut self, source: &AnvilChunkSource, pos: [i32; 3]) {
        let items = self.menu.station_items();
        let timers = self.timers();
        match (&timers, furnace::kind(self.block)) {
            (Timers::Furnace(state), Some(kind)) => {
                let state = state.clone();
                furnace::store(source, pos, kind, &furnace::FurnaceData { items, state });
            }
            (Timers::Brewing(state), _) => {
                let state = state.clone();
                brewing::store(source, pos, &brewing::BrewingData { items, state });
            }
            _ => {}
        }
        self.saved = timers;
        self.unsaved = 0;
        self.epoch = source.mutation_epoch(pos[0].div_euclid(16), pos[2].div_euclid(16));
    }

    /// The state the block should show for its contents.
    fn block_state(&self, state: u16) -> u16 {
        let flag = |on: bool| if on { "true" } else { "false" };
        let next = match self.menu.furnace_state() {
            Some(furnace) => super::blocks::with_props(state, &[("lit", flag(furnace.lit()))]),
            None => {
                let items = self.menu.container();
                super::blocks::with_props(
                    state,
                    &[
                        ("has_bottle_0", flag(!items[0].is_empty())),
                        ("has_bottle_1", flag(!items[1].is_empty())),
                        ("has_bottle_2", flag(!items[2].is_empty())),
                    ],
                )
            }
        };
        next.unwrap_or(state)
    }
}

impl Cookers {
    /// Ticks the furnaces and brewing stands at `positions` once.
    pub fn tick(&mut self, source: &AnvilChunkSource, positions: &[[i32; 3]]) -> Outcome {
        let mut outcome = Outcome::default();
        if self.live.len() > positions.len() {
            self.forget_except(source, positions);
        }
        for &pos in positions {
            let epoch = source.mutation_epoch(pos[0].div_euclid(16), pos[2].div_euclid(16));
            if self
                .live
                .get(&pos)
                .is_some_and(|cooker| cooker.idle && cooker.epoch == epoch)
            {
                continue;
            }
            let Some((state, block)) = block_at(source, pos) else {
                continue;
            };
            if !self
                .live
                .get(&pos)
                .is_some_and(|cooker| cooker.epoch == epoch && cooker.block == block)
            {
                let Some((items, timers)) = read(source, pos, block) else {
                    self.live.remove(&pos);
                    continue;
                };
                match self.live.get_mut(&pos) {
                    // A hopper or a player changed the items; the timers run on.
                    Some(cooker) if cooker.block == block && cooker.saved == timers => {
                        cooker.menu.set_station_items(&items);
                    }
                    _ => {
                        let Some(cooker) = Cooker::new(block, &items, timers) else {
                            continue;
                        };
                        self.live.insert(pos, cooker);
                    }
                }
            }
            let Some(cooker) = self.live.get_mut(&pos) else {
                continue;
            };
            cooker.epoch = epoch;
            let (items, timers) = (cooker.menu.station_items(), cooker.timers());
            cooker.menu.tick(container::crafter());
            let moved = items != cooker.menu.station_items();
            cooker.idle = !moved && timers == cooker.timers();
            if !cooker.idle {
                cooker.unsaved += 1;
            }
            if let (Timers::Brewing(before), Timers::Brewing(after)) = (&timers, cooker.timers())
                && before.brew_time == 1
                && after.brew_time == 0
                && moved
            {
                outcome.brewed.push(pos);
            }
            if moved || cooker.unsaved >= SAVE_EVERY || (cooker.idle && cooker.unsaved > 0) {
                cooker.save(source, pos);
            }
            let next = cooker.block_state(state);
            if next != state {
                outcome.states.push((pos, next));
            }
        }
        outcome
    }

    /// The items and timers of a block right now, for the menus that show it.
    pub fn view(&self, pos: [i32; 3]) -> Option<(Vec<ItemStack>, Timers)> {
        let cooker = self.live.get(&pos)?;
        Some((cooker.menu.station_items(), cooker.timers()))
    }

    /// Drops blocks that no longer tick, writing timers that were not saved yet.
    fn forget_except(&mut self, source: &AnvilChunkSource, positions: &[[i32; 3]]) {
        let keep: std::collections::HashSet<_> = positions.iter().copied().collect();
        self.live.retain(|pos, cooker| {
            if keep.contains(pos) {
                return true;
            }
            if cooker.unsaved > 0
                && block_at(source, *pos).is_some_and(|(_, block)| block == cooker.block)
                && source.block_entity(pos[0], pos[1], pos[2]).is_some()
                && read(source, *pos, cooker.block)
                    .is_some_and(|(_, stored)| stored == cooker.saved)
            {
                cooker.save(source, *pos);
            }
            false
        });
    }

    /// Moves the blocks of a split region along with the half that owns them.
    pub fn split(&mut self, keep: impl Fn(i32, i32) -> bool) -> Self {
        let moving: Vec<_> = self
            .live
            .keys()
            .copied()
            .filter(|pos| keep(pos[0], pos[2]))
            .collect();
        let mut out = Self::default();
        for pos in moving {
            if let Some(cooker) = self.live.remove(&pos) {
                out.live.insert(pos, cooker);
            }
        }
        out
    }

    pub fn merge(&mut self, other: Self) {
        self.live.extend(other.live);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrite_inventory::FurnaceKind;

    async fn loaded() -> std::sync::Arc<AnvilChunkSource> {
        let source = AnvilChunkSource::new_memory();
        while source.get(0, 0, 0).is_none() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        source
    }

    fn stack(name: &str, count: i32) -> ItemStack {
        ItemStack::from_name(name).unwrap().copy_with_count(count)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_furnace_smelts_while_nobody_looks() {
        let source = loaded().await;
        let pos = [3, 70, 3];
        let block = u32::from(ferrite_data::blocks::default_state("furnace").unwrap());
        source.set_block(3, 70, 3, block).unwrap();
        let data = furnace::FurnaceData {
            items: vec![stack("raw_iron", 2), stack("coal", 1), ItemStack::empty()],
            state: FurnaceState::default(),
        };
        furnace::store(&source, pos, FurnaceKind::Furnace, &data);
        let mut cookers = Cookers::default();
        let first = cookers.tick(&source, &[pos]);
        let (_, props) = ferrite_data::blocks::state(first.states[0].1).unwrap();
        assert!(props.contains(&("lit", "true")), "a burning furnace glows");
        for _ in 1..400 {
            cookers.tick(&source, &[pos]);
        }
        let done = furnace::load(&source, pos);
        assert!(done.items[0].is_empty());
        assert_eq!(done.items[2], stack("iron_ingot", 2));
        assert!((done.state.pending_experience - 1.4).abs() < 1e-3);
        assert_eq!(cookers.view(pos).unwrap().0, done.items);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn items_added_by_a_hopper_keep_the_running_timers() {
        let source = loaded().await;
        let pos = [5, 70, 5];
        let block = u32::from(ferrite_data::blocks::default_state("furnace").unwrap());
        source.set_block(5, 70, 5, block).unwrap();
        let data = furnace::FurnaceData {
            items: vec![stack("raw_iron", 1), stack("coal", 1), ItemStack::empty()],
            state: FurnaceState::default(),
        };
        furnace::store(&source, pos, FurnaceKind::Furnace, &data);
        let mut cookers = Cookers::default();
        for _ in 0..30 {
            cookers.tick(&source, &[pos]);
        }
        let mut items = furnace::load(&source, pos).items;
        items[0].count += 1;
        super::super::block_container::store_slots(&source, pos, "minecraft:furnace", &items);
        cookers.tick(&source, &[pos]);
        let (items, timers) = cookers.view(pos).unwrap();
        assert_eq!(items[0].count, 2);
        let Timers::Furnace(state) = timers else {
            panic!("a furnace")
        };
        assert_eq!(state.cook, 31);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_brewing_stand_brews_and_shows_its_bottles() {
        let source = loaded().await;
        let pos = [7, 70, 7];
        let block = u32::from(ferrite_data::blocks::default_state("brewing_stand").unwrap());
        source.set_block(7, 70, 7, block).unwrap();
        let mut water = stack("potion", 1);
        water.components.insert(
            ferrite_item::component_ids::POTION_CONTENTS,
            ferrite_item::Component::PotionContents(ferrite_item::PotionContents {
                potion: Some("minecraft:water".into()),
                ..Default::default()
            }),
        );
        let mut items = vec![ItemStack::empty(); 5];
        items[0] = water;
        items[3] = stack("nether_wart", 1);
        items[4] = stack("blaze_powder", 1);
        brewing::store(
            &source,
            pos,
            &brewing::BrewingData {
                items,
                state: BrewingState::default(),
            },
        );
        let mut cookers = Cookers::default();
        let first = cookers.tick(&source, &[pos]);
        let (_, props) = ferrite_data::blocks::state(first.states[0].1).unwrap();
        assert!(props.contains(&("has_bottle_0", "true")));
        let mut brewed = 0;
        for _ in 0..400 {
            brewed += cookers.tick(&source, &[pos]).brewed.len();
        }
        assert_eq!(brewed, 1);
        let done = brewing::load(&source, pos);
        assert!(done.items[3].is_empty());
        assert_eq!(done.state.fuel, 19);
    }
}
