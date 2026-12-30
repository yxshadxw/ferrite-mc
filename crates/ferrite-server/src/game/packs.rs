//! What data packs change while the server runs: loot tables, recipes, advancements and tags.
//!
//! One [`Generation`] holds everything read from one set of packs. `/reload` builds the next one
//! off to the side with [`prepare`], and [`install`] swaps it in at once; region threads read the
//! current one without a lock and never see half of a reload. Without packs that change any of
//! it, the generation reads the vanilla files when they are first needed.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock, PoisonError};

use arc_swap::ArcSwap;
use ferrite_datapack::{Entry, Folder, Pack, Resources, Source};
use ferrite_loot::LootTables;

use super::advancement_packets::Entry as Advancement;
use super::commands_progress::Known;
use super::crafting::RecipeCrafter;
use super::plugin_recipes::{Changed, Overlay};
use super::recipe_packets::Shown;
use super::recipe_unlock::Rules;

/// Everything one set of data packs defines. Each part is worked out once.
pub struct Generation {
    /// Tells generations apart; clients are sent everything again when it changes.
    pub number: u64,
    loot: OnceLock<Option<Arc<LootTables>>>,
    recipes: OnceLock<Option<Arc<RecipeCrafter>>>,
    rules: OnceLock<Arc<Rules>>,
    advancements: OnceLock<Arc<BTreeMap<String, Advancement>>>,
    known: OnceLock<Arc<Known>>,
    shown: OnceLock<Arc<Shown>>,
    /// The merged tags, when a pack changes one.
    tags: Option<Arc<ferrite_data::tags::Live>>,
    /// The same tags as clients are sent them.
    sent_tags: Option<BTreeMap<String, ferrite_datapack::Tags>>,
    /// What the recipes are read from again when plugins change some.
    recipe_files: OnceLock<Arc<RecipeFiles>>,
}

/// The files that make up the recipes.
struct RecipeFiles {
    recipes: Vec<Entry>,
    item_tags: Vec<Entry>,
    numbers: Vec<Entry>,
    /// The recipes that are not the game's own.
    changed: Vec<String>,
}

impl RecipeFiles {
    fn of(source: &dyn Source, changed: Vec<String>) -> Self {
        Self {
            recipes: source.entries("recipe"),
            item_tags: source.entries("tags/item"),
            numbers: source.entries("context_int_provider"),
            changed,
        }
    }
}

impl Source for RecipeFiles {
    fn entries(&self, kind: &str) -> Vec<Entry> {
        match kind {
            "recipe" => self.recipes.clone(),
            "tags/item" => self.item_tags.clone(),
            "context_int_provider" => self.numbers.clone(),
            _ => Vec::new(),
        }
    }
}

static CURRENT: LazyLock<ArcSwap<Generation>> =
    LazyLock::new(|| ArcSwap::from_pointee(Generation::vanilla()));

/// The first player starts both readers at once. Smelting loot and crafting
/// use the same files. Release the shared JSON as soon as both readers finish.
struct JoinFiles {
    folder: Folder,
    recipes: OnceLock<Resources>,
    items: OnceLock<Resources>,
}

impl JoinFiles {
    fn new(folder: Folder) -> Self {
        Self {
            folder,
            recipes: OnceLock::new(),
            items: OnceLock::new(),
        }
    }
}

impl Source for JoinFiles {
    fn entries(&self, kind: &str) -> Vec<Entry> {
        let slot = match kind {
            "recipe" => &self.recipes,
            "tags/item" => &self.items,
            _ => return self.folder.entries(kind),
        };
        let files = slot.get_or_init(|| Resources::load::<Pack>(&self.folder.0, &[], &[kind]));
        for failure in files.failures() {
            tracing::warn!(%failure, "cannot read a data file");
        }
        files.entries(kind)
    }
}

pub(super) fn preload() {
    let files = Arc::new(JoinFiles::new(vanilla_data()));
    let loot_files = Arc::clone(&files);
    std::thread::spawn(move || {
        current().loot.get_or_init(|| read_loot(&*loot_files).0);
    });
    let _ = std::thread::Builder::new()
        .name("ferrite-crafting-recipes".into())
        .spawn(move || {
            current()
                .recipes
                .get_or_init(|| super::crafting::load(&*files).0);
        });
}

#[test]
fn join_files_share_only_the_current_readers_inputs() {
    let dir = tempfile::tempdir().unwrap();
    let folder = Folder(dir.path().to_owned());
    let shared = JoinFiles::new(folder.clone());
    for (kind, contents) in [("recipe", "{}"), ("tags/item", r#"{"values":[]}"#)] {
        let path = dir.path().join("test").join(kind);
        std::fs::create_dir_all(&path).unwrap();
        for name in ["z", "a"] {
            std::fs::write(path.join(format!("{name}.json")), contents).unwrap();
        }
        std::fs::write(path.join("bad.json"), "{").unwrap();
        let first = shared.entries(kind);
        assert_eq!(first, folder.entries(kind));
        assert_eq!(first.len(), 2);
        assert!(Arc::ptr_eq(&first[0].1, &shared.entries(kind)[0].1));
        std::fs::remove_file(path.join("a.json")).unwrap();
        assert_eq!(JoinFiles::new(folder.clone()).entries(kind).len(), 1);
    }
}

/// The generation in use.
pub fn current() -> Arc<Generation> {
    CURRENT.load_full()
}

/// Held while the generation in use is replaced.
static INSTALL: Mutex<()> = Mutex::new(());

/// Makes `next` the generation in use, with the recipes of plugins.
pub fn install(next: Generation) {
    let _turn = INSTALL.lock().unwrap_or_else(PoisonError::into_inner);
    let next = match Overlay::current() {
        Some(overlay) => next.with_plugins(&overlay),
        None => next,
    };
    ferrite_data::tags::set_live(next.tags.clone());
    ferrite_net::registry::set_tags(next.sent_tags.as_ref());
    CURRENT.store(Arc::new(next));
}

/// Works out the recipes again after plugins changed some.
pub fn refresh() {
    let _turn = INSTALL.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(overlay) = Overlay::current() {
        CURRENT.store(Arc::new(current().with_plugins(&overlay)));
    }
}

/// Waits for a change that is being worked out.
pub fn settle() {
    drop(INSTALL.lock());
}

fn next_number() -> u64 {
    static NUMBER: AtomicU64 = AtomicU64::new(0);
    NUMBER.fetch_add(1, Ordering::Relaxed)
}

pub fn vanilla_data() -> Folder {
    Folder(
        ferrite_protocol::original_generated_dir(Some(Path::new(env!("CARGO_MANIFEST_DIR"))))
            .join("data"),
    )
}

impl Generation {
    /// The game's own data, read when it is needed.
    fn vanilla() -> Self {
        Self {
            number: next_number(),
            loot: OnceLock::new(),
            recipes: OnceLock::new(),
            rules: OnceLock::new(),
            advancements: OnceLock::new(),
            known: OnceLock::new(),
            shown: OnceLock::new(),
            tags: None,
            sent_tags: None,
            recipe_files: OnceLock::new(),
        }
    }

    fn files(&self) -> &Arc<RecipeFiles> {
        (self.recipe_files).get_or_init(|| Arc::new(RecipeFiles::of(&vanilla_data(), Vec::new())))
    }

    /// The recipes of the data packs, without those of plugins.
    pub fn recipe_files(&self) -> &[Entry] {
        &self.files().recipes
    }

    /// The same data packs with what plugins changed.
    fn with_plugins(&self, overlay: &Overlay) -> Self {
        let files = self.files();
        let source = Changed {
            recipes: overlay.apply(&files.recipes),
            rest: &**files,
        };
        let (recipes, failures) = super::crafting::load(&source);
        for failure in failures {
            tracing::warn!(%failure, "a recipe cannot be used");
        }
        let changed = (source.recipes.iter())
            .filter(|(id, _)| overlay.added.contains_key(id) || files.changed.contains(id))
            .map(|(id, file)| (id.as_str(), Arc::clone(file)))
            .collect();
        let shown = recipes
            .as_ref()
            .map(|recipes| Arc::new(Shown::with_packs(recipes, &changed)));
        Self {
            number: next_number(),
            loot: self.loot.clone(),
            recipes: recipes.into(),
            rules: self.rules.clone(),
            advancements: self.advancements.clone(),
            known: Arc::new(self.known().with_recipes(&source)).into(),
            shown: shown.map_or_else(OnceLock::new, OnceLock::from),
            tags: self.tags.clone(),
            sent_tags: self.sent_tags.clone(),
            recipe_files: Arc::clone(files).into(),
        }
    }

    pub fn loot(&self) -> Option<Arc<LootTables>> {
        self.loot
            .get_or_init(|| read_loot(&vanilla_data()).0)
            .clone()
    }

    pub(super) fn recipes(&self) -> Option<Arc<RecipeCrafter>> {
        self.recipes
            .get_or_init(|| super::crafting::load(&vanilla_data()).0)
            .clone()
    }

    /// What earns each advancement and what it gives.
    pub fn rules(&self) -> Arc<Rules> {
        let rules = self
            .rules
            .get_or_init(|| Arc::new(Rules::read(&vanilla_data())));
        Arc::clone(rules)
    }

    /// Whether [`Generation::rules`] can answer without reading files.
    pub fn has_rules(&self) -> bool {
        self.rules.get().is_some()
    }

    /// The advancements clients are told of.
    pub fn advancements(&self) -> Arc<BTreeMap<String, Advancement>> {
        let all = self
            .advancements
            .get_or_init(|| Arc::clone(super::advancement_packets::vanilla()));
        Arc::clone(all)
    }

    /// What `/advancement` and `/recipe` can name.
    pub fn known(&self) -> Arc<Known> {
        let known = self
            .known
            .get_or_init(|| Arc::new(Known::read(&vanilla_data())));
        Arc::clone(known)
    }

    /// The recipe book clients are sent.
    pub fn shown(&self) -> Arc<Shown> {
        let shown = self
            .shown
            .get_or_init(|| Arc::new(Shown::vanilla(self.recipes().as_deref())));
        Arc::clone(shown)
    }
}

/// The loot tables of `source`, and what is wrong with those that cannot be used.
fn read_loot(source: &dyn Source) -> (Option<Arc<LootTables>>, Vec<String>) {
    let (tables, failures) = LootTables::from_source(source);
    if tables.is_empty() {
        tracing::warn!("no loot tables found; blocks and mobs drop nothing");
        return (None, Vec::new());
    }
    let failures = (failures.into_iter())
        .map(|(id, error)| format!("loot table {id}: {error}"))
        .collect();
    (Some(Arc::new(tables)), failures)
}

/// The registries whose tags are read.
fn tag_registries() -> impl Iterator<Item = &'static str> {
    ferrite_data::tags::registries()
        .iter()
        .map(|name| name.strip_prefix("minecraft:").unwrap_or(name))
}

/// Reads what `packs` (lowest priority first) make of the vanilla data, or says what is wrong
/// with every file that cannot be used.
pub fn prepare(packs: &[Arc<Pack>]) -> Result<Generation, Vec<String>> {
    match read(&vanilla_data().0, packs) {
        (next, failures) if failures.is_empty() => Ok(next),
        (_, failures) => Err(failures),
    }
}

/// [`prepare`] without the files that cannot be used, which are logged.
pub fn prepare_usable(packs: &[Arc<Pack>]) -> Generation {
    let (next, failures) = read(&vanilla_data().0, packs);
    for failure in failures {
        tracing::error!(%failure, "a data pack file cannot be used");
    }
    next
}

fn read(vanilla: &Path, packs: &[Arc<Pack>]) -> (Generation, Vec<String>) {
    let next = Generation::vanilla();
    if packs.is_empty() && !ferrite_data::registries::is_changed() {
        return (next, Vec::new());
    }
    let mut kinds = LootTables::kinds();
    kinds.push("advancement".to_owned());
    kinds.push("context_int_provider".to_owned());
    kinds.extend(tag_registries().map(|registry| format!("tags/{registry}")));
    kinds.sort();
    kinds.dedup();
    let kinds: Vec<&str> = kinds.iter().map(String::as_str).collect();
    let resources = Resources::load(vanilla, packs, &kinds);
    let mut failures: Vec<String> = (resources.failures().iter())
        .map(ToString::to_string)
        .collect();
    if !resources.changes(&kinds) && !ferrite_data::registries::is_changed() {
        return (next, failures);
    }

    let (tags, bad) = read_tags(&resources);
    failures.extend(bad);
    let tag_kinds: Vec<&str> = (kinds.iter().copied())
        .filter(|kind| kind.starts_with("tags/"))
        .collect();
    let registries_changed = ferrite_data::registries::is_changed();
    let tags_changed = registries_changed || resources.changes(&tag_kinds);
    // Readers further on take tags that are worked out, so a tag that did not load is empty
    // everywhere alike.
    let source = Resolved {
        resources: &resources,
        tags: &tags,
    };

    let (loot, bad) = read_loot(&source);
    failures.extend(bad);
    if let Some(loot) = &loot {
        for id in resources.changed("loot_table") {
            for unknown in loot.unsupported_in(id) {
                failures.push(format!("loot table {id}: unknown {unknown}"));
            }
        }
    }
    let (recipes, bad) = super::crafting::load(&source);
    failures.extend(bad);

    let changed = |kind: &str| -> BTreeMap<&str, Arc<serde_json::Value>> {
        (resources.changed(kind))
            .filter_map(|id| Some((id, Arc::clone(resources.get(kind, id)?))))
            .collect()
    };
    let mut changed_advancements = std::collections::BTreeSet::new();
    for (id, file) in changed("advancement") {
        if let Err(reason) = super::recipe_unlock::check(&file) {
            failures.push(format!("advancement {id}: {reason}"));
        }
        changed_advancements.insert(id);
    }
    let (advancements, bad) = super::advancement_wire::build(
        &resources.entries("advancement"),
        super::advancement_packets::vanilla(),
        &changed_advancements,
    );
    failures.extend(bad);
    let shown = recipes
        .as_ref()
        .map(|recipes| Arc::new(Shown::with_packs(recipes, &changed("recipe"))));

    let mut live = ferrite_data::tags::Live::default();
    for (registry, tags) in &tags {
        for (name, members) in tags {
            let members = Arc::new(members.iter().cloned().collect());
            live.insert(registry, name, members);
        }
    }
    let next = Generation {
        number: next.number,
        loot: loot.into(),
        recipes: recipes.into(),
        rules: Arc::new(Rules::read(&source)).into(),
        advancements: Arc::new(advancements).into(),
        known: Arc::new(Known::read(&source)).into(),
        shown: shown.map_or_else(OnceLock::new, OnceLock::from),
        tags: tags_changed.then(|| Arc::new(live)),
        sent_tags: tags_changed.then(|| {
            (tags.iter())
                .map(|(registry, tags)| ((*registry).to_owned(), tags.clone()))
                .collect()
        }),
        recipe_files: Arc::new(RecipeFiles::of(
            &source,
            resources.changed("recipe").map(str::to_owned).collect(),
        ))
        .into(),
    };
    (next, failures)
}

type RegistryTags = BTreeMap<&'static str, ferrite_datapack::Tags>;

/// Works out every tag. An entry must be in its registry, or in one that packs define.
fn read_tags(resources: &Resources) -> (RegistryTags, Vec<String>) {
    let mut failures = Vec::new();
    let mut all = RegistryTags::new();
    for registry in tag_registries() {
        let exists = |id: &str| match ferrite_data::registries::entries(registry) {
            Some(_) => ferrite_data::registries::id(registry, id).is_some(),
            None => ferrite_data::registries::data_entries(registry)
                .is_none_or(|entries| entries.contains(&id)),
        };
        let files = resources.entries(&format!("tags/{registry}"));
        let (tags, bad) = ferrite_datapack::resolve_tags(&files, &exists);
        failures.extend(
            bad.into_iter()
                .map(|(name, reason)| format!("{registry} tag {name}: {reason}")),
        );
        all.insert(registry, tags);
    }
    (all, failures)
}

/// Merged files whose tags are worked out already.
struct Resolved<'a> {
    resources: &'a Resources,
    tags: &'a RegistryTags,
}

impl Source for Resolved<'_> {
    fn entries(&self, kind: &str) -> Vec<Entry> {
        match kind
            .strip_prefix("tags/")
            .and_then(|registry| self.tags.get(registry))
        {
            Some(tags) => (tags.iter())
                .map(|(name, members)| {
                    let value = serde_json::json!({ "values": members });
                    (name.clone(), Arc::new(value))
                })
                .collect(),
            None => self.resources.entries(kind),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrite_inventory::Crafter;
    use ferrite_item::ItemStack;
    use ferrite_loot::LootContext;

    struct Zero;

    impl ferrite_loot::Rng for Zero {
        fn next_int(&mut self, _bound: i32) -> i32 {
            0
        }

        fn next_float(&mut self) -> f32 {
            0.0
        }
    }

    /// A pack of these files, each a path below `data` and its text.
    fn pack(files: &[(&str, &str)]) -> (tempfile::TempDir, Arc<Pack>) {
        let root = tempfile::tempdir().unwrap();
        for (file, text) in files {
            let path = root.path().join("data").join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let pack = Arc::new(Pack::open(root.path()).unwrap());
        (root, pack)
    }

    fn has_vanilla() -> bool {
        vanilla_data().0.join("minecraft/recipe").is_dir()
    }

    fn drops(generation: &Generation, table: &str) -> Vec<(String, i32)> {
        let table = generation.loot().unwrap().shared(table).expect("the table");
        table.roll(&LootContext::default(), &mut Zero)
    }

    #[test]
    fn packs_add_and_override_loot_recipes_and_tags() {
        if !has_vanilla() {
            return;
        }
        let (_low, low) = pack(&[
            (
                "minecraft/loot_table/blocks/dirt.json",
                r##"{"type":"minecraft:block","pools":[{"rolls":2,"entries":[{"type":"minecraft:tag","items":"#test:gems","expand":true}]}]}"##,
            ),
            (
                "test/loot_table/own.json",
                r#"{"type":"minecraft:chest","pools":[{"rolls":1,"entries":[{"type":"minecraft:item","name":"minecraft:stick"}]}]}"#,
            ),
            ("test/tags/item/gems.json", r#"{"values":["emerald"]}"#),
            ("minecraft/tags/block/logs.json", r#"{"values":["stone"]}"#),
            (
                "minecraft/recipe/stick.json",
                r##"{"type":"minecraft:crafting_shapeless","ingredients":["#test:gems"],"result":{"id":"minecraft:stick","count":9}}"##,
            ),
            (
                "test/recipe/named.json",
                r#"{"type":"minecraft:smelting","ingredient":"minecraft:apple","experience":0.5,"cookingtime":20,"result":{"id":"minecraft:diamond","components":{"minecraft:max_stack_size":7}}}"#,
            ),
        ]);
        let (_high, high) = pack(&[(
            "test/loot_table/own.json",
            r#"{"type":"minecraft:chest","pools":[{"rolls":1,"entries":[{"type":"minecraft:item","name":"minecraft:apple"}]}]}"#,
        )]);
        let next = prepare(&[low, high]).unwrap();
        assert_eq!(
            drops(&next, "minecraft:blocks/dirt"),
            [
                ("minecraft:emerald".to_owned(), 1),
                ("minecraft:emerald".to_owned(), 1)
            ]
        );
        assert_eq!(
            drops(&next, "test:own"),
            [("minecraft:apple".to_owned(), 1)]
        );
        assert_eq!(
            drops(&next, "minecraft:blocks/oak_planks"),
            [("minecraft:oak_planks".to_owned(), 1)],
            "tables no pack names are still there"
        );

        let recipes = next.recipes().unwrap();
        let grid = |item: &str| [ItemStack::from_name(item).unwrap()];
        let sticks = recipes.craft(&grid("minecraft:emerald"), 1);
        assert_eq!((sticks.name(), sticks.count), (Some("minecraft:stick"), 9));
        let planks = recipes.craft(&grid("minecraft:oak_log"), 1);
        assert_eq!(planks.name(), Some("minecraft:oak_planks"));
        let cooked = recipes
            .cook(
                ferrite_inventory::FurnaceKind::Furnace,
                &grid("minecraft:apple")[0],
            )
            .unwrap();
        assert_eq!(cooked.result.name(), Some("minecraft:diamond"));
        assert_eq!(cooked.result.max_stack_size(), 7);

        let tags = next.tags.as_ref().unwrap();
        let logs = tags.members("minecraft:block", "minecraft:logs").unwrap();
        assert!(logs.contains("minecraft:stone") && logs.contains("minecraft:oak_log"));
        let gems = tags.members("item", "test:gems").unwrap();
        assert_eq!(gems.len(), 1);
    }

    #[test]
    fn packs_change_brewing_and_fuel() {
        if !has_vanilla() {
            return;
        }
        let (_root, pack) = pack(&[
            (
                "test/recipe/tea.json",
                r##"{"type":"minecraft:brewing","input":{"item":"minecraft:potion","potion_contents":{"potions":["minecraft:water","minecraft:mundane"]}},
                    "reagent":{"item":"#test:herbs"},"output":{"id":"minecraft:honey_bottle","components":{"minecraft:max_stack_size":3}}}"##,
            ),
            (
                "test/tags/item/herbs.json",
                r#"{"values":["fern","dandelion"]}"#,
            ),
            (
                "minecraft/context_int_provider/cooking/time_coal.json",
                r#"{"type":"minecraft:sub","left":900,"right":"minecraft:cooking/fast_burn_time_reduction_factor"}"#,
            ),
        ]);
        let next = prepare(&[pack]).unwrap().recipes().unwrap();
        let item = |name: &str| ItemStack::from_name(name).unwrap();
        let potion = |name: &str| {
            let mut bottle = item("minecraft:potion");
            bottle.components.insert(
                ferrite_item::component_ids::POTION_CONTENTS,
                ferrite_item::Component::PotionContents(ferrite_item::PotionContents {
                    potion: Some(name.to_owned()),
                    ..Default::default()
                }),
            );
            bottle
        };
        let own = Generation::vanilla().recipes().unwrap();
        let (fern, water) = (item("minecraft:fern"), potion("minecraft:water"));
        assert!(next.is_brewing_ingredient(&fern) && !own.is_brewing_ingredient(&fern));
        let tea = next.brew(&fern, &water).unwrap();
        assert_eq!(
            (tea.name(), tea.max_stack_size()),
            (Some("minecraft:honey_bottle"), 3)
        );
        assert!(next.brew(&fern, &potion("minecraft:awkward")).is_none());
        let wart = item("minecraft:nether_wart");
        assert_eq!(next.brew(&wart, &water), own.brew(&wart, &water));
        assert!(own.brew(&wart, &water).is_some());
        let coal = item("minecraft:coal");
        assert_eq!((next.burn_time(&coal), own.burn_time(&coal)), (898, 1600));
    }

    /// The table of brewing recipes other code uses says the same as the files.
    #[test]
    fn brewing_files_agree_with_the_built_in_table() {
        if !has_vanilla() {
            return;
        }
        let own = Generation::vanilla().recipes().unwrap();
        let (mut brewed, mut left_out) = (0, Vec::new());
        for (_, file) in vanilla_data().entries("recipe") {
            if file["type"] != "minecraft:brewing" {
                continue;
            }
            let text = |value: &serde_json::Value| value.as_str().unwrap().to_owned();
            let potion = text(&file["input"]["potion_contents"]["potions"]);
            let mut bottle = ItemStack::from_name(&text(&file["input"]["item"])).unwrap();
            bottle.components.insert(
                ferrite_item::component_ids::POTION_CONTENTS,
                ferrite_item::Component::PotionContents(ferrite_item::PotionContents {
                    potion: Some(potion.clone()),
                    ..Default::default()
                }),
            );
            let reagent = ItemStack::from_name(&text(&file["reagent"]["item"])).unwrap();
            let made = own.brew(&reagent, &bottle).unwrap();
            // The table leaves out some, such as those that only make mundane potions.
            let Some(table) = ferrite_recipe::brewing::mix(
                reagent.name().unwrap(),
                bottle.name().unwrap(),
                Some(&potion),
            ) else {
                left_out.push((potion, reagent.name()));
                continue;
            };
            assert_eq!(made.name(), table.item.or(bottle.name()));
            let Some(ferrite_item::Component::PotionContents(contents)) =
                made.effective_component(ferrite_item::component_ids::POTION_CONTENTS)
            else {
                panic!("a potion");
            };
            assert_eq!(contents.potion.as_deref(), table.potion.or(Some(&potion)));
            brewed += 1;
        }
        assert!(brewed > 200, "{brewed}, without {left_out:?}");
    }

    #[test]
    fn packs_change_what_players_can_earn_and_see() {
        if !has_vanilla() {
            return;
        }
        let (_root, pack) = pack(&[
            (
                "test/advancement/root.json",
                r#"{"criteria":{"tick":{"trigger":"minecraft:tick"}},"rewards":{"experience":7,"recipes":["test:gem"]},
                    "display":{"title":{"text":"Gems"},"description":"Find one","icon":{"id":"minecraft:emerald"}}}"#,
            ),
            (
                "test/advancement/quiet.json",
                r#"{"criteria":{"a":{"trigger":"minecraft:impossible"}},"parent":"test:root"}"#,
            ),
            (
                "test/recipe/gem.json",
                r#"{"type":"minecraft:crafting_shapeless","group":"planks","ingredients":["minecraft:dirt"],"result":{"id":"minecraft:emerald"}}"#,
            ),
            (
                "test/recipe/cut.json",
                r#"{"type":"minecraft:stonecutting","ingredient":"minecraft:dirt","result":{"id":"minecraft:emerald"}}"#,
            ),
        ]);
        let next = prepare(&[pack]).unwrap();
        let rules = next.rules();
        let rule = rules.iter().find(|rule| rule.id == "test:root").unwrap();
        assert_eq!(
            (rule.experience, &rule.recipes[..]),
            (7, &["test:gem".to_owned()][..])
        );
        let shown = next.advancements();
        assert!(shown["test:root"].displayed && !shown["test:quiet"].displayed);
        let vanilla = Generation::vanilla();
        if !vanilla.advancements().is_empty() {
            assert_eq!(shown.len(), vanilla.advancements().len() + 2);
            let (book, own) = (next.shown(), vanilla.shown());
            // The new recipe joins the button of the vanilla planks.
            let entry = |book: &Shown, id: &str| book.recipe(id).unwrap().displays[0].clone();
            assert_eq!(
                entry(&book, "test:gem").group(),
                entry(&own, "minecraft:oak_planks").group()
            );
            assert_eq!(
                entry(&book, "minecraft:stick").wire,
                entry(&own, "minecraft:stick").wire
            );
            assert!(book.update().len() > own.update().len(), "one more to cut");
        }
    }

    #[test]
    fn every_file_that_cannot_be_used_is_told() {
        if !has_vanilla() {
            return;
        }
        let table = |entry: &str| {
            format!(r#"{{"type":"minecraft:chest","pools":[{{"rolls":1,"entries":[{entry}]}}]}}"#)
        };
        let looping = table(r#"{"type":"minecraft:loot_table","value":"t:loop"}"#);
        let odd = table(r#"{"type":"minecraft:surprise"}"#);
        let (_root, pack) = pack(&[
            ("t/loot_table/text.json", "{"),
            ("t/loot_table/loop.json", &looping),
            ("t/loot_table/odd.json", &odd),
            (
                "t/recipe/shape.json",
                r#"{"type":"minecraft:crafting_shaped"}"#,
            ),
            (
                "t/recipe/item.json",
                r#"{"type":"minecraft:stonecutting","ingredient":"minecraft:stone","result":{"id":"t:none"}}"#,
            ),
            (
                "t/advancement/trigger.json",
                r#"{"criteria":{"a":{"trigger":"t:none"}}}"#,
            ),
            ("t/tags/item/bad.json", r#"{"values":["t:none"]}"#),
            (
                "t/tags/item/fine.json",
                r#"{"values":["stick",{"id":"t:none","required":false}]}"#,
            ),
        ]);
        let packs = [pack];
        let failures = prepare(&packs).err().expect("refused");
        for part in [
            "text.json",
            "t:loop",
            "t:odd: unknown entry:minecraft:surprise",
            "t:shape",
            "no item t:none",
            "item tag t:bad",
            "t:trigger: criterion a: no trigger `t:none`",
        ] {
            assert!(
                failures.iter().any(|failure| failure.contains(part)),
                "{part} in {failures:#?}"
            );
        }
        assert_eq!(failures.len(), 7, "{failures:#?}");
        // When the server starts, the rest is used.
        let next = prepare_usable(&packs);
        let tags = next.tags.as_ref().unwrap();
        assert_eq!(tags.members("item", "t:fine").unwrap().len(), 1);
        assert!(tags.members("item", "t:bad").is_none());
        assert!(next.loot().unwrap().get("minecraft:blocks/dirt").is_some());
    }

    /// The merged vanilla files must mean what the tables built into the binary and the loaders
    /// of plain folders say.
    #[test]
    fn a_pack_that_adds_one_tag_leaves_the_others_as_they_are() {
        if !has_vanilla() {
            return;
        }
        let (_root, pack) = pack(&[("t/tags/item/own.json", r#"{"values":["stick"]}"#)]);
        let next = prepare(&[pack]).unwrap();
        let live = next.tags.as_ref().unwrap();
        for tag in ferrite_data::tags::all() {
            let members = live.members(tag.registry(), tag.name()).unwrap_or_else(|| {
                panic!("{} tag {} is gone", tag.registry(), tag.name());
            });
            let mut members: Vec<&str> = members.iter().map(String::as_str).collect();
            members.sort_unstable();
            let mut expected = tag.entries().to_vec();
            expected.sort_unstable();
            assert_eq!(members, expected, "{} {}", tag.registry(), tag.name());
        }
        let vanilla = Generation::vanilla();
        assert_eq!(
            next.loot().unwrap().len(),
            vanilla.loot().unwrap().len(),
            "loot tables"
        );
    }
}
