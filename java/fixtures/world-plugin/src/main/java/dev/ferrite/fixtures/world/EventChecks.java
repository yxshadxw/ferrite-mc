package dev.ferrite.fixtures.world;

import io.papermc.paper.event.player.AsyncChatEvent;
import java.util.Locale;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer;
import org.bukkit.Bukkit;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.event.Event;
import org.bukkit.event.EventHandler;
import org.bukkit.event.Listener;
import org.bukkit.event.block.BlockBreakEvent;
import org.bukkit.event.block.BlockDamageEvent;
import org.bukkit.event.block.BlockDropItemEvent;
import org.bukkit.event.block.BlockPlaceEvent;
import org.bukkit.event.entity.FoodLevelChangeEvent;
import org.bukkit.event.entity.PlayerDeathEvent;
import org.bukkit.event.player.PlayerCommandPreprocessEvent;
import org.bukkit.event.player.PlayerDropItemEvent;
import org.bukkit.event.player.PlayerGameModeChangeEvent;
import org.bukkit.event.player.PlayerInteractEntityEvent;
import org.bukkit.event.player.PlayerInteractEvent;
import org.bukkit.event.player.PlayerItemHeldEvent;
import org.bukkit.event.player.PlayerMoveEvent;
import org.bukkit.event.player.PlayerRespawnEvent;
import org.bukkit.event.player.PlayerSwapHandItemsEvent;
import org.bukkit.event.player.PlayerTeleportEvent;
import org.bukkit.event.player.PlayerToggleSneakEvent;
import org.bukkit.inventory.ItemStack;

/** Says what it hears, and changes or cancels what the test does with certain blocks and items. */
final class EventChecks implements Listener {

    private final WorldPlugin plugin;

    EventChecks(WorldPlugin plugin) {
        this.plugin = plugin;
    }

    void register() {
        plugin.check("listen", () -> Bukkit.getPluginManager().registerEvents(this, plugin));
    }

    private void heard(Event event, Object... details) {
        plugin.heard(event, details);
    }

    @EventHandler
    void on(BlockDamageEvent event) {
        heard(event, event.getBlock().getType());
    }

    @EventHandler
    void on(BlockBreakEvent event) {
        heard(event, event.getBlock().getType(), event.getExpToDrop());
        if (event.getBlock().getType() == Material.SLIME_BLOCK) {
            event.setCancelled(true);
        }
        if (event.getBlock().getType() == Material.HONEY_BLOCK) {
            event.setDropItems(false);
            event.setExpToDrop(7);
        }
    }

    @EventHandler
    void on(BlockDropItemEvent event) {
        ItemStack first = event.getItems().get(0).getItemStack();
        heard(event, event.getBlockState().getType(), first.getType(), first.getAmount());
        if (first.getType() == Material.SHORT_GRASS || first.getType() == Material.REDSTONE) {
            event.getItems().get(0).setItemStack(new ItemStack(Material.GOLD_NUGGET, 5));
        }
    }

    @EventHandler
    void on(BlockPlaceEvent event) {
        heard(event, event.getBlock().getType(), event.getBlockReplacedState().getType());
        if (event.getBlock().getType() == Material.SPONGE) {
            event.setCancelled(true);
        }
    }

    @EventHandler
    void on(PlayerInteractEvent event) {
        heard(event, event.getAction(), event.getClickedBlock() == null ? "-" : event.getClickedBlock().getType(),
                event.getMaterial());
        if (event.getClickedBlock() != null && event.getClickedBlock().getType() == Material.LEVER) {
            event.setUseInteractedBlock(Event.Result.DENY);
        }
    }

    @EventHandler
    void on(PlayerInteractEntityEvent event) {
        heard(event, event.getRightClicked().getType(), event.getHand());
    }

    @EventHandler
    void on(PlayerDropItemEvent event) {
        ItemStack stack = event.getItemDrop().getItemStack();
        heard(event, stack.getType(), stack.getAmount());
        if (stack.getType() == Material.DIRT) {
            event.setCancelled(true);
        }
        if (stack.getType() == Material.STONE) {
            event.getItemDrop().setItemStack(new ItemStack(Material.DIAMOND, 2));
        }
    }

    @EventHandler
    void on(PlayerSwapHandItemsEvent event) {
        heard(event, event.getMainHandItem().getType(), event.getOffHandItem().getType());
        event.setOffHandItem(new ItemStack(Material.SHIELD));
    }

    @EventHandler
    void on(PlayerItemHeldEvent event) {
        heard(event, event.getPreviousSlot(), event.getNewSlot());
        event.setCancelled(event.getNewSlot() == 8);
    }

    @EventHandler
    void on(PlayerToggleSneakEvent event) {
        heard(event, event.isSneaking());
    }

    @EventHandler
    void on(PlayerMoveEvent event) {
        heard(event, event.getTo().getBlockX(), event.getTo().getBlockY(), event.getTo().getBlockZ());
        if (event.getTo().getBlockX() == 11) {
            event.setCancelled(true);
        }
    }

    @EventHandler
    void on(PlayerTeleportEvent event) {
        heard(event, event.getCause(), event.getTo().getBlockY());
        if (event.getTo().getBlockY() == 150) {
            event.setCancelled(true);
        }
        if (event.getTo().getBlockY() == 160) {
            event.setTo(new Location(event.getTo().getWorld(), 8.5, 101, 8.5));
        }
    }

    @EventHandler
    void on(PlayerGameModeChangeEvent event) {
        heard(event, event.getNewGameMode(), event.getCause());
    }

    @EventHandler
    void on(FoodLevelChangeEvent event) {
        heard(event, event.getFoodLevel());
    }

    @EventHandler
    void on(AsyncChatEvent event) {
        String text = PlainTextComponentSerializer.plainText().serialize(event.message());
        heard(event, text);
        if (text.startsWith("secret")) {
            event.setCancelled(true);
        }
        if (text.startsWith("loud")) {
            event.message(Component.text(text.toUpperCase(Locale.ROOT)));
        }
        if (text.startsWith("fancy")) {
            event.renderer((source, name, message, viewer) ->
                    Component.text("[Fan] ").append(name).append(Component.text(": ")).append(message));
        }
    }

    @EventHandler
    void on(PlayerCommandPreprocessEvent event) {
        heard(event, event.getMessage());
        if (event.getMessage().startsWith("/forbidden")) {
            event.setCancelled(true);
        }
        if (event.getMessage().startsWith("/shortcut")) {
            event.setMessage("/check shortcut");
        }
    }

    @EventHandler
    void on(PlayerDeathEvent event) {
        heard(event, event.getDrops().size(), event.getEntity().getName());
        event.deathMessage(Component.text("The bot is no more"));
        event.setKeepInventory(true);
        event.getDrops().clear();
        event.setDroppedExp(0);
    }

    @EventHandler
    void on(PlayerRespawnEvent event) {
        heard(event, event.isBedSpawn());
        event.setRespawnLocation(new Location(event.getPlayer().getWorld(), 2.5, 101, 2.5));
    }
}
