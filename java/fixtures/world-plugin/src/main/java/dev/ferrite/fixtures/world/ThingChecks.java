package dev.ferrite.fixtures.world;

import java.util.stream.Collectors;
import org.bukkit.Bukkit;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.block.BlockState;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Item;
import org.bukkit.event.Cancellable;
import org.bukkit.event.Event;
import org.bukkit.event.EventHandler;
import org.bukkit.event.Listener;
import org.bukkit.event.block.Action;
import org.bukkit.event.block.BlockFertilizeEvent;
import org.bukkit.event.block.BlockMultiPlaceEvent;
import org.bukkit.event.block.BlockPlaceEvent;
import org.bukkit.event.block.EntityBlockFormEvent;
import org.bukkit.event.entity.EntityDismountEvent;
import org.bukkit.event.entity.EntityInteractEvent;
import org.bukkit.event.entity.EntityMountEvent;
import org.bukkit.event.entity.EntityPlaceEvent;
import org.bukkit.event.entity.EntityResurrectEvent;
import org.bukkit.event.entity.EntityTransformEvent;
import org.bukkit.event.entity.ItemDespawnEvent;
import org.bukkit.event.entity.LingeringPotionSplashEvent;
import org.bukkit.event.entity.SlimeSplitEvent;
import org.bukkit.event.hanging.HangingBreakByEntityEvent;
import org.bukkit.event.hanging.HangingBreakEvent;
import org.bukkit.event.hanging.HangingPlaceEvent;
import org.bukkit.event.inventory.InventoryMoveItemEvent;
import org.bukkit.event.inventory.InventoryPickupItemEvent;
import org.bukkit.event.player.PlayerAdvancementDoneEvent;
import org.bukkit.event.player.PlayerChangedMainHandEvent;
import org.bukkit.event.player.PlayerChangedWorldEvent;
import org.bukkit.event.player.PlayerEditBookEvent;
import org.bukkit.event.player.PlayerFishEvent;
import org.bukkit.event.player.PlayerInteractEvent;
import org.bukkit.event.player.PlayerLocaleChangeEvent;
import org.bukkit.event.player.PlayerPickupArrowEvent;
import org.bukkit.event.player.PlayerPortalEvent;
import org.bukkit.event.player.PlayerShearEntityEvent;
import org.bukkit.event.player.PlayerTakeLecternBookEvent;
import org.bukkit.event.server.ServerCommandEvent;
import org.bukkit.event.vehicle.VehicleDamageEvent;
import org.bukkit.event.vehicle.VehicleDestroyEvent;
import org.bukkit.event.vehicle.VehicleEnterEvent;
import org.bukkit.event.vehicle.VehicleExitEvent;
import org.bukkit.event.world.ChunkLoadEvent;
import org.bukkit.event.world.ChunkUnloadEvent;
import org.bukkit.event.world.EntitiesLoadEvent;
import org.bukkit.event.world.EntitiesUnloadEvent;
import org.bukkit.event.world.PortalCreateEvent;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.meta.BookMeta;
import org.spigotmc.event.player.PlayerSpawnLocationEvent;

/** Events about hooks, portals, hoppers and more. {@code check refuse} cancels them all. */
final class ThingChecks implements Listener {

    private final WorldPlugin plugin;
    private boolean refuses;

    ThingChecks(WorldPlugin plugin) {
        this.plugin = plugin;
    }

    void register() {
        plugin.check("things", () -> Bukkit.getPluginManager().registerEvents(this, plugin));
        plugin.check("refuse", () -> refuses = true);
        plugin.check("allow", () -> refuses = false);
        plugin.check("ids", () -> Bukkit.getWorld("world").getEntities().forEach(entity -> {
            String name = entity.getType().getKey().getKey();
            plugin.getLogger().info("id of " + name + ": " + entity.getEntityId() + ".");
        }));
    }

    private void decide(Event event, Object... details) {
        plugin.heard(event, details);
        if (refuses && event instanceof Cancellable cancellable) {
            cancellable.setCancelled(true);
        }
    }

    private static String name(Entity entity) {
        return entity == null ? "-" : entity.getType().name();
    }

    private static String name(Inventory inventory) {
        return inventory.getType().name();
    }

    @EventHandler
    void on(PlayerInteractEvent event) {
        if (event.getAction() == Action.PHYSICAL) {
            decide(event, event.getAction(), event.getClickedBlock().getType());
        }
    }

    @EventHandler
    void on(EntityInteractEvent event) {
        decide(event, name(event.getEntity()), event.getBlock().getType());
    }

    @EventHandler
    void on(InventoryMoveItemEvent event) {
        Material type = event.getItem().getType();
        decide(event, name(event.getSource()), name(event.getDestination()), type, name(event.getInitiator()));
        if (type == Material.STONE) {
            event.setItem(new ItemStack(Material.DIAMOND));
        }
    }

    @EventHandler
    void on(InventoryPickupItemEvent event) {
        decide(event, name(event.getInventory()), event.getItem().getItemStack().getType());
    }

    @EventHandler
    void on(PlayerFishEvent event) {
        String caught = event.getState() == PlayerFishEvent.State.CAUGHT_FISH ? "+" : name(event.getCaught());
        decide(event, event.getState(), caught, event.getExpToDrop() > 0);
        if (event.getCaught() instanceof Item item && event.getState() == PlayerFishEvent.State.CAUGHT_FISH) {
            item.setItemStack(new ItemStack(Material.EMERALD, 7));
            event.setExpToDrop(0);
        }
    }

    @EventHandler
    void on(PortalCreateEvent event) {
        long portal = event.getBlocks().stream()
                .filter(block -> block.getType() == Material.NETHER_PORTAL)
                .count();
        decide(event, event.getReason(), event.getWorld().getEnvironment(), portal, name(event.getEntity()));
    }

    @EventHandler
    void on(PlayerPortalEvent event) {
        decide(event, event.getCause(), event.getTo().getWorld().getEnvironment(), event.getSearchRadius());
    }

    @EventHandler
    void on(PlayerChangedWorldEvent event) {
        decide(event, event.getFrom().getName());
    }

    @EventHandler
    void on(HangingPlaceEvent event) {
        decide(event, name(event.getEntity()), event.getBlock().getType(), event.getBlockFace());
    }

    @EventHandler
    void on(HangingBreakEvent event) {
        decide(
                event,
                name(event.getEntity()),
                event.getCause(),
                event instanceof HangingBreakByEntityEvent by ? name(by.getRemover()) : "-");
    }

    @EventHandler
    void on(EntityPlaceEvent event) {
        decide(event, name(event.getEntity()), event.getBlock().getType(), event.getBlockFace());
    }

    @EventHandler
    void on(VehicleDamageEvent event) {
        decide(event, name(event.getVehicle()), name(event.getAttacker()), event.getDamage());
        event.setDamage(30);
    }

    @EventHandler
    void on(VehicleDestroyEvent event) {
        decide(event, name(event.getVehicle()), name(event.getAttacker()));
    }

    @EventHandler
    void on(EntityMountEvent event) {
        decide(event, name(event.getEntity()), name(event.getMount()));
    }

    @EventHandler
    void on(VehicleEnterEvent event) {
        plugin.heard(event, name(event.getVehicle()));
    }

    @EventHandler
    void on(EntityDismountEvent event) {
        decide(event, name(event.getEntity()), name(event.getDismounted()));
    }

    @EventHandler
    void on(VehicleExitEvent event) {
        plugin.heard(event, name(event.getVehicle()));
    }

    @EventHandler
    void on(ChunkLoadEvent event) {
        plugin.heard(event, event.getChunk().getX(), event.getChunk().getZ());
    }

    @EventHandler
    void on(ChunkUnloadEvent event) {
        plugin.heard(event, event.getChunk().getX(), event.getChunk().getZ());
    }

    @EventHandler
    void on(EntitiesLoadEvent event) {
        plugin.heard(event, event.getChunk().getX(), event.getChunk().getZ(), names(event.getEntities()));
    }

    @EventHandler
    void on(EntitiesUnloadEvent event) {
        plugin.heard(event, event.getChunk().getX(), event.getChunk().getZ(), names(event.getEntities()));
    }

    private static String names(java.util.List<Entity> entities) {
        return entities.stream().map(ThingChecks::name).collect(Collectors.joining(",", "[", "]"));
    }

    @EventHandler
    void on(BlockPlaceEvent event) {
        if (event instanceof BlockMultiPlaceEvent many) {
            plugin.heard(event, event.getBlock().getType(), many.getReplacedBlockStates().stream()
                    .map(BlockState::getY)
                    .toList());
        }
    }

    @EventHandler
    void on(BlockFertilizeEvent event) {
        decide(
                event,
                event.getBlock().getType(),
                event.getPlayer() == null ? "-" : event.getPlayer().getName(),
                event.getBlocks().size());
        if (event.getBlock().getType() == Material.CARROTS) {
            event.getBlocks().getFirst().setType(Material.GLOWSTONE);
        }
    }

    @EventHandler
    void on(EntityBlockFormEvent event) {
        decide(event, name(event.getEntity()), event.getNewState().getType());
    }

    @EventHandler
    void on(SlimeSplitEvent event) {
        decide(event, name(event.getEntity()), event.getCount() >= 2);
        event.setCount(1);
    }

    @EventHandler
    void on(EntityTransformEvent event) {
        decide(event, name(event.getEntity()), name(event.getTransformedEntity()), event.getTransformReason());
        event.getTransformedEntity().setCustomName("new");
    }

    @EventHandler
    void on(PlayerShearEntityEvent event) {
        decide(event, name(event.getEntity()), event.getItem().getType());
    }

    @EventHandler
    void on(PlayerLocaleChangeEvent event) {
        plugin.heard(event, event.getPlayer().getLocale(), event.getLocale());
    }

    @EventHandler
    void on(PlayerChangedMainHandEvent event) {
        plugin.heard(event, event.getMainHand(), event.getNewMainHand());
    }

    @EventHandler
    void on(ServerCommandEvent event) {
        if (event.getCommand().equals("nonsense")) {
            plugin.heard(event, event.getSender().getName());
            event.setCommand("check shortcut");
        } else if (event.getCommand().startsWith("forbidden")) {
            decide(event, event.getCommand());
        }
    }

    @EventHandler
    void on(EntityResurrectEvent event) {
        plugin.heard(event, name(event.getEntity()), event.getHand(), event.isCancelled());
        event.setCancelled(false);
    }

    @EventHandler
    void on(ItemDespawnEvent event) {
        decide(event, event.getEntity().getItemStack().getType());
    }

    @EventHandler
    void on(PlayerPickupArrowEvent event) {
        decide(event, name(event.getArrow()), event.getItem().getItemStack().getType());
    }

    @EventHandler
    void on(LingeringPotionSplashEvent event) {
        decide(event, name(event.getEntity()), name(event.getAreaEffectCloud()));
    }

    @EventHandler
    void on(PlayerEditBookEvent event) {
        BookMeta book = event.getNewBookMeta();
        decide(event, event.getSlot(), event.getPreviousBookMeta().getPageCount(), book.getPage(1), event.isSigning());
        book.addPage("the end");
        event.setNewBookMeta(book);
    }

    @EventHandler
    void on(PlayerTakeLecternBookEvent event) {
        decide(event, event.getBook().getType());
    }

    @EventHandler
    void on(PlayerAdvancementDoneEvent event) {
        plugin.heard(event, event.getAdvancement().getKey());
    }

    @EventHandler
    void on(PlayerSpawnLocationEvent event) {
        plugin.heard(event, event.getPlayer().getName());
        event.setSpawnLocation(new Location(Bukkit.getWorld("world"), 3.5, 101, 12.5));
    }
}
