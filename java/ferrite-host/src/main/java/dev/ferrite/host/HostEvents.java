package dev.ferrite.host;

import java.util.List;

/**
 * The names of the events the server sends, in the order of the bits that say which of them have a
 * listener. {@code EVENTS} in {@code ferrite-plugin-host/src/protocol.rs} is the same list.
 */
public final class HostEvents {
    public static final List<String> NAMES = List.of(
            "player_join",
            "player_quit",
            "block_break",
            "block_place",
            "player_interact",
            "player_move",
            "player_chat",
            "player_command",
            "entity_damage",
            "player_respawn",
            "plugin_message",
            "inventory_click",
            "inventory_close",
            "player_death",
            "chunk_loaded",
            "chunk_unloaded",
            "world_loaded",
            "blocks_exploded",
            "weather_changing",
            "player_level_changed",
            "player_exp_changed",
            "entity_died",
            "resource_pack_status",
            "inventory_drag",
            "mob_spawn",
            "fire_spread",
            "entity_change_block",
            "player_teleport",
            "player_drop_item",
            "player_swap_hand",
            "player_item_held",
            "player_toggle_sneak",
            "player_toggle_sprint",
            "player_gamemode_change",
            "food_level_change",
            "sign_change",
            "block_redstone",
            "player_bed_enter",
            "player_bed_leave",
            "server_loaded");

    private HostEvents() {
    }
}
