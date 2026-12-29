package dev.ferrite.fixtures.world;

import java.util.stream.Collectors;
import org.bukkit.Bukkit;
import org.bukkit.Material;
import org.bukkit.block.Block;
import org.bukkit.entity.EntityType;
import org.bukkit.event.EventHandler;
import org.bukkit.event.Listener;
import org.bukkit.event.block.BlockExplodeEvent;
import org.bukkit.event.entity.EntityDamageByEntityEvent;
import org.bukkit.event.entity.EntityDamageEvent;
import org.bukkit.event.entity.EntityDeathEvent;
import org.bukkit.event.entity.EntityExplodeEvent;
import org.bukkit.event.entity.PlayerDeathEvent;
import org.bukkit.inventory.ItemStack;

/** Changes hits, deaths and explosions by the kind of what they happen to. */
final class CombatChecks implements Listener {

    private final WorldPlugin plugin;

    CombatChecks(WorldPlugin plugin) {
        this.plugin = plugin;
    }

    void register() {
        plugin.check("combat", () -> Bukkit.getPluginManager().registerEvents(this, plugin));
        for (EntityType type : new EntityType[] {EntityType.COW, EntityType.PIG}) {
            String name = type.getKey().getKey();
            plugin.check("id-" + name, () -> Bukkit.getWorld("world").getEntities().stream()
                    .filter(entity -> entity.getType() == type)
                    .forEach(entity ->
                            plugin.getLogger().info("id of " + name + ": " + entity.getEntityId() + ".")));
        }
        plugin.check("explode", () ->
                Bukkit.getWorld("world").createExplosion(4.5, 102, 4.5, 4, false, true));
    }

    @EventHandler
    void on(EntityDamageEvent event) {
        String by = "-";
        if (event instanceof EntityDamageByEntityEvent hit) {
            by = hit.getDamager().getType() + "/" + hit.getDamageSource().getCausingEntity().getType();
        }
        plugin.heard(event, event.getEntityType(), event.getCause(), by);
        switch (event.getEntityType()) {
            case COW -> event.setDamage(3);
            case PIG -> event.setCancelled(true);
            case PLAYER -> event.setDamage(event.getDamage() / 100);
            default -> { }
        }
    }

    @EventHandler
    void on(EntityDeathEvent event) {
        if (event instanceof PlayerDeathEvent) {
            return;
        }
        String drops = event.getDrops().stream()
                .map(item -> item.getType().name())
                .filter(name -> !name.endsWith("MUTTON"))
                .collect(Collectors.joining(","));
        plugin.heard(event, event.getEntityType(), drops,
                event.getEntity().getKiller() == null ? "-" : event.getEntity().getKiller().getName());
        if (event.getEntityType() == EntityType.SHEEP) {
            event.getDrops().clear();
            event.getDrops().add(new ItemStack(Material.DIAMOND, 3));
            event.setDroppedExp(0);
        }
        if (event.getEntityType() == EntityType.CHICKEN) {
            event.setCancelled(true);
            event.setReviveHealth(2);
        }
    }

    @EventHandler
    void on(EntityExplodeEvent event) {
        plugin.heard(event, event.getEntityType(), glass(event.blockList()));
        event.blockList().removeIf(block -> block.getType() == Material.GLASS);
        event.setYield(0);
    }

    @EventHandler
    void on(BlockExplodeEvent event) {
        plugin.heard(event, glass(event.blockList()));
        event.setCancelled(true);
    }

    private static long glass(java.util.List<Block> blocks) {
        return blocks.stream().filter(block -> block.getType() == Material.GLASS).count();
    }
}
