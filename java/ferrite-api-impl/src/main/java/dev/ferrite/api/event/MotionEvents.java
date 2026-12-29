package dev.ferrite.api.event;

import static dev.ferrite.api.event.FerriteEvents.on;

import dev.ferrite.host.EventResult;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import org.bukkit.Material;
import org.bukkit.block.Block;
import org.bukkit.entity.AbstractArrow;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Item;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.Player;
import org.bukkit.entity.Projectile;
import org.bukkit.entity.ThrownPotion;
import org.bukkit.event.entity.EntityPickupItemEvent;
import org.bukkit.event.entity.EntityShootBowEvent;
import org.bukkit.event.entity.EntitySpawnEvent;
import org.bukkit.event.entity.EntityTargetEvent;
import org.bukkit.event.entity.EntityTargetEvent.TargetReason;
import org.bukkit.event.entity.EntityTargetLivingEntityEvent;
import org.bukkit.event.entity.ItemSpawnEvent;
import org.bukkit.event.entity.PotionSplashEvent;
import org.bukkit.event.entity.ProjectileHitEvent;
import org.bukkit.event.entity.ProjectileLaunchEvent;
import org.bukkit.event.player.PlayerAttemptPickupItemEvent;
import org.bukkit.event.player.PlayerPickupItemEvent;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;

/** Events about entities that arrive, fly into something, pick up items or look for a target. */
final class MotionEvents {
    private MotionEvents() {}

    /** The fastest arrow of a bow, in blocks a tick. */
    private static final double FULL_FORCE = 3;

    @SuppressWarnings("deprecation")
    static void register() {
        on("item_spawn", (runtime, data) -> {
            Entity entity = data.coming("entity");
            return entity instanceof Item item
                    ? Answer.to(new ItemSpawnEvent(item)).comes("entity", item).done()
                    : EventResult.pass();
        }, ItemSpawnEvent.class);

        on("entity_spawn", (runtime, data) -> {
            Entity entity = data.coming("entity");
            return entity == null
                    ? EventResult.pass()
                    : Answer.to(new EntitySpawnEvent(entity)).comes("entity", entity).done();
        }, EntitySpawnEvent.class);

        on("projectile_launch", (runtime, data) -> {
            Entity entity = data.coming("entity");
            if (entity == null) {
                return EventResult.pass();
            }
            boolean shot = !(entity instanceof AbstractArrow) || shoots(entity, data);
            if (!shot) {
                return EventResult.cancel();
            }
            return Answer.to(new ProjectileLaunchEvent(entity)).comes("entity", entity).done();
        }, ProjectileLaunchEvent.class, EntityShootBowEvent.class);

        on("projectile_hit", (runtime, data) -> {
            Block block = data.at("block");
            return data.described("projectile") instanceof Projectile projectile
                    ? Answer.to(new ProjectileHitEvent(
                                    projectile,
                                    data.described("entity"),
                                    block,
                                    data.has("face") ? data.face() : null))
                            .done()
                    : EventResult.pass();
        }, ProjectileHitEvent.class);

        on("entity_pickup_item", (runtime, data) -> {
            if (!(data.described("item") instanceof Item item)
                    || !(data.described("entity") instanceof LivingEntity taker)) {
                return EventResult.pass();
            }
            int left = data.whole("left");
            if (taker instanceof Player player) {
                Answer attempt = Answer.to(new PlayerAttemptPickupItemEvent(player, item, left));
                if (attempt.cancelled() || Answer.to(new PlayerPickupItemEvent(player, item, left)).cancelled()) {
                    return EventResult.cancel();
                }
            }
            return Answer.to(new EntityPickupItemEvent(taker, item, left)).done();
        }, EntityPickupItemEvent.class, PlayerPickupItemEvent.class, PlayerAttemptPickupItemEvent.class);

        on("entity_target", (runtime, data) -> {
            Entity entity = data.described("entity");
            if (entity == null) {
                return EventResult.pass();
            }
            LivingEntity target = data.described("target") instanceof LivingEntity living ? living : null;
            TargetReason reason = data.constant("reason", TargetReason.class, TargetReason.UNKNOWN);
            EntityTargetEvent event = new EntityTargetLivingEntityEvent(entity, target, reason);
            return Answer.to(event).value("target", id(target), id(event.getTarget())).done();
        }, EntityTargetEvent.class, EntityTargetLivingEntityEvent.class);

        on("potion_splash", (runtime, data) -> {
            if (!(data.described("entity") instanceof ThrownPotion potion)) {
                return EventResult.pass();
            }
            Map<LivingEntity, Double> affected = new HashMap<>();
            for (EventData one : data.inners("affected")) {
                if (one.described("entity") instanceof LivingEntity living) {
                    affected.put(living, one.number("intensity"));
                }
            }
            List<LivingEntity> wet = List.copyOf(affected.keySet());
            Map<String, Object> before = intensities(wet, affected);
            PotionSplashEvent event = new PotionSplashEvent(potion, null, null, null, affected);
            Answer answer = Answer.to(event);
            Map<LivingEntity, Double> now = new HashMap<>();
            wet.forEach(living -> now.put(living, event.getIntensity(living)));
            return answer.value("affected", before, intensities(wet, now)).done();
        }, PotionSplashEvent.class);
    }

    private static String id(Entity entity) {
        return entity == null ? null : entity.getUniqueId().toString();
    }

    private static Map<String, Object> intensities(List<LivingEntity> wet, Map<LivingEntity, Double> by) {
        Map<String, Object> all = new HashMap<>();
        wet.forEach(living -> all.put(id(living), by.get(living)));
        return all;
    }

    /** Whether the bow of the archer may shoot this arrow. */
    private static boolean shoots(Entity arrow, EventData data) {
        ItemStack bow = data.item("bow");
        if ((bow.getType() != Material.BOW && bow.getType() != Material.CROSSBOW)
                || !(data.described("shooter") instanceof LivingEntity archer)) {
            return true;
        }
        float force = (float) Math.min(1, data.number("speed") / FULL_FORCE);
        ItemStack ammunition = ((AbstractArrow) arrow).getItemStack();
        return !Answer.to(new EntityShootBowEvent(
                        archer, bow, ammunition, arrow, EquipmentSlot.HAND, force, true))
                .cancelled();
    }
}
