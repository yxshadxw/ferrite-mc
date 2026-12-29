//! Status effects had numeric ids until 1.20.2.
use super::value::*;
use ferrite_nbt::Compound;

const NAMES: [&str; 33] = [
    "speed",
    "slowness",
    "haste",
    "mining_fatigue",
    "strength",
    "instant_health",
    "instant_damage",
    "jump_boost",
    "nausea",
    "regeneration",
    "resistance",
    "fire_resistance",
    "water_breathing",
    "invisibility",
    "blindness",
    "night_vision",
    "hunger",
    "weakness",
    "poison",
    "wither",
    "health_boost",
    "absorption",
    "saturation",
    "glowing",
    "levitation",
    "luck",
    "unluck",
    "slow_falling",
    "conduit_power",
    "dolphins_grace",
    "bad_omen",
    "hero_of_the_village",
    "darkness",
];
pub fn name(id: i32) -> Option<&'static str> {
    NAMES
        .get(usize::try_from(id).ok()?.checked_sub(1)?)
        .copied()
}
pub fn effect(c: &mut Compound, v: i32) {
    if v >= 3578 {
        return;
    }
    if let Some(n) = get_int(c, "Id") {
        c.shift_remove("Id");
        if let Some(name) = name(n) {
            c.insert("id".into(), minecraft(name).into());
        }
    }
    renames(
        c,
        &[
            ("Duration", "duration"),
            ("Amplifier", "amplifier"),
            ("Ambient", "ambient"),
            ("ShowParticles", "show_particles"),
            ("ShowIcon", "show_icon"),
            ("HiddenEffect", "hidden_effect"),
        ],
    );
    if let Some(h) = compound_mut(c, "hidden_effect") {
        effect(h, v);
    }
}
