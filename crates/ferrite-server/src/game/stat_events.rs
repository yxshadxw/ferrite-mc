//! Awards at committed gameplay events on the player owner.
use super::{container::OpenAt, region::Player, statistics::Counters};

impl Counters {
    pub(super) fn custom(&mut self, key: &'static str, count: i32) {
        self.award("minecraft:custom", key, count);
    }
    pub(super) fn used(&mut self, item: &str) {
        self.award("minecraft:used", item, 1);
    }
    pub(super) fn killed(&mut self, kind: &str) {
        self.award("minecraft:killed", kind, 1);
        self.custom(
            if kind == "minecraft:player" {
                "minecraft:player_kills"
            } else {
                "minecraft:mob_kills"
            },
            1,
        );
    }
    pub(super) fn damage(&mut self, key: &'static str, amount: f32) {
        if amount > 0.0 && amount < f32::MAX {
            self.custom(key, (amount * 10.0).round() as i32);
        }
    }
    pub(super) fn opened(&mut self, at: &OpenAt, furnace: Option<&str>) {
        let key = match at {
            OpenAt::Table(_) => "minecraft:interact_with_crafting_table",
            OpenAt::Inventory(opened) => match opened.block {
                "minecraft:barrel" => "minecraft:open_barrel",
                "minecraft:chest" => "minecraft:open_chest",
                "minecraft:trapped_chest" => "minecraft:trigger_trapped_chest",
                "minecraft:hopper" => "minecraft:inspect_hopper",
                "minecraft:dropper" => "minecraft:inspect_dropper",
                "minecraft:dispenser" => "minecraft:inspect_dispenser",
                s if s.ends_with("shulker_box") => "minecraft:open_shulker_box",
                _ => return,
            },
            OpenAt::Furnace(_) => match furnace {
                Some("minecraft:smoker") => "minecraft:interact_with_smoker",
                Some("minecraft:blast_furnace") => "minecraft:interact_with_blast_furnace",
                _ => "minecraft:interact_with_furnace",
            },
            OpenAt::Block(_, name) => match *name {
                "minecraft:cartography_table" => "minecraft:interact_with_cartography_table",
                "minecraft:loom" => "minecraft:interact_with_loom",
                "minecraft:grindstone" => "minecraft:interact_with_grindstone",
                "minecraft:smithing_table" => "minecraft:interact_with_smithing_table",
                "minecraft:stonecutter" => "minecraft:interact_with_stonecutter",
                _ => return,
            },
            OpenAt::Lectern(_) => "minecraft:interact_with_lectern",
            OpenAt::Beacon(_) => "minecraft:interact_with_beacon",
            OpenAt::Anvil(_) => "minecraft:interact_with_anvil",
            OpenAt::BrewingStand(_) => "minecraft:interact_with_brewingstand",
            OpenAt::EnderChest(_) => "minecraft:open_enderchest",
            _ => return,
        };
        self.custom(key, 1);
    }
}

impl Player {
    pub(super) fn moved_stats(&mut self, from: [f64; 3], ground: bool) {
        if self.gamemode == 3
            || self.survival.dead
            || from == self.pos
            || super::ride::vehicle_of(self.uuid).is_some()
        {
            return;
        }
        let [x, y, z] = self.pos;
        let dy = y - from[1];
        let horizontal = ((x - from[0]).powi(2) + (z - from[2]).powi(2)).sqrt();
        let flat = (horizontal * 100.0).round() as i32;
        let total = ((horizontal * horizontal + dy * dy).sqrt() * 100.0).round() as i32;
        if self.ground && !ground && dy > 0.0 {
            self.stats.custom("minecraft:jump", 1);
        }
        let block = |height: f64| {
            self.source
                .as_ref()
                .and_then(|src| {
                    src.block(x.floor() as i32, height.floor() as i32, z.floor() as i32)
                })
                .unwrap_or(0)
        };
        let feet = block(y);
        let wet =
            |id| id != 0 && ferrite_fluid::fluid_state(id).kind == ferrite_fluid::FluidKind::Water;
        let (key, cm) = if self.swimming {
            ("minecraft:swim_one_cm", total)
        } else if wet(block(y + self.eye_height())) {
            ("minecraft:walk_under_water_one_cm", total)
        } else if wet(feet) {
            ("minecraft:walk_on_water_one_cm", flat)
        } else if dy > 0.0
            && ferrite_data::blocks::state(feet as u16).is_some_and(|(name, _)| {
                ferrite_data::tags::contains("block", "minecraft:climbable", name)
            })
        {
            ("minecraft:climb_one_cm", (dy * 100.0).round() as i32)
        } else if ground {
            (
                if self.survival.sprinting {
                    "minecraft:sprint_one_cm"
                } else if self.sneaking {
                    "minecraft:crouch_one_cm"
                } else {
                    "minecraft:walk_one_cm"
                },
                flat,
            )
        } else if self.gliding {
            ("minecraft:aviate_one_cm", total)
        } else if flat > 25 {
            ("minecraft:fly_one_cm", flat)
        } else {
            return;
        };
        self.stats.custom(key, cm);
    }
}

#[test]
fn committed_events_reach_vanilla_packets_and_storage() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("playerdata/test.json");
    let mut c = Counters::default();
    c.killed("minecraft:zombie");
    c.award("minecraft:killed_by", "minecraft:player", 1);
    c.award("minecraft:crafted", "minecraft:stick", 4);
    c.used("minecraft:bow");
    c.opened(&OpenAt::Table([0; 3]), None);
    c.damage("minecraft:damage_taken", 1.25);
    c.damage("minecraft:damage_taken", f32::MAX);
    c.write(&path).unwrap();
    let packet = Counters::load(&path).packet();
    for (category, value) in [(1, 4), (2, 1), (6, 1), (7, 1), (8, 13)] {
        assert!(
            packet
                .0
                .iter()
                .any(|e| e.category == category && e.value == value)
        );
    }
}
