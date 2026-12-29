package dev.ferrite.api.event;

import static dev.ferrite.api.event.FerriteEvents.on;

import dev.ferrite.host.EventResult;
import java.util.ArrayList;
import java.util.List;
import net.kyori.adventure.text.Component;
import org.bukkit.damage.DamageSource;
import org.bukkit.entity.Entity;
import org.bukkit.entity.LivingEntity;
import org.bukkit.event.entity.CreatureSpawnEvent;
import org.bukkit.event.entity.EntityChangeBlockEvent;
import org.bukkit.event.entity.EntityDamageByBlockEvent;
import org.bukkit.event.entity.EntityDamageByEntityEvent;
import org.bukkit.event.entity.EntityDamageEvent;
import org.bukkit.event.entity.EntityDeathEvent;
import org.bukkit.event.entity.EntitySpawnEvent;
import org.bukkit.event.entity.PlayerDeathEvent;
import org.bukkit.inventory.ItemStack;

/** Events about what happens to entities. */
final class EntityEvents {
    private EntityEvents() {}

    static void register() {
        on("mob_spawn", (runtime, data) -> {
            if (!(data.coming("entity") instanceof LivingEntity mob)) {
                return EventResult.pass();
            }
            CreatureSpawnEvent.SpawnReason reason = data.constant(
                    "reason", CreatureSpawnEvent.SpawnReason.class, CreatureSpawnEvent.SpawnReason.DEFAULT);
            return Answer.to(new CreatureSpawnEvent(mob, reason)).comes("entity", mob).done();
        }, CreatureSpawnEvent.class, EntitySpawnEvent.class);

        on("entity_change_block", (runtime, data) -> {
            Entity entity = data.described("entity");
            return entity == null
                    ? EventResult.pass()
                    : Answer.to(new EntityChangeBlockEvent(
                                    entity, data.block(), BlockEvents.named(data.text("to_material"))))
                            .done();
        }, EntityChangeBlockEvent.class);

        on("entity_damage", (runtime, data) -> {
            Entity entity = data.described("entity");
            if (entity == null) {
                return EventResult.pass();
            }
            double amount = data.number("amount");
            EntityDamageEvent event = Damage.event(data, entity, amount, data.number("final"));
            Answer answer = Answer.to(event);
            if (!answer.cancelled()) {
                entity.setLastDamageCause(event);
            }
            return answer.value("amount", amount, event.getDamage()).done();
        }, EntityDamageEvent.class, EntityDamageByEntityEvent.class, EntityDamageByBlockEvent.class);

        on("entity_died", (runtime, data) -> {
            if (!(data.described("entity") instanceof LivingEntity dead)) {
                return EventResult.pass();
            }
            List<ItemStack> drops = data.items("drops");
            int experience = data.whole("exp");
            EntityDeathEvent event = new EntityDeathEvent(
                    dead, Damage.source(data), new ArrayList<>(drops), experience);
            event.setReviveHealth(Math.max(1, Damage.maxHealth(dead)));
            return Answer.to(event)
                    .items("drops", drops, event.getDrops())
                    .value("exp", experience, event.getDroppedExp())
                    .say("health", event.getReviveHealth())
                    .done();
        }, EntityDeathEvent.class);

        PlayerEvents.of("player_death", (player, data) -> {
            boolean kept = data.flag("keep_inventory");
            int experience = data.whole("dropped_exp");
            Component message = Answer.component(data.text("message"));
            List<ItemStack> drops = data.items("drops");
            DamageSource source =
                    Damage.source(Damage.cause(data), data.entity("by"), data.entity("direct"));
            PlayerDeathEvent event =
                    new PlayerDeathEvent(player, source, new ArrayList<>(drops), experience, message, true);
            event.setKeepInventory(kept);
            event.setKeepLevel(kept);
            Answer answer = Answer.to(event);
            return answer
                    .value("keep_inventory", kept, event.getKeepInventory())
                    .value("keep_level", kept, event.getKeepLevel())
                    .value("dropped_exp", experience, event.shouldDropExperience() ? event.getDroppedExp() : 0)
                    .value("new_level", 0, event.getNewLevel())
                    .items("drops", drops, event.getDrops())
                    .message("message", message, event.getShowDeathMessages() ? event.deathMessage() : null);
        }, PlayerDeathEvent.class, EntityDeathEvent.class);
    }
}
