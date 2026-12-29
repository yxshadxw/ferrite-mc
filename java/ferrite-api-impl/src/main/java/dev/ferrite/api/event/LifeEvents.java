package dev.ferrite.api.event;

import static dev.ferrite.api.event.FerriteEvents.on;

import dev.ferrite.host.EventResult;
import java.util.List;
import net.kyori.adventure.text.Component;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.advancement.Advancement;
import org.bukkit.block.BlockState;
import org.bukkit.block.Lectern;
import org.bukkit.command.CommandSender;
import org.bukkit.entity.AbstractArrow;
import org.bukkit.entity.AbstractCubeMob;
import org.bukkit.entity.AreaEffectCloud;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Item;
import org.bukkit.entity.ThrownPotion;
import org.bukkit.event.block.BlockFertilizeEvent;
import org.bukkit.event.block.EntityBlockFormEvent;
import org.bukkit.event.entity.EntityResurrectEvent;
import org.bukkit.event.entity.EntityTransformEvent;
import org.bukkit.event.entity.EntityTransformEvent.TransformReason;
import org.bukkit.event.entity.ItemDespawnEvent;
import org.bukkit.event.entity.LingeringPotionSplashEvent;
import org.bukkit.event.entity.SlimeSplitEvent;
import org.bukkit.event.player.PlayerAdvancementDoneEvent;
import org.bukkit.event.player.PlayerEditBookEvent;
import org.bukkit.event.player.PlayerPickupArrowEvent;
import org.bukkit.event.player.PlayerShearEntityEvent;
import org.bukkit.event.player.PlayerTakeLecternBookEvent;
import org.bukkit.event.server.RemoteServerCommandEvent;
import org.bukkit.event.server.ServerCommandEvent;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.meta.BookMeta;

/** Events about growth, change, rescue and what players read and write. */
final class LifeEvents {
    private LifeEvents() {}

    static void register() {
        entities();
        books();

        on("block_fertilize", (runtime, data) -> {
            List<BlockState> blocks = NaturalEvents.states(data);
            List<Object> before = NaturalEvents.describe(blocks);
            return Answer.to(new BlockFertilizeEvent(data.block(), data.player(), blocks))
                    .value("blocks", before, NaturalEvents.describe(blocks))
                    .done();
        }, BlockFertilizeEvent.class);

        on("entity_block_form", (runtime, data) -> {
            Entity entity = data.described("entity");
            if (entity == null) {
                return EventResult.pass();
            }
            BlockState state = NaturalEvents.state(data.block(), data.whole("state"));
            return NaturalEvents.turned(new EntityBlockFormEvent(entity, data.block(), state), state, data);
        }, EntityBlockFormEvent.class);

        on("server_command", (runtime, data) -> {
            String command = data.text("command");
            CommandSender console = runtime.server().getConsoleSender();
            ServerCommandEvent event = data.flag("remote")
                    ? new RemoteServerCommandEvent(console, command)
                    : new ServerCommandEvent(console, command);
            return Answer.to(event).value("command", command, event.getCommand()).done();
        }, ServerCommandEvent.class, RemoteServerCommandEvent.class);

        PlayerEvents.of("advancement_done", (player, data) -> {
            NamespacedKey key = NamespacedKey.fromString(data.text("id"));
            Advancement advancement = key == null ? null : player.getServer().getAdvancement(key);
            if (advancement == null) {
                return new Answer();
            }
            Component message = Answer.component(data.text("message"));
            PlayerAdvancementDoneEvent event = new PlayerAdvancementDoneEvent(player, advancement, message);
            return Answer.to(event).message("message", message, event.message());
        }, PlayerAdvancementDoneEvent.class);
    }

    private static void entities() {
        on("entity_transform", (runtime, data) -> {
            Entity entity = data.described("entity");
            List<Entity> before = data.allComing("into");
            if (entity == null || before.isEmpty()) {
                return EventResult.pass();
            }
            TransformReason reason = data.constant("reason", TransformReason.class, TransformReason.UNKNOWN);
            List<Entity> into = before;
            if (reason == TransformReason.SPLIT && entity instanceof AbstractCubeMob cube) {
                SlimeSplitEvent split = new SlimeSplitEvent(cube, before.size());
                if (Answer.to(split).cancelled() || split.getCount() <= 0) {
                    return EventResult.cancel();
                }
                into = before.subList(0, Math.min(split.getCount(), before.size()));
            }
            return Answer.to(new EntityTransformEvent(entity, into, reason))
                    .comeAll("into", before, into)
                    .done();
        }, EntityTransformEvent.class, SlimeSplitEvent.class);

        PlayerEvents.of("player_shear", (player, data) -> {
            Entity entity = data.described("entity");
            return entity == null
                    ? new Answer()
                    : Answer.to(new PlayerShearEntityEvent(
                            player, entity, data.item("item"), data.hand(), List.of()));
        }, PlayerShearEntityEvent.class);

        PlayerEvents.of("entity_resurrect", (player, data) -> {
            boolean totem = data.flag("totem");
            EntityResurrectEvent event = new EntityResurrectEvent(player, totem ? data.hand() : null);
            event.setCancelled(!totem);
            return Answer.to(event);
        }, EntityResurrectEvent.class);

        on("item_despawn", (runtime, data) -> data.described("item") instanceof Item item
                ? Answer.to(new ItemDespawnEvent(item, item.getLocation())).done()
                : EventResult.pass(), ItemDespawnEvent.class);

        PlayerEvents.of("pickup_arrow", (player, data) ->
                data.coming("item") instanceof Item item && data.described("arrow") instanceof AbstractArrow arrow
                        ? Answer.to(new PlayerPickupArrowEvent(player, item, arrow))
                        : new Answer(), PlayerPickupArrowEvent.class);

        on("lingering_splash", (runtime, data) ->
                data.described("entity") instanceof ThrownPotion potion
                                && data.coming("cloud") instanceof AreaEffectCloud cloud
                        ? Answer.to(new LingeringPotionSplashEvent(potion, cloud)).done()
                        : EventResult.pass(), LingeringPotionSplashEvent.class);
    }

    private static void books() {
        PlayerEvents.of("edit_book", (player, data) -> {
            ItemStack item = data.item("item");
            if (!(data.item("old").getItemMeta() instanceof BookMeta old)
                    || !(item.getItemMeta() instanceof BookMeta written)) {
                return new Answer();
            }
            int slot = data.whole("slot");
            boolean signs = data.flag("signs");
            PlayerEditBookEvent event =
                    new PlayerEditBookEvent(player, slot > 8 ? -1 : slot, old, written, signs);
            Answer answer = Answer.to(event);
            ItemStack now = event.isSigning() == signs
                    ? item.clone()
                    : new ItemStack(event.isSigning() ? Material.WRITTEN_BOOK : Material.WRITABLE_BOOK);
            BookMeta meta = event.getNewBookMeta();
            if (event.isSigning() != signs || !meta.equals(written)) {
                now.setItemMeta(meta);
            }
            return answer.item("item", item, now);
        }, PlayerEditBookEvent.class);

        PlayerEvents.of("take_lectern_book", (player, data) ->
                data.block().getState() instanceof Lectern lectern
                        ? Answer.to(new PlayerTakeLecternBookEvent(player, lectern))
                        : new Answer(), PlayerTakeLecternBookEvent.class);
    }
}
