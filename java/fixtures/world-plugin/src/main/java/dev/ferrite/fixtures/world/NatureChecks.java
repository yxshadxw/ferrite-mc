package dev.ferrite.fixtures.world;

import org.bukkit.Bukkit;
import org.bukkit.Material;
import org.bukkit.Tag;
import org.bukkit.block.Block;
import org.bukkit.event.EventHandler;
import org.bukkit.event.Listener;
import org.bukkit.event.block.BlockBurnEvent;
import org.bukkit.event.block.BlockDispenseEvent;
import org.bukkit.event.block.BlockFadeEvent;
import org.bukkit.event.block.BlockFormEvent;
import org.bukkit.event.block.BlockFromToEvent;
import org.bukkit.event.block.BlockGrowEvent;
import org.bukkit.event.block.BlockIgniteEvent;
import org.bukkit.event.block.BlockPistonEvent;
import org.bukkit.event.block.BlockPistonExtendEvent;
import org.bukkit.event.block.BlockPistonRetractEvent;
import org.bukkit.event.block.BlockSpreadEvent;
import org.bukkit.event.block.LeavesDecayEvent;
import org.bukkit.event.world.StructureGrowEvent;
import org.bukkit.inventory.ItemStack;

/** Changes what blocks do by themselves. A block over gold is left alone, one over diamond is changed. */
final class NatureChecks implements Listener {

    private final WorldPlugin plugin;

    NatureChecks(WorldPlugin plugin) {
        this.plugin = plugin;
    }

    void register() {
        plugin.check("nature", () -> Bukkit.getPluginManager().registerEvents(this, plugin));
    }

    private static boolean over(Block block, Material floor) {
        for (int down = 1; down <= 3; down++) {
            if (block.getRelative(0, -down, 0).getType() == floor) {
                return true;
            }
        }
        return false;
    }

    @EventHandler
    void on(BlockGrowEvent event) {
        if (event instanceof BlockFormEvent) {
            return;
        }
        plugin.heard(event, event.getBlock().getType(), event.getNewState().getType());
        event.setCancelled(over(event.getBlock(), Material.GOLD_BLOCK));
        if (over(event.getBlock(), Material.DIAMOND_BLOCK)) {
            event.getNewState().setType(Material.EMERALD_BLOCK);
        }
    }

    @EventHandler
    void on(BlockFormEvent event) {
        if (event instanceof BlockSpreadEvent) {
            return;
        }
        plugin.heard(event, event.getBlock().getType(), event.getNewState().getType());
        event.setCancelled(over(event.getBlock(), Material.GOLD_BLOCK));
        if (over(event.getBlock(), Material.DIAMOND_BLOCK)) {
            event.getNewState().setType(Material.EMERALD_BLOCK);
        }
    }

    @EventHandler
    void on(BlockSpreadEvent event) {
        plugin.heard(event, event.getSource().getType(), event.getNewState().getType());
        event.setCancelled(over(event.getBlock(), Material.GOLD_BLOCK));
    }

    @EventHandler
    void on(BlockFadeEvent event) {
        plugin.heard(event, event.getBlock().getType(), event.getNewState().getType());
        event.setCancelled(over(event.getBlock(), Material.GOLD_BLOCK));
    }

    @EventHandler
    void on(LeavesDecayEvent event) {
        plugin.heard(event, event.getBlock().getType());
        event.setCancelled(over(event.getBlock(), Material.GOLD_BLOCK));
    }

    @EventHandler
    void on(BlockBurnEvent event) {
        plugin.heard(event, event.getBlock().getType(), event.getIgnitingBlock().getType());
        event.setCancelled(true);
    }

    @EventHandler
    void on(BlockIgniteEvent event) {
        plugin.heard(event, event.getCause(), event.getPlayer() == null ? "-" : event.getPlayer().getName());
        event.setCancelled(over(event.getBlock(), Material.GOLD_BLOCK));
    }

    @EventHandler
    void on(BlockFromToEvent event) {
        plugin.heard(event, event.getBlock().getType(), event.getFace());
        event.setCancelled(over(event.getToBlock(), Material.GOLD_BLOCK));
    }

    @EventHandler
    void on(BlockPistonExtendEvent event) {
        piston(event, event.getBlocks().size());
    }

    @EventHandler
    void on(BlockPistonRetractEvent event) {
        piston(event, event.getBlocks().size());
    }

    private void piston(BlockPistonEvent event, int moved) {
        plugin.heard(event, event.isSticky(), event.getDirection(), moved);
        event.setCancelled(over(event.getBlock(), Material.GOLD_BLOCK));
    }

    @EventHandler
    void on(BlockDispenseEvent event) {
        plugin.heard(event, event.getItem().getType());
        event.setCancelled(over(event.getBlock(), Material.GOLD_BLOCK));
        if (over(event.getBlock(), Material.DIAMOND_BLOCK)) {
            event.setItem(new ItemStack(Material.EMERALD, 2));
        }
    }

    @EventHandler
    void on(StructureGrowEvent event) {
        plugin.heard(event, event.getSpecies());
        event.setCancelled(over(event.getLocation().getBlock(), Material.GOLD_BLOCK));
        event.getBlocks().removeIf(block -> Tag.LEAVES.isTagged(block.getType()));
    }
}
