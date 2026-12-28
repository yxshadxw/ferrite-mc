package dev.ferrite.api.event;

import com.google.common.base.Function;
import java.util.EnumMap;
import java.util.Map;
import java.util.Set;
import org.bukkit.attribute.Attribute;
import org.bukkit.attribute.AttributeInstance;
import org.bukkit.damage.DamageSource;
import org.bukkit.damage.DamageType;
import org.bukkit.entity.Entity;
import org.bukkit.entity.LivingEntity;
import org.bukkit.event.entity.EntityDamageByBlockEvent;
import org.bukkit.event.entity.EntityDamageByEntityEvent;
import org.bukkit.event.entity.EntityDamageEvent;
import org.bukkit.event.entity.EntityDamageEvent.DamageCause;
import org.bukkit.event.entity.EntityDamageEvent.DamageModifier;

/** The type of damage behind each cause the server names. */
final class Damage {
    private Damage() {}

    private static final Set<DamageCause> BY_BLOCKS = Set.of(
            DamageCause.CONTACT,
            DamageCause.LAVA,
            DamageCause.HOT_FLOOR,
            DamageCause.CAMPFIRE,
            DamageCause.BLOCK_EXPLOSION,
            DamageCause.VOID);

    private static final Map<String, DamageType> TYPES = Map.ofEntries(
            Map.entry("FALL", DamageType.FALL),
            Map.entry("DROWNING", DamageType.DROWN),
            Map.entry("LAVA", DamageType.LAVA),
            Map.entry("FIRE", DamageType.IN_FIRE),
            Map.entry("FIRE_TICK", DamageType.ON_FIRE),
            Map.entry("VOID", DamageType.OUT_OF_WORLD),
            Map.entry("STARVATION", DamageType.STARVE),
            Map.entry("MAGIC", DamageType.MAGIC),
            Map.entry("WITHER", DamageType.WITHER),
            Map.entry("SONIC_BOOM", DamageType.SONIC_BOOM),
            Map.entry("ENTITY_EXPLOSION", DamageType.PLAYER_EXPLOSION),
            Map.entry("BLOCK_EXPLOSION", DamageType.EXPLOSION),
            Map.entry("ENTITY_ATTACK", DamageType.MOB_ATTACK),
            Map.entry("ENTITY_SWEEP_ATTACK", DamageType.PLAYER_ATTACK),
            Map.entry("PROJECTILE", DamageType.ARROW),
            Map.entry("FREEZE", DamageType.FREEZE),
            Map.entry("SUFFOCATION", DamageType.IN_WALL),
            Map.entry("WORLD_BORDER", DamageType.OUTSIDE_BORDER),
            Map.entry("CONTACT", DamageType.CACTUS),
            Map.entry("HOT_FLOOR", DamageType.HOT_FLOOR),
            Map.entry("FALLING_BLOCK", DamageType.FALLING_BLOCK),
            Map.entry("LIGHTNING", DamageType.LIGHTNING_BOLT),
            Map.entry("THORNS", DamageType.THORNS),
            Map.entry("POISON", DamageType.MAGIC),
            Map.entry("CRAMMING", DamageType.CRAMMING),
            Map.entry("DRYOUT", DamageType.DRY_OUT),
            Map.entry("FLY_INTO_WALL", DamageType.FLY_INTO_WALL),
            Map.entry("KILL", DamageType.GENERIC_KILL));

    static DamageCause cause(EventData data) {
        return data.constant("cause", DamageCause.class, DamageCause.CUSTOM);
    }

    static DamageSource source(EventData data) {
        return source(cause(data), data.described("by"), data.described("direct"));
    }

    /** The hit, by whatever dealt it; {@code left} is what armor and effects leave of it. */
    @SuppressWarnings("deprecation")
    static EntityDamageEvent event(EventData data, Entity hurt, double amount, double left) {
        DamageCause cause = cause(data);
        Entity by = data.described("by");
        Entity direct = data.described("direct");
        DamageSource source = source(cause, by, direct);
        Map<DamageModifier, Double> parts = new EnumMap<>(DamageModifier.class);
        parts.put(DamageModifier.BASE, amount);
        parts.put(DamageModifier.ARMOR, left - amount);
        double softened = amount == 0 ? 0 : (left - amount) / amount;
        Map<DamageModifier, Function<Double, Double>> scale = new EnumMap<>(DamageModifier.class);
        scale.put(DamageModifier.BASE, value -> -0.0);
        scale.put(DamageModifier.ARMOR, value -> value * softened);
        Entity damager = direct != null ? direct : by;
        if (damager != null) {
            return new EntityDamageByEntityEvent(damager, hurt, cause, source, parts, scale);
        }
        return BY_BLOCKS.contains(cause)
                ? new EntityDamageByBlockEvent(null, null, hurt, cause, source, parts, scale)
                : new EntityDamageEvent(hurt, cause, source, parts, scale);
    }

    static double maxHealth(LivingEntity entity) {
        AttributeInstance most = entity.getAttribute(Attribute.MAX_HEALTH);
        return most == null ? 1 : most.getValue();
    }

    /** What hurt someone: {@code by} did it, with {@code direct} when that is something else. */
    static DamageSource source(DamageCause cause, Entity by, Entity direct) {
        DamageType type = cause == DamageCause.ENTITY_ATTACK && by instanceof org.bukkit.entity.Player
                ? DamageType.PLAYER_ATTACK
                : TYPES.getOrDefault(cause.name(), DamageType.GENERIC);
        DamageSource.Builder source = DamageSource.builder(type);
        if (by != null) {
            source.withCausingEntity(by);
        }
        if (direct != null || by != null) {
            source.withDirectEntity(direct != null ? direct : by);
        }
        return source.build();
    }
}
