//! What `/data get entity` shows of a player beyond the vitals: the parts of vanilla's player
//! save (`Entity.saveWithoutId`, `LivingEntity`, `Player` and `ServerPlayer`) that only the
//! player's region knows. The region copies them into the command state when they change.

use super::attributes::{Operation, Stored};
use super::region::Player;
use ferrite_item::ItemStack;
use ferrite_nbt::{Compound, List, Tag};
use std::collections::BTreeMap;

/// The numbers of the view; compared every tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Numbers {
    pub exhaustion: f32,
    pub food_timer: i32,
    pub sleep: i16,
    pub hurt_time: i16,
    pub death_time: i16,
    pub frozen: i32,
    pub portal_cooldown: u32,
    pub enchant_seed: i32,
    pub seen_credits: bool,
    /// The flags of the abilities packet, with the two speeds.
    pub abilities: (u8, f32, f32),
    pub warnings: (u8, u16),
    /// The game time of the last warden warning. How long ago that is grows every tick, and would
    /// make the view of every player a new one each time.
    pub warned: Option<i64>,
}

impl Default for Numbers {
    fn default() -> Self {
        Self {
            exhaustion: 0.0,
            food_timer: 0,
            sleep: 0,
            hurt_time: 0,
            death_time: 0,
            frozen: 0,
            portal_cooldown: 0,
            enchant_seed: 0,
            seen_credits: false,
            abilities: (0, 0.05, 0.1),
            warnings: (0, 0),
            warned: None,
        }
    }
}

fn flag(value: bool) -> Tag {
    Tag::Byte(i8::from(value))
}

impl Numbers {
    pub(super) fn of(player: &Player, game_time: i64) -> Self {
        let survival = &player.survival;
        let abilities = player.abilities();
        Self {
            exhaustion: survival.food.exhaustion,
            food_timer: survival.food.tick_timer(),
            // `Player.tick` stops counting at 100.
            sleep: survival.sleep_ticks.min(100) as i16,
            // `LivingEntity.hurtTime` starts at 10 when the cooldown starts at 20.
            hurt_time: (survival.invulnerable - 10).clamp(0, 10) as i16,
            death_time: player.look.death_ticks.min(20) as i16,
            frozen: survival.freeze_ticks,
            portal_cooldown: player.portal_cooldown,
            enchant_seed: player.enchant_seed,
            seen_credits: player.seen_credits,
            abilities: (
                abilities.flags,
                abilities.flying_speed,
                abilities.walking_speed,
            ),
            warnings: (survival.shrieker_warning, survival.shrieker_cooldown),
            warned: Some(game_time - i64::from(survival.since_warning)),
        }
    }

    /// Adds the numbers to a player's save data.
    pub(super) fn write(&self, map: &mut Compound, game_mode: i32, game_time: i64) {
        let mut put = |key: &str, tag: Tag| map.insert(key.to_owned(), tag);
        put("foodExhaustionLevel", Tag::Float(self.exhaustion));
        put("foodTickTimer", Tag::Int(self.food_timer));
        put("SleepTimer", Tag::Short(self.sleep));
        put("HurtTime", Tag::Short(self.hurt_time));
        put("DeathTime", Tag::Short(self.death_time));
        if self.frozen > 0 {
            put("TicksFrozen", Tag::Int(self.frozen));
        }
        put("PortalCooldown", Tag::Int(self.portal_cooldown as i32));
        put("XpSeed", Tag::Int(self.enchant_seed));
        put("seenCredits", flag(self.seen_credits));
        let (flags, fly, walk) = self.abilities;
        let mut abilities = Compound::new();
        for (key, bit) in [
            ("invulnerable", 1),
            ("flying", 2),
            ("mayfly", 4),
            ("instabuild", 8),
        ] {
            abilities.insert(key.into(), flag(flags & bit != 0));
        }
        abilities.insert("mayBuild".into(), flag(game_mode < 2));
        abilities.insert("flySpeed".into(), Tag::Float(fly));
        abilities.insert("walkSpeed".into(), Tag::Float(walk));
        put("abilities", Tag::Compound(abilities));
        let (level, cooldown) = self.warnings;
        let since = self
            .warned
            .map_or(0, |at| (game_time - at).clamp(0, 12_000));
        let mut tracker = Compound::new();
        for (key, value) in [
            ("warning_level", i32::from(level)),
            ("cooldown_ticks", i32::from(cooldown)),
            ("ticks_since_last_warning", since as i32),
        ] {
            tracker.insert(key.into(), Tag::Int(value));
        }
        put("warden_spawn_tracker", Tag::Compound(tracker));
    }
}

/// What the last [`Player::kept_data`] was made of.
#[derive(Debug, Default)]
pub struct Kept {
    attributes: u64,
    ender: Vec<ItemStack>,
    /// `Containers::ender_changes` when `ender` was last found to be up to date.
    ender_changes: Option<u64>,
    last_death: Option<(String, [i32; 3])>,
    spawn: Option<(super::Dimension, [i32; 3], bool)>,
    /// Effects were part of the last view.
    effects: bool,
}

/// `GlobalPos`.
fn global_pos(dimension: &str, pos: [i32; 3]) -> Compound {
    let mut c = Compound::new();
    c.insert("dimension".into(), Tag::String(dimension.to_owned()));
    c.insert("pos".into(), Tag::IntArray(pos.to_vec()));
    c
}

/// The attributes every player has from the start.
const ALWAYS: [&str; 7] = [
    "max_absorption",
    "attack_damage",
    "block_interaction_range",
    "waypoint_transmit_range",
    "entity_interaction_range",
    "movement_speed",
    "attack_speed",
];

/// `AttributeInstance.Packed.LIST_CODEC`.
fn attributes_tag(attributes: &BTreeMap<String, Stored>) -> Tag {
    let empty = Stored::default();
    let extra = attributes
        .keys()
        .map(String::as_str)
        .filter(|path| !ALWAYS.contains(path));
    let list = ALWAYS
        .into_iter()
        .chain(extra)
        .filter_map(|path| {
            let stored = attributes.get(path).unwrap_or(&empty);
            let mut c = Compound::new();
            c.insert("id".into(), Tag::String(format!("minecraft:{path}")));
            let base = stored
                .base
                .or_else(|| super::region::look::default_base(path))?;
            c.insert("base".into(), Tag::Double(base));
            if !stored.modifiers.is_empty() {
                let modifiers = stored
                    .modifiers
                    .iter()
                    .map(|(id, (amount, operation))| {
                        let operation = match operation {
                            Operation::AddValue => "add_value",
                            Operation::AddMultipliedBase => "add_multiplied_base",
                            Operation::AddMultipliedTotal => "add_multiplied_total",
                        };
                        let mut c = Compound::new();
                        c.insert("id".into(), Tag::String(id.clone()));
                        c.insert("amount".into(), Tag::Double(*amount));
                        c.insert("operation".into(), Tag::String(operation.into()));
                        c
                    })
                    .collect();
                c.insert("modifiers".into(), Tag::List(List::Compound(modifiers)));
            }
            Some(c)
        })
        .collect();
    Tag::List(List::Compound(list))
}

impl Player {
    /// The attributes, ender chest, places and effects of the view, when one of them changed
    /// since the last call.
    pub(super) fn kept_data(&mut self) -> Option<Compound> {
        let spawn = self
            .spawn
            .map(|(world, pos)| (world, pos, self.spawn_forced));
        let effects = !self.effects.is_empty();
        // An open ender chest changes without being counted.
        let ender_changes = self.ender_is_shut().then_some(self.menus.ender_changes);
        let kept = &self.look.kept;
        if self.published_vitals.is_some()
            && !effects
            && !kept.effects
            && kept.attributes == self.look.attribute_changes
            && kept.last_death == self.last_death
            && kept.spawn == spawn
            && (ender_changes.is_some() && kept.ender_changes == ender_changes
                || kept.ender == self.ender_items())
        {
            self.look.kept.ender_changes = ender_changes;
            return None;
        }
        let kept = Kept {
            attributes: self.look.attribute_changes,
            ender: self.ender_items().to_vec(),
            ender_changes,
            last_death: self.last_death.clone(),
            spawn,
            effects,
        };
        let mut map = Compound::new();
        let attributes = attributes_tag(&self.saved_attributes());
        map.insert("attributes".into(), attributes);
        let ender = kept.ender.iter().enumerate().filter_map(|(slot, stack)| {
            let mut tag = (!stack.is_empty()).then(|| stack.to_nbt().ok()).flatten()?;
            tag.insert("Slot".into(), Tag::Byte(slot as i8));
            Some(tag)
        });
        map.insert(
            "EnderItems".into(),
            Tag::List(List::Compound(ender.collect())),
        );
        if let Some((dimension, pos)) = &kept.last_death {
            let at = global_pos(dimension, *pos);
            map.insert("LastDeathLocation".into(), Tag::Compound(at));
        }
        if let Some((dimension, pos, forced)) = kept.spawn {
            let mut respawn = global_pos(dimension.key(), pos);
            respawn.insert("yaw".into(), Tag::Float(0.0));
            respawn.insert("pitch".into(), Tag::Float(0.0));
            if forced {
                respawn.insert("forced".into(), flag(true));
            }
            map.insert("respawn".into(), Tag::Compound(respawn));
        }
        if effects {
            let list: Vec<Compound> = self
                .effects
                .iter()
                .map(super::entity_layout::effect_tag)
                .collect();
            map.insert("active_effects".into(), Tag::List(List::Compound(list)));
        }
        self.look.kept = kept;
        Some(map)
    }
}

/// `ServerRecipeBook.Packed`: the known recipes, the ones still marked new, and which books are
/// open or filter.
pub(super) fn recipe_book(more: &super::commands_more::MoreState, player: uuid::Uuid) -> Tag {
    const SETTINGS: [&str; 8] = [
        "isGuiOpen",
        "isFilteringCraftable",
        "isFurnaceGuiOpen",
        "isFurnaceFilteringCraftable",
        "isBlastingFurnaceGuiOpen",
        "isBlastingFurnaceFilteringCraftable",
        "isSmokerGuiOpen",
        "isSmokerFilteringCraftable",
    ];
    let mut book = Compound::new();
    let settings = more.recipe_settings.get(&player).copied();
    for (key, on) in SETTINGS.into_iter().zip(settings.unwrap_or_default()) {
        if on != 0 {
            book.insert(key.into(), flag(true));
        }
    }
    let ids = |ids: Vec<String>| Tag::List(List::String(ids));
    let known = more.recipes.get(&player);
    let known = known.map(|known| known.iter().cloned().collect());
    book.insert("recipes".into(), ids(known.unwrap_or_default()));
    let new = super::recipe_packets::highlighted(&player);
    book.insert("toBeDisplayed".into(), ids(new.into_iter().collect()));
    Tag::Compound(book)
}
