package dev.ferrite.api.event;

import static dev.ferrite.api.event.FerriteEvents.on;

import org.bukkit.event.block.BlockExplodeEvent;
import org.bukkit.event.block.BlockRedstoneEvent;
import org.bukkit.event.block.BlockSpreadEvent;
import org.bukkit.event.block.SignChangeEvent;
import org.bukkit.event.entity.CreatureSpawnEvent;
import org.bukkit.event.entity.EntityChangeBlockEvent;
import org.bukkit.event.entity.EntityDamageEvent;
import org.bukkit.event.entity.EntityDeathEvent;
import org.bukkit.event.entity.FoodLevelChangeEvent;
import org.bukkit.event.entity.PlayerDeathEvent;
import org.bukkit.event.inventory.InventoryClickEvent;
import org.bukkit.event.inventory.InventoryCloseEvent;
import org.bukkit.event.inventory.InventoryDragEvent;
import org.bukkit.event.player.AsyncPlayerChatEvent;
import org.bukkit.event.player.PlayerBedEnterEvent;
import org.bukkit.event.player.PlayerBedLeaveEvent;
import org.bukkit.event.player.PlayerCommandPreprocessEvent;
import org.bukkit.event.player.PlayerDropItemEvent;
import org.bukkit.event.player.PlayerExpChangeEvent;
import org.bukkit.event.player.PlayerGameModeChangeEvent;
import org.bukkit.event.player.PlayerInteractEvent;
import org.bukkit.event.player.PlayerItemHeldEvent;
import org.bukkit.event.player.PlayerLevelChangeEvent;
import org.bukkit.event.player.PlayerMoveEvent;
import org.bukkit.event.player.PlayerResourcePackStatusEvent;
import org.bukkit.event.player.PlayerRespawnEvent;
import org.bukkit.event.player.PlayerSwapHandItemsEvent;
import org.bukkit.event.player.PlayerTeleportEvent;
import org.bukkit.event.player.PlayerToggleSneakEvent;
import org.bukkit.event.player.PlayerToggleSprintEvent;
import org.bukkit.event.weather.WeatherChangeEvent;
import org.bukkit.event.world.ChunkLoadEvent;
import org.bukkit.event.world.ChunkUnloadEvent;
import org.bukkit.event.world.WorldLoadEvent;

/** Events that {@code FerriteHostApi} turns into plugin events itself. */
final class PlayerEvents {
    private PlayerEvents() {}

    static void register() {
        // The runtime follows who is online and what they send whether or not a plugin listens.
        on("player_join", null);
        on("player_quit", null);
        on("plugin_message", null);
        on("player_interact", null, PlayerInteractEvent.class);
        on("player_move", null, PlayerMoveEvent.class);
        on("player_chat", null, AsyncPlayerChatEvent.class);
        on("player_command", null, PlayerCommandPreprocessEvent.class);
        on("entity_damage", null, EntityDamageEvent.class);
        on("player_respawn", null, PlayerRespawnEvent.class);
        on("inventory_click", null, InventoryClickEvent.class);
        on("inventory_close", null, InventoryCloseEvent.class);
        on("player_death", null, PlayerDeathEvent.class);
        on("chunk_loaded", null, ChunkLoadEvent.class);
        on("chunk_unloaded", null, ChunkUnloadEvent.class);
        on("world_loaded", null, WorldLoadEvent.class);
        on("blocks_exploded", null, BlockExplodeEvent.class);
        on("weather_changing", null, WeatherChangeEvent.class);
        on("player_level_changed", null, PlayerLevelChangeEvent.class);
        on("player_exp_changed", null, PlayerExpChangeEvent.class);
        on("entity_died", null, EntityDeathEvent.class);
        on("resource_pack_status", null, PlayerResourcePackStatusEvent.class);
        on("inventory_drag", null, InventoryDragEvent.class);
        on("mob_spawn", null, CreatureSpawnEvent.class);
        on("fire_spread", null, BlockSpreadEvent.class);
        on("entity_change_block", null, EntityChangeBlockEvent.class);
        on("player_teleport", null, PlayerTeleportEvent.class);
        on("player_drop_item", null, PlayerDropItemEvent.class);
        on("player_swap_hand", null, PlayerSwapHandItemsEvent.class);
        on("player_item_held", null, PlayerItemHeldEvent.class);
        on("player_toggle_sneak", null, PlayerToggleSneakEvent.class);
        on("player_toggle_sprint", null, PlayerToggleSprintEvent.class);
        on("player_gamemode_change", null, PlayerGameModeChangeEvent.class);
        on("food_level_change", null, FoodLevelChangeEvent.class);
        on("sign_change", null, SignChangeEvent.class);
        on("block_redstone", null, BlockRedstoneEvent.class);
        on("player_bed_enter", null, PlayerBedEnterEvent.class);
        on("player_bed_leave", null, PlayerBedLeaveEvent.class);
    }
}
