package dev.ferrite.api.event;

import static dev.ferrite.api.event.FerriteEvents.on;

import dev.ferrite.api.FerriteRuntime;
import dev.ferrite.api.entity.FerritePlayer;
import dev.ferrite.host.EventResult;
import java.util.UUID;
import java.util.function.BiFunction;
import org.bukkit.GameMode;
import org.bukkit.Location;
import org.bukkit.block.Block;
import org.bukkit.block.BlockFace;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Item;
import org.bukkit.event.Event;
import org.bukkit.event.block.Action;
import org.bukkit.event.entity.EntityToggleGlideEvent;
import org.bukkit.event.entity.FoodLevelChangeEvent;
import org.bukkit.event.player.PlayerAnimationEvent;
import org.bukkit.event.player.PlayerAnimationType;
import org.bukkit.event.player.PlayerBedEnterEvent;
import org.bukkit.event.player.PlayerBedLeaveEvent;
import org.bukkit.event.player.PlayerCommandPreprocessEvent;
import org.bukkit.event.player.PlayerDropItemEvent;
import org.bukkit.event.player.PlayerExpChangeEvent;
import org.bukkit.event.player.PlayerGameModeChangeEvent;
import org.bukkit.event.player.PlayerInteractAtEntityEvent;
import org.bukkit.event.player.PlayerInteractEntityEvent;
import org.bukkit.event.player.PlayerInteractEvent;
import org.bukkit.event.player.PlayerItemBreakEvent;
import org.bukkit.event.player.PlayerItemConsumeEvent;
import org.bukkit.event.player.PlayerItemDamageEvent;
import org.bukkit.event.player.PlayerItemHeldEvent;
import org.bukkit.event.player.PlayerLevelChangeEvent;
import org.bukkit.event.player.PlayerMoveEvent;
import org.bukkit.event.player.PlayerResourcePackStatusEvent;
import org.bukkit.event.player.PlayerRespawnEvent;
import org.bukkit.event.player.PlayerSwapHandItemsEvent;
import org.bukkit.event.player.PlayerTeleportEvent;
import org.bukkit.event.player.PlayerToggleFlightEvent;
import org.bukkit.event.player.PlayerToggleSneakEvent;
import org.bukkit.event.player.PlayerToggleSprintEvent;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;
import org.bukkit.util.Vector;

/** Events about what players do. */
final class PlayerEvents {
    private PlayerEvents() {}

    /** Turns what the server sent about a player who is online into the answer. */
    interface Handler {
        Answer handle(FerritePlayer player, EventData data) throws Exception;
    }

    @SafeVarargs
    static void of(String name, Handler handler, Class<? extends Event>... types) {
        on(name, (runtime, data) -> {
            FerritePlayer player = data.player();
            return player == null ? EventResult.pass() : handler.handle(player, data).done();
        }, types);
    }

    /** An event plugins can only cancel, or only hear of. */
    @SafeVarargs
    static void plain(String name, BiFunction<FerritePlayer, EventData, Event> event, Class<? extends Event>... types) {
        of(name, (player, data) -> Answer.to(event.apply(player, data)), types);
    }

    static void register() {
        // The runtime follows what players send whether or not a plugin listens.
        on("plugin_message", (runtime, data) -> null);
        movement();
        hands();
        state();
        ChatEvents.register();
        SessionEvents.register();
        CommandEvents.register();
    }

    private static void movement() {
        of("player_move", (player, data) -> {
            Location from = data.location("from_");
            Location to = data.location("to_");
            PlayerMoveEvent event = new PlayerMoveEvent(player, from, to.clone());
            return Answer.to(event).place(to, event.getTo());
        }, PlayerMoveEvent.class);

        of("player_teleport", (player, data) -> {
            Location to = data.location(data.world("to_world"), "to_");
            PlayerTeleportEvent event = new PlayerTeleportEvent(
                    player,
                    data.location("from_"),
                    to.clone(),
                    data.constant("cause", PlayerTeleportEvent.TeleportCause.class,
                            PlayerTeleportEvent.TeleportCause.UNKNOWN));
            return Answer.to(event).place(to, event.getTo());
        }, PlayerTeleportEvent.class);

        of("player_respawn", (player, data) -> {
            Location at = data.location(data.world("to_world"), "");
            PlayerRespawnEvent event = new PlayerRespawnEvent(player, at.clone(), data.flag("own"));
            return Answer.to(event).place(at, event.getRespawnLocation());
        }, PlayerRespawnEvent.class);

        plain("player_toggle_sneak", (player, data) ->
                new PlayerToggleSneakEvent(player, data.flag("sneaking")), PlayerToggleSneakEvent.class);
        plain("player_toggle_sprint", (player, data) ->
                new PlayerToggleSprintEvent(player, data.flag("sprinting")), PlayerToggleSprintEvent.class);
        plain("player_toggle_flight", (player, data) ->
                new PlayerToggleFlightEvent(player, data.flag("flying")), PlayerToggleFlightEvent.class);
        plain("entity_toggle_glide", (player, data) ->
                new EntityToggleGlideEvent(player, data.flag("gliding")), EntityToggleGlideEvent.class);
        plain("player_bed_enter", (player, data) -> new PlayerBedEnterEvent(
                player, data.block(), PlayerBedEnterEvent.BedEnterResult.OK, null), PlayerBedEnterEvent.class);
        plain("player_bed_leave", (player, data) ->
                new PlayerBedLeaveEvent(player, data.block(), true), PlayerBedLeaveEvent.class);
    }

    private static void hands() {
        of("player_interact", (player, data) -> {
            EquipmentSlot hand = data.hand();
            ItemStack item = player.getInventory().getItem(hand);
            Block block = null;
            BlockFace face = BlockFace.SELF;
            if (data.inner("block") instanceof EventData clicked) {
                block = clicked.block(data.world());
                face = clicked.face();
            }
            PlayerInteractEvent event = new PlayerInteractEvent(
                    player,
                    data.constant("action", Action.class, Action.RIGHT_CLICK_AIR),
                    item == null || item.isEmpty() ? null : item,
                    block,
                    face,
                    hand);
            // A click into the air counts as cancelled from the start, so only a change says anything.
            Event.Result useBlock = event.useInteractedBlock();
            Event.Result useItem = event.useItemInHand();
            return Answer.to(event)
                    .cancelled(false)
                    .value("use_block", useBlock.name(), event.useInteractedBlock().name())
                    .value("use_item", useItem.name(), event.useItemInHand().name());
        }, PlayerInteractEvent.class);

        of("player_interact_entity", (player, data) -> {
            Entity entity = data.entity("entity_uuid");
            if (entity == null) {
                return new Answer();
            }
            Answer at = Answer.to(
                    new PlayerInteractAtEntityEvent(player, entity, new Vector(), data.hand()));
            Answer use = Answer.to(new PlayerInteractEntityEvent(player, entity, data.hand()));
            return use.cancelled(at.cancelled() || use.cancelled());
        }, PlayerInteractEntityEvent.class, PlayerInteractAtEntityEvent.class);

        plain("player_animation", (player, data) ->
                new PlayerAnimationEvent(player, PlayerAnimationType.ARM_SWING), PlayerAnimationEvent.class);

        of("player_drop_item", (player, data) -> {
            if (!(data.coming("entity") instanceof Item dropped)) {
                return new Answer();
            }
            return Answer.to(new PlayerDropItemEvent(player, dropped)).comes("entity", dropped);
        }, PlayerDropItemEvent.class);

        of("player_swap_hand", (player, data) -> {
            PlayerSwapHandItemsEvent event =
                    new PlayerSwapHandItemsEvent(player, data.item("main"), data.item("off"));
            return Answer.to(event)
                    .item("main", data.item("main"), event.getMainHandItem())
                    .item("off", data.item("off"), event.getOffHandItem());
        }, PlayerSwapHandItemsEvent.class);

        plain("player_item_held", (player, data) -> new PlayerItemHeldEvent(
                player, data.whole("previous_slot"), data.whole("new_slot")), PlayerItemHeldEvent.class);

        of("player_item_consume", (player, data) -> {
            PlayerItemConsumeEvent event =
                    new PlayerItemConsumeEvent(player, data.item("item"), data.hand());
            return Answer.to(event).item("item", data.item("item"), event.getItem());
        }, PlayerItemConsumeEvent.class);

        of("player_item_damage", (player, data) -> {
            int damage = data.whole("damage");
            PlayerItemDamageEvent event = new PlayerItemDamageEvent(player, data.item("item"), damage, damage);
            return Answer.to(event).value("damage", damage, event.getDamage());
        }, PlayerItemDamageEvent.class);

        plain("player_item_break", (player, data) ->
                new PlayerItemBreakEvent(player, data.item("item")), PlayerItemBreakEvent.class);
    }

    private static void state() {
        plain("player_gamemode_change", (player, data) -> {
            GameMode mode = GameMode.getByValue(data.whole("gamemode"));
            return new org.bukkit.event.player.PlayerGameModeChangeEvent(
                    player,
                    mode == null ? GameMode.SURVIVAL : mode,
                    data.constant(
                            "cause",
                            org.bukkit.event.player.PlayerGameModeChangeEvent.Cause.class,
                            org.bukkit.event.player.PlayerGameModeChangeEvent.Cause.UNKNOWN),
                    null);
        }, org.bukkit.event.player.PlayerGameModeChangeEvent.class);

        of("food_level_change", (player, data) -> {
            int food = data.whole("food");
            FoodLevelChangeEvent event = new FoodLevelChangeEvent(
                    player, food, data.has("item") ? data.item("item") : null);
            return Answer.to(event).value("food", food, event.getFoodLevel());
        }, FoodLevelChangeEvent.class);

        of("player_exp_changed", (player, data) -> {
            int amount = data.whole("amount");
            PlayerExpChangeEvent event = new PlayerExpChangeEvent(player, amount);
            return Answer.to(event).value("amount", amount, event.getAmount());
        }, PlayerExpChangeEvent.class);

        plain("player_level_changed", (player, data) -> new PlayerLevelChangeEvent(
                player, data.whole("old_level"), data.whole("new_level")), PlayerLevelChangeEvent.class);

        plain("resource_pack_status", (player, data) -> {
            PlayerResourcePackStatusEvent.Status[] all = PlayerResourcePackStatusEvent.Status.values();
            int action = data.whole("action");
            UUID pack = data.id("pack_uuid");
            return new PlayerResourcePackStatusEvent(
                    player,
                    pack == null ? new UUID(0, 0) : pack,
                    action >= 0 && action < all.length
                            ? all[action]
                            : PlayerResourcePackStatusEvent.Status.SUCCESSFULLY_LOADED);
        }, PlayerResourcePackStatusEvent.class);
    }
}
