//! The sounds mobs make on their own: idle calls (`Mob.playAmbientSound`), footsteps
//! (`Entity.walkingStepSound`) and strokes (`Entity.playSwimSound`).

use std::sync::OnceLock;

use ferrite_data::block_props::NoteBlockInstrument;

use crate::mob::{MobKind, MobState};
use crate::rng::Rng;

/// A sound a mob makes at its own position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Noise {
    pub sound: &'static str,
    pub volume: f32,
    pub pitch: f32,
}

/// The registered sound event `name`, as the registry's own static string.
fn event(name: &str) -> Option<&'static str> {
    ferrite_data::registries::entries("minecraft:sound_event")?
        .iter()
        .copied()
        .find(|entry| *entry == name)
}

struct Voice {
    kind: MobKind,
    ambient: Option<&'static str>,
    step: Option<&'static str>,
}

/// The sounds of `kind`, looked up once.
fn voice(kind: MobKind) -> &'static Voice {
    static VOICES: OnceLock<Vec<Voice>> = OnceLock::new();
    let voices = VOICES.get_or_init(|| {
        MobKind::ALL_MOBS
            .iter()
            .map(|&kind| Voice {
                kind,
                ambient: named(kind, "ambient"),
                step: named(kind, "step"),
            })
            .collect()
    });
    voices
        .iter()
        .find(|voice| voice.kind == kind)
        .unwrap_or(&voices[0])
}

fn named(kind: MobKind, what: &str) -> Option<&'static str> {
    let short = kind.name().trim_start_matches("minecraft:");
    let owner = match (short, what) {
        ("cave_spider", _) => "spider",
        ("mooshroom", _) => "cow",
        ("trader_llama", _) => "llama",
        ("donkey" | "mule" | "skeleton_horse" | "zombie_horse", "step") => "horse",
        ("pufferfish", _) => "puffer_fish",
        // `ZombifiedPiglin` and `Giant` walk like the zombies they extend; only the piglin talks.
        ("zombified_piglin" | "giant", "step") => "zombie",
        _ => short,
    };
    let special = match (short, what) {
        ("allay", "ambient") => Some("minecraft:entity.allay.ambient_without_item"),
        ("axolotl", "ambient") => Some("minecraft:entity.axolotl.idle_water"),
        ("turtle", "ambient") => Some("minecraft:entity.turtle.ambient_land"),
        ("sniffer", "ambient") => Some("minecraft:entity.sniffer.idle"),
        ("breeze", "ambient") => Some("minecraft:entity.breeze.idle_ground"),
        _ => None,
    };
    event(special.unwrap_or(&format!("minecraft:entity.{owner}.{what}")))
}

/// The sound of one particular mob, when it is not its kind's usual one: the sound variant it
/// was born with (`cow_sound_variant` and the like), its young voice, or a goat that screams.
pub fn own(state: &MobState, what: &str) -> Option<&'static str> {
    let short = state.kind.name().trim_start_matches("minecraft:");
    if state.age < 0 {
        let young = match (state.kind, what) {
            (MobKind::Turtle, "hurt" | "death") => format!("turtle.{what}_baby"),
            (MobKind::HappyGhast, _) => format!("ghastling.{what}"),
            _ => format!("baby_{short}.{what}"),
        };
        if let Some(sound) = event(&format!("minecraft:entity.{young}")) {
            return Some(sound);
        }
    }
    if state.kind == MobKind::Goat && state.screaming {
        return event(&format!("minecraft:entity.goat.screaming.{what}"));
    }
    let variant = crate::variant::sound_name(state.kind, state.sound_variant?)?;
    let variant = variant.trim_start_matches("minecraft:");
    event(&format!("minecraft:entity.{short}_{variant}.{what}"))
}

/// Vanilla `Mob.getAmbientSoundInterval`.
fn ambient_interval(kind: MobKind) -> i32 {
    match kind {
        MobKind::Horse
        | MobKind::Donkey
        | MobKind::Mule
        | MobKind::Llama
        | MobKind::TraderLlama
        | MobKind::SkeletonHorse
        | MobKind::ZombieHorse
        | MobKind::Camel => 400,
        MobKind::Ocelot => 900,
        MobKind::Turtle => 200,
        MobKind::Guardian | MobKind::ElderGuardian => 160,
        MobKind::HappyGhast => 720,
        MobKind::IronGolem | MobKind::SnowGolem | MobKind::Shulker => 120,
        _ if kind.is_hostile() => 80,
        MobKind::Villager | MobKind::WanderingTrader | MobKind::Bat | MobKind::Allay => 80,
        _ => 120,
    }
}

/// Vanilla `LivingEntity.getSoundVolume`.
pub fn volume(kind: MobKind, cube_size: u8) -> f32 {
    match kind {
        MobKind::Bat => 0.1,
        MobKind::Allay
        | MobKind::Bee
        | MobKind::Cow
        | MobKind::Mooshroom
        | MobKind::Squid
        | MobKind::GlowSquid
        | MobKind::Wolf => 0.4,
        MobKind::Horse
        | MobKind::Donkey
        | MobKind::Mule
        | MobKind::Llama
        | MobKind::TraderLlama
        | MobKind::SkeletonHorse
        | MobKind::ZombieHorse => 0.8,
        MobKind::Ghast | MobKind::EnderDragon => 5.0,
        MobKind::HappyGhast | MobKind::Warden => 4.0,
        MobKind::Slime | MobKind::MagmaCube => 0.4 * f32::from(cube_size.max(1)),
        _ => 1.0,
    }
}

/// Vanilla `LivingEntity.getVoicePitch`.
pub fn pitch(rng: &mut Rng, baby: bool) -> f32 {
    (rng.next_f32() - rng.next_f32()) * 0.2 + if baby { 1.5 } else { 1.0 }
}

/// `Mob.baseTick`: the longer a mob was quiet, the likelier it calls. `alert` is a mob with a
/// target, which makes some of them angry.
pub fn tick_ambient(state: &mut MobState, rng: &mut Rng, wet: bool, alert: bool) -> Option<Noise> {
    let quiet = state.ambient_time;
    state.ambient_time = quiet.saturating_add(1);
    if rng.next_int(1000) >= quiet {
        return None;
    }
    let kind = state.kind;
    state.ambient_time = -ambient_interval(kind);
    let baby = state.age < 0;
    let sound = match kind {
        // `Bat.getAmbientSound`: a hanging bat is silent three times out of four.
        MobKind::Bat if rng.next_int(4) != 0 => return None,
        // `Creaking.getAmbientSound`: one that is awake is silent.
        MobKind::Creaking if state.target.is_some() => None,
        MobKind::Warden => match state.warden.phase {
            crate::warden::Phase::Free | crate::warden::Phase::Sniffing => {
                event(if state.anger >= crate::warden::ANGRY {
                    "minecraft:entity.warden.angry"
                } else if state.anger >= crate::warden::AGITATED {
                    "minecraft:entity.warden.agitated"
                } else {
                    "minecraft:entity.warden.ambient"
                })
            }
            _ => None,
        },
        MobKind::Enderman if state.target.is_some() => event("minecraft:entity.enderman.scream"),
        MobKind::ZombifiedPiglin if alert => event("minecraft:entity.zombified_piglin.angry"),
        MobKind::Zoglin if alert => event("minecraft:entity.zoglin.angry"),
        MobKind::Drowned if wet => event("minecraft:entity.drowned.ambient_water"),
        MobKind::Dolphin if wet => event("minecraft:entity.dolphin.ambient_water"),
        MobKind::Axolotl if !wet => event("minecraft:entity.axolotl.idle_air"),
        MobKind::Guardian if !wet => event("minecraft:entity.guardian.ambient_land"),
        MobKind::ElderGuardian if !wet => event("minecraft:entity.elder_guardian.ambient_land"),
        MobKind::Turtle if wet || baby => None,
        // `Cat.getAmbientSound`: a stray calls differently.
        MobKind::Cat if state.owner.is_none() => {
            own(state, "stray_ambient").or(event("minecraft:entity.cat.stray_ambient"))
        }
        _ => own(state, "ambient").or(voice(kind).ambient),
    }?;
    Some(Noise {
        sound,
        volume: volume(kind, state.cube_size),
        pitch: pitch(rng, baby),
    })
}

/// `Entity.applyMovementEmissionAndPlaySound`: every 1.67 blocks walked or swum makes a sound.
/// `block` is what the mob stands on, `None` in the air.
pub fn tick_step(
    state: &mut MobState,
    rng: &mut Rng,
    walked: f64,
    block: Option<u16>,
    swimming: bool,
) -> Option<Noise> {
    state.step_distance += (walked * 0.6) as f32;
    if state.step_distance <= state.next_step || (block.is_none() && !swimming) {
        return None;
    }
    state.next_step = state.step_distance.floor() + 1.0;
    let kind = state.kind;
    if swimming {
        let sound = match kind {
            MobKind::Drowned => event("minecraft:entity.drowned.swim"),
            MobKind::Dolphin => event("minecraft:entity.dolphin.swim"),
            MobKind::Axolotl => event("minecraft:entity.axolotl.swim"),
            MobKind::Turtle => event("minecraft:entity.turtle.swim"),
            MobKind::Cod | MobKind::Salmon | MobKind::Pufferfish | MobKind::TropicalFish => {
                event("minecraft:entity.fish.swim")
            }
            _ if kind.is_hostile() => event("minecraft:entity.hostile.swim"),
            _ => event("minecraft:entity.generic.swim"),
        }?;
        return Some(Noise {
            sound,
            volume: (walked * 0.35).min(1.0) as f32,
            pitch: 1.0 + (rng.next_f32() - rng.next_f32()) * 0.4,
        });
    }
    if matches!(kind, MobKind::Slime | MobKind::MagmaCube) {
        return None;
    }
    let (sound, volume) = match own(state, "step").or(voice(kind).step) {
        Some(sound) => {
            let volume = match kind {
                MobKind::IronGolem | MobKind::Strider | MobKind::Camel => 1.0,
                MobKind::Warden => 10.0,
                _ => 0.15,
            };
            (sound, volume)
        }
        // `Entity.playStepSound`: the block's own step sound.
        None => (block_step(block?), 0.15),
    };
    Some(Noise {
        sound,
        volume,
        pitch: 1.0,
    })
}

/// The step sound of a block (`SoundType.getStepSound`), by its name or else its material.
fn block_step(state: u16) -> &'static str {
    let name = ferrite_data::blocks::state(state).map_or("", |(name, _)| name);
    let short = name.trim_start_matches("minecraft:");
    match short {
        "grass_block" | "podzol" | "mycelium" | "hay_block" | "moss_block" => {
            "minecraft:block.grass.step"
        }
        "dirt" | "coarse_dirt" | "farmland" | "dirt_path" | "gravel" | "clay" => {
            "minecraft:block.gravel.step"
        }
        "snow" | "snow_block" => "minecraft:block.snow.step",
        "netherrack" => "minecraft:block.netherrack.step",
        "soul_sand" => "minecraft:block.soul_sand.step",
        _ if short.contains("deepslate") => "minecraft:block.deepslate.step",
        _ if short.ends_with("_wool") || short.ends_with("_carpet") => "minecraft:block.wool.step",
        _ if short.ends_with("_leaves") => "minecraft:block.grass.step",
        _ => match ferrite_data::block_props::get(state).instrument {
            NoteBlockInstrument::Bass => "minecraft:block.wood.step",
            NoteBlockInstrument::Snare => "minecraft:block.sand.step",
            NoteBlockInstrument::Hat => "minecraft:block.glass.step",
            _ => "minecraft:block.stone.step",
        },
    }
}

/// A slime's or magma cube's hop and landing sounds (`AbstractCubeMob.jumpFromGround`, `tick`).
pub fn cube_sound(kind: MobKind, size: u8, landing: bool, rng: &mut Rng) -> Option<Noise> {
    let small = size <= 1;
    let sound = match (kind, landing, small) {
        (MobKind::MagmaCube, false, _) => "minecraft:entity.magma_cube.jump",
        (MobKind::MagmaCube, true, false) => "minecraft:entity.magma_cube.squish",
        (MobKind::MagmaCube, true, true) => "minecraft:entity.magma_cube.squish_small",
        (_, false, false) => "minecraft:entity.slime.jump",
        (_, false, true) => "minecraft:entity.slime.jump_small",
        (_, true, false) => "minecraft:entity.slime.squish",
        (_, true, true) => "minecraft:entity.slime.squish_small",
    };
    let tone = (rng.next_f32() - rng.next_f32()) * 0.2 + 1.0;
    Some(Noise {
        sound,
        volume: volume(kind, size),
        pitch: match (landing, small) {
            (true, _) => tone / 0.8,
            (false, true) => tone * 1.4,
            (false, false) => tone * 0.8,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mob_has_registered_sounds_only() {
        for kind in MobKind::ALL_MOBS {
            let voice = voice(kind);
            for sound in [voice.ambient, voice.step].into_iter().flatten() {
                assert!(
                    ferrite_data::registries::id("minecraft:sound_event", sound).is_some(),
                    "{sound}"
                );
            }
        }
        assert_eq!(
            voice(MobKind::IronGolem).step,
            Some("minecraft:entity.iron_golem.step")
        );
        assert_eq!(voice(MobKind::IronGolem).ambient, None);
        assert_eq!(
            voice(MobKind::CaveSpider).ambient,
            Some("minecraft:entity.spider.ambient")
        );
    }

    #[test]
    fn animals_keep_the_voice_they_were_born_with() {
        let mut cow = MobState::new(MobKind::Cow);
        assert_eq!(own(&cow, "hurt"), None);
        cow.sound_variant = Some(1);
        assert_eq!(own(&cow, "hurt"), Some("minecraft:entity.cow_moody.hurt"));
        assert_eq!(own(&cow, "step"), Some("minecraft:entity.cow_moody.step"));
        let mut pig = MobState::new(MobKind::Pig);
        pig.sound_variant = Some(2);
        assert_eq!(own(&pig, "death"), Some("minecraft:entity.pig_mini.death"));
        assert_eq!(own(&pig, "step"), None, "pigs share their footsteps");
        pig.age = -100;
        assert_eq!(own(&pig, "death"), Some("minecraft:entity.baby_pig.death"));
        let mut goat = MobState::new(MobKind::Goat);
        goat.screaming = true;
        assert_eq!(
            own(&goat, "ambient"),
            Some("minecraft:entity.goat.screaming.ambient")
        );
    }

    #[test]
    fn a_zombie_groans_now_and_then_and_steps_while_walking() {
        let mut rng = Rng::new(3);
        let mut state = MobState::new(MobKind::Zombie);
        let calls = (0..2000)
            .filter_map(|_| tick_ambient(&mut state, &mut rng, false, false))
            .count();
        assert!((5..30).contains(&calls), "{calls} calls in 100 seconds");
        let stone = ferrite_data::blocks::default_state("stone").unwrap();
        let steps = (0..100)
            .filter_map(|_| tick_step(&mut state, &mut rng, 0.1, Some(stone), false))
            .collect::<Vec<_>>();
        assert!((5..=6).contains(&steps.len()), "ten blocks are six steps");
        assert_eq!(steps[0].sound, "minecraft:entity.zombie.step");
        assert!(tick_step(&mut state, &mut rng, 5.0, None, false).is_none());
    }
}
