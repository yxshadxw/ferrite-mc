package dev.ferrite.api.server;

import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.stream.Collectors;
import org.bukkit.NamespacedKey;
import org.bukkit.Registry;
import org.bukkit.potion.PotionEffect;
import org.bukkit.potion.PotionEffectType;
import org.bukkit.potion.PotionType;

/** What the potions do, which the game does not write to its generated data. */
record FerritePotions(String name, List<String> saved) implements PotionType.InternalPotionData {

    /** A potion a line: its name, then effect, ticks and amplifier of each effect. */
    private static final String POTIONS = """
            water
            mundane
            thick
            awkward
            night_vision night_vision 3600 0
            long_night_vision night_vision 9600 0
            invisibility invisibility 3600 0
            long_invisibility invisibility 9600 0
            leaping jump_boost 3600 0
            long_leaping jump_boost 9600 0
            strong_leaping jump_boost 1800 1
            fire_resistance fire_resistance 3600 0
            long_fire_resistance fire_resistance 9600 0
            swiftness speed 3600 0
            long_swiftness speed 9600 0
            strong_swiftness speed 1800 1
            slowness slowness 1800 0
            long_slowness slowness 4800 0
            strong_slowness slowness 400 3
            turtle_master slowness 400 3 resistance 400 2
            long_turtle_master slowness 800 3 resistance 800 2
            strong_turtle_master slowness 400 5 resistance 400 3
            water_breathing water_breathing 3600 0
            long_water_breathing water_breathing 9600 0
            healing instant_health 1 0
            strong_healing instant_health 1 1
            harming instant_damage 1 0
            strong_harming instant_damage 1 1
            poison poison 900 0
            long_poison poison 1800 0
            strong_poison poison 432 1
            regeneration regeneration 900 0
            long_regeneration regeneration 1800 0
            strong_regeneration regeneration 450 1
            strength strength 3600 0
            long_strength strength 9600 0
            strong_strength strength 1800 1
            weakness weakness 1800 0
            long_weakness weakness 4800 0
            luck luck 6000 0
            slow_falling slow_falling 1800 0
            long_slow_falling slow_falling 4800 0
            wind_charged wind_charged 3600 0
            weaving weaving 3600 0
            oozing oozing 3600 0
            infested infested 3600 0
            """;

    private static final Map<String, FerritePotions> BY_NAME = POTIONS.lines()
            .map(line -> List.of(line.split(" ")))
            .map(words -> new FerritePotions(words.getFirst(), words.subList(1, words.size())))
            .collect(Collectors.toMap(FerritePotions::name, potion -> potion));

    static PotionType.InternalPotionData of(NamespacedKey key) {
        FerritePotions known = BY_NAME.get(key.getKey());
        return known != null ? known : new FerritePotions(key.getKey(), List.of());
    }

    @Override
    public PotionEffectType getEffectType() {
        List<PotionEffect> effects = getPotionEffects();
        return effects.isEmpty() ? null : effects.getFirst().getType();
    }

    @Override
    public List<PotionEffect> getPotionEffects() {
        List<PotionEffect> effects = new ArrayList<>();
        for (int at = 0; at < this.saved.size(); at += 3) {
            effects.add(new PotionEffect(
                    Registry.MOB_EFFECT.getOrThrow(NamespacedKey.minecraft(this.saved.get(at))),
                    Integer.parseInt(this.saved.get(at + 1)),
                    Integer.parseInt(this.saved.get(at + 2))));
        }
        return List.copyOf(effects);
    }

    @Override
    public boolean isInstant() {
        PotionEffectType type = getEffectType();
        return type != null && type.isInstant();
    }

    @Override
    public boolean isUpgradeable() {
        return BY_NAME.containsKey("strong_" + this.name);
    }

    @Override
    public boolean isExtendable() {
        return BY_NAME.containsKey("long_" + this.name);
    }

    @Override
    public int getMaxLevel() {
        return isUpgradeable() ? 2 : 1;
    }
}
