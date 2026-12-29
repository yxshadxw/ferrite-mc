package dev.ferrite.fixtures.world;

import java.util.stream.Collectors;
import org.bukkit.Bukkit;
import org.bukkit.Material;
import org.bukkit.entity.Entity;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Player;
import org.bukkit.event.EventHandler;
import org.bukkit.event.Listener;
import org.bukkit.event.entity.EntityPickupItemEvent;
import org.bukkit.event.entity.EntityShootBowEvent;
import org.bukkit.event.entity.EntityTargetEvent;
import org.bukkit.event.entity.ItemSpawnEvent;
import org.bukkit.event.entity.PotionSplashEvent;
import org.bukkit.event.entity.ProjectileHitEvent;
import org.bukkit.event.entity.ProjectileLaunchEvent;
import org.bukkit.inventory.ItemStack;

/** Changes what entities fly into, pick up and look for. */
final class MotionChecks implements Listener {

    private final WorldPlugin plugin;

    MotionChecks(WorldPlugin plugin) {
        this.plugin = plugin;
    }

    void register() {
        plugin.check("motion", () -> Bukkit.getPluginManager().registerEvents(this, plugin));
    }

    private static String name(Entity entity) {
        return entity == null ? "-" : entity.getType().name();
    }

    @EventHandler
    void on(ItemSpawnEvent event) {
        Material type = event.getEntity().getItemStack().getType();
        plugin.heard(event, type);
        if (type == Material.COBBLESTONE) {
            event.setCancelled(true);
        }
        if (type == Material.CHEST) {
            event.getEntity().setItemStack(new ItemStack(Material.DIAMOND, 5));
        }
    }

    @EventHandler
    void on(EntityShootBowEvent event) {
        plugin.heard(event, name(event.getEntity()), event.getBow().getType(), name(event.getProjectile()));
    }

    @EventHandler
    void on(ProjectileLaunchEvent event) {
        String shooter = event.getEntity().getShooter() instanceof Entity entity ? name(entity) : "-";
        plugin.heard(event, name(event.getEntity()), shooter);
        event.setCancelled(event.getEntityType() == EntityType.EGG);
    }

    @EventHandler
    void on(ProjectileHitEvent event) {
        if (event instanceof PotionSplashEvent) {
            return;
        }
        plugin.heard(event, name(event.getEntity()), name(event.getHitEntity()),
                event.getHitBlock() == null ? "-" : event.getHitBlock().getType() + "/" + event.getHitBlockFace());
        event.setCancelled(event.getHitEntity() != null && event.getHitEntity().getType() == EntityType.PIG);
    }

    @EventHandler
    void on(EntityPickupItemEvent event) {
        plugin.heard(event, name(event.getEntity()), event.getItem().getItemStack().getType(), event.getRemaining());
        event.setCancelled(event.getItem().getItemStack().getType() == Material.DIRT);
    }

    @EventHandler
    void on(EntityTargetEvent event) {
        plugin.heard(event, name(event.getEntity()), name(event.getTarget()), event.getReason());
        event.setCancelled(event.getEntityType() == EntityType.HUSK && event.getTarget() instanceof Player);
    }

    @EventHandler
    void on(PotionSplashEvent event) {
        plugin.heard(event, event.getAffectedEntities().stream().map(MotionChecks::name).sorted()
                .collect(Collectors.joining(",")), event.getPotion().getEffects().size());
        event.getAffectedEntities().stream()
                .filter(entity -> entity.getType() == EntityType.COW)
                .toList()
                .forEach(entity -> event.setIntensity(entity, 0));
    }
}
