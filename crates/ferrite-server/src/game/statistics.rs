//! Region-owned counters. Only the existing player snapshot worker touches files.
use super::automatic_scores::{Change, criterion};
use ferrite_protocol::packets::play::{AwardStats, StatEntry};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

// minecraft:custom_stat ids in the 26.3 registry report.
const TYPES: [(i32, &str); 7] = [
    (0, "minecraft:leave_game"),
    (1, "minecraft:play_time"),
    (2, "minecraft:total_world_time"),
    (3, "minecraft:time_since_death"),
    (5, "minecraft:sneak_time"),
    (32, "minecraft:deaths"),
    (4, "minecraft:time_since_rest"),
];

// Protocol order in the minecraft:stat_type registry.
const CATEGORIES: [(&str, &str); 9] = [
    ("minecraft:mined", "minecraft:block"),
    ("minecraft:crafted", "minecraft:item"),
    ("minecraft:used", "minecraft:item"),
    ("minecraft:broken", "minecraft:item"),
    ("minecraft:picked_up", "minecraft:item"),
    ("minecraft:dropped", "minecraft:item"),
    ("minecraft:killed", "minecraft:entity_type"),
    ("minecraft:killed_by", "minecraft:entity_type"),
    ("minecraft:custom", "minecraft:custom_stat"),
];

#[derive(Clone, Default, Debug, PartialEq)]
pub(super) struct Counters {
    values: [Option<i32>; TYPES.len()],
    other: BTreeMap<String, BTreeMap<String, i32>>,
    read_failed: bool,
    pub(super) changes: Option<Vec<Change>>,
}

fn stats_root(player: &Path) -> &Path {
    let dir = player.parent().unwrap();
    if dir.ends_with("playerdata") {
        dir.parent().unwrap_or(dir)
    } else {
        dir
    }
}
fn path(player: &Path) -> PathBuf {
    stats_root(player)
        .join("players/stats")
        .join(player.file_name().unwrap())
}
impl Counters {
    fn add(&mut self, index: usize) {
        if let Some(events) = &mut self.changes {
            events.push(Change::Add(
                criterion("minecraft:custom", TYPES[index].1),
                1,
            ));
        }
        let value = &mut self.values[index];
        *value = Some(value.unwrap_or_default().saturating_add(1));
    }
    pub(super) fn tick(&mut self, alive: bool, sneaking: bool, sleeping: bool) {
        self.add(1);
        self.add(2);
        if alive {
            self.add(3)
        }
        if sneaking {
            self.add(4);
        }
        if !sleeping {
            self.add(6);
        }
    }
    pub(super) fn leave(&mut self) {
        self.add(0)
    }
    pub(super) fn death(&mut self) {
        if let Some(events) = &mut self.changes {
            events.push(Change::Add("deathCount".into(), 1));
            events.push(Change::Reset(criterion("minecraft:custom", TYPES[3].1)));
        }
        self.values[3] = Some(0);
        self.add(5);
        self.rest();
    }
    pub(super) fn rest(&mut self) {
        if let Some(events) = &mut self.changes {
            events.push(Change::Reset(criterion("minecraft:custom", TYPES[6].1)));
        }
        self.values[6] = Some(0);
    }
    pub(super) fn mined(&mut self, block: &str) {
        self.award("minecraft:mined", block, 1);
    }
    pub(super) fn broken(&mut self, item: &str) {
        self.award("minecraft:broken", item, 1);
    }
    pub(super) fn picked_up(&mut self, item: &str, count: i32) {
        self.award("minecraft:picked_up", item, count);
    }
    pub(super) fn dropped(&mut self, item: &str, count: i32) {
        self.award("minecraft:dropped", item, count);
        self.award("minecraft:custom", "minecraft:drop", 1);
    }
    pub(super) fn custom_value(&self, key: &str) -> i32 {
        self.other
            .get("minecraft:custom")
            .and_then(|values| values.get(key))
            .copied()
            .unwrap_or(0)
    }
    pub(super) fn award(&mut self, category: &str, name: &str, count: i32) {
        if count <= 0 {
            return;
        }
        if let Some(events) = &mut self.changes {
            events.push(Change::Add(criterion(category, name), count));
            if category == "minecraft:killed" {
                events.push(Change::Add("totalKillCount".into(), count));
                if name == "minecraft:player" {
                    events.push(Change::Add("playerKillCount".into(), count));
                }
            }
        }
        if !self.other.contains_key(category) {
            self.other.insert(category.to_owned(), BTreeMap::new());
        }
        let values = self.other.get_mut(category).unwrap();
        if let Some(value) = values.get_mut(name) {
            *value = value.saturating_add(count);
        } else {
            values.insert(name.to_owned(), count);
        }
    }
    pub(super) fn packet(&self) -> AwardStats {
        let mut entries: Vec<_> = TYPES
            .iter()
            .zip(self.values)
            .map(|(&(id, _), value)| StatEntry {
                category: 8,
                id,
                value: value.unwrap_or_default(),
            })
            .collect();
        for (category, (name, registry)) in CATEGORIES.into_iter().enumerate() {
            let Some(saved) = self.other.get(name) else {
                continue;
            };
            entries.extend(saved.iter().filter_map(|(key, &value)| {
                let id = ferrite_data::registries::id(registry, key)?;
                Some(StatEntry {
                    category: category as i32,
                    id,
                    value,
                })
            }));
        }
        AwardStats(entries)
    }

    pub(super) fn load(player: &Path) -> Self {
        match Self::read(player) {
            Ok(stats) => stats,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Self::default(),
            Err(e) => {
                tracing::warn!(%e,path=%player.display(),"preserving unreadable statistics");
                Self {
                    read_failed: true,
                    ..Self::default()
                }
            }
        }
    }
    fn read(player: &Path) -> io::Result<Self> {
        #[derive(serde::Deserialize)]
        struct Document {
            stats: BTreeMap<String, BTreeMap<String, i32>>,
        }
        // Existing Ferrite worlds kept this directly under the world root.
        let bytes = match fs::read(path(player)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => fs::read(
                stats_root(player)
                    .join("stats")
                    .join(player.file_name().unwrap()),
            )?,
            result => result?,
        };
        let doc: Document = serde_json::from_slice(&bytes)?;
        let mut result = Self {
            other: doc.stats,
            ..Self::default()
        };
        if let Some(custom) = result.other.get_mut("minecraft:custom") {
            for (value, (_, name)) in result.values.iter_mut().zip(TYPES) {
                *value = custom.remove(name);
            }
            if custom.is_empty() {
                result.other.remove("minecraft:custom");
            }
        }
        Ok(result)
    }
    pub(super) fn write(&self, player: &Path) -> io::Result<()> {
        if self.read_failed {
            return Ok(());
        }
        let mut stats = self.other.clone();
        for ((_, name), value) in TYPES.into_iter().zip(self.values) {
            if let Some(value) = value {
                stats
                    .entry("minecraft:custom".into())
                    .or_default()
                    .insert(name.into(), value);
            }
        }
        let target = path(player);
        fs::create_dir_all(target.parent().unwrap())?;
        let temp = target.with_extension("json.tmp");
        fs::write(
            &temp,
            serde_json::to_vec(&serde_json::json!({"stats":stats,"DataVersion":5023}))?,
        )?;
        fs::rename(temp, target)
    }
}
#[test]
fn counters_survive_restart() {
    let root = tempfile::tempdir().unwrap();
    let player = root.path().join("playerdata/user.json");
    let mut c = Counters::default();
    c.tick(true, true, false);
    c.death();
    c.leave();
    c.write(&player).unwrap();
    let loaded = Counters::load(&player);
    assert_eq!(loaded, c);
    assert_eq!(
        loaded.values,
        [
            Some(1),
            Some(1),
            Some(1),
            Some(0),
            Some(1),
            Some(1),
            Some(0)
        ]
    );
    let saved: serde_json::Value =
        serde_json::from_slice(&fs::read(path(&player)).unwrap()).unwrap();
    assert_eq!(
        saved["stats"]["minecraft:custom"]["minecraft:time_since_death"],
        0
    );
    assert_eq!(loaded.packet().0[5].id, 32);
    fs::write(path(&player), "{").unwrap();
    Counters::load(&player).write(&player).unwrap();
    assert_eq!(fs::read(path(&player)).unwrap(), b"{");
}

#[test]
fn saved_vanilla_statistics_are_sent_for_every_category() {
    let root = tempfile::tempdir().unwrap();
    let player = root.path().join("playerdata/user.json");
    let stats = path(&player);
    fs::create_dir_all(stats.parent().unwrap()).unwrap();
    let mut categories = BTreeMap::new();
    let keys = [
        "minecraft:stone",
        "minecraft:stick",
        "minecraft:stick",
        "minecraft:wooden_pickaxe",
        "minecraft:stick",
        "minecraft:stick",
        "minecraft:zombie",
        "minecraft:zombie",
        "minecraft:jump",
    ];
    for ((category, _), key) in CATEGORIES.into_iter().zip(keys) {
        categories.insert(
            category,
            BTreeMap::from([(key, 12), ("minecraft:missing_entry", 20)]),
        );
    }
    fs::write(
        stats,
        serde_json::to_vec(&serde_json::json!({"stats": categories})).unwrap(),
    )
    .unwrap();
    let packet = Counters::load(&player).packet();
    let imported = &packet.0[TYPES.len()..];
    assert_eq!(imported.len(), CATEGORIES.len());
    for ((entry, (category, registry)), key) in imported.iter().zip(CATEGORIES).zip(keys) {
        assert_eq!(
            Some(entry.category),
            ferrite_data::registries::id("minecraft:stat_type", category)
        );
        assert_eq!(Some(entry.id), ferrite_data::registries::id(registry, key));
        assert_eq!(entry.value, 12);
    }
}

#[test]
fn time_since_rest_tracks_awake_ticks_and_resets() {
    let mut counters = Counters::default();
    counters.tick(true, false, false);
    assert_eq!(counters.values[6], Some(1));
    counters.rest();
    counters.tick(true, false, true);
    assert_eq!(counters.values[6], Some(0));
    counters.tick(true, false, false);
    counters.death();
    assert_eq!(counters.values[6], Some(0));
    counters.tick(false, false, false);
    assert_eq!(counters.values[6], Some(1));
    assert_eq!(counters.values[3], Some(0));
}

#[test]
fn gameplay_counters_use_registry_ids_and_survive_restart() {
    let root = tempfile::tempdir().unwrap();
    let player = root.path().join("playerdata/user.json");
    let mut stats = Counters::default();
    stats.mined("minecraft:stone");
    stats.broken("minecraft:wooden_pickaxe");
    stats.picked_up("minecraft:stick", 2);
    stats.picked_up("minecraft:stick", 3);
    stats.dropped("minecraft:stick", 4);
    stats.write(&player).unwrap();

    let restored = Counters::load(&player);
    assert_eq!(restored, stats);
    let packet = restored.packet();
    for (category, registry, name, value) in [
        (0, "minecraft:block", "minecraft:stone", 1),
        (3, "minecraft:item", "minecraft:wooden_pickaxe", 1),
        (4, "minecraft:item", "minecraft:stick", 5),
        (5, "minecraft:item", "minecraft:stick", 4),
        (8, "minecraft:custom_stat", "minecraft:drop", 1),
    ] {
        assert!(packet.0.contains(&StatEntry {
            category,
            id: ferrite_data::registries::id(registry, name).unwrap(),
            value,
        }));
    }
}

#[test]
fn use_legacy_statistics_only_until_the_first_vanilla_save() {
    let root = tempfile::tempdir().unwrap();
    let player = root.path().join("playerdata/test.json");
    let old = root.path().join("stats/test.json");
    fs::create_dir_all(old.parent().unwrap()).unwrap();
    fs::write(
        &old,
        r#"{"stats":{"minecraft:custom":{"minecraft:leave_game":7}}}"#,
    )
    .unwrap();
    let mut stats = Counters::load(&player);
    stats.leave();
    stats.write(&player).unwrap();
    assert!(root.path().join("players/stats/test.json").is_file());
    assert_eq!(Counters::load(&player).values[0], Some(8));
}
