package dev.ferrite.api.event;

import dev.ferrite.api.inventory.FerriteInventoryView;
import java.util.Map;
import org.bukkit.Material;
import org.bukkit.event.inventory.ClickType;
import org.bukkit.event.inventory.InventoryClickEvent;
import org.bukkit.event.inventory.InventoryCloseEvent;
import org.bukkit.event.inventory.InventoryDragEvent;
import org.bukkit.inventory.ItemStack;

/** Events about open inventories. */
final class MenuEvents {
    private MenuEvents() {}

    static void register() {
        PlayerEvents.of("inventory_click", (player, data) -> {
            if (!(player.getOpenInventory() instanceof FerriteInventoryView view)) {
                return new Answer();
            }
            InventoryClickEvent event = view.click(
                    data.whole("slot"), data.constant("click", ClickType.class, ClickType.LEFT), -1);
            return new Answer().cancelled(event.isCancelled());
        }, InventoryClickEvent.class);
        PlayerEvents.of("inventory_drag", (player, data) -> Answer.to(new InventoryDragEvent(
                player.getOpenInventory(), null, new ItemStack(Material.AIR), false, Map.of())),
                InventoryDragEvent.class);
        PlayerEvents.of("inventory_close", (player, data) -> {
            player.closeInventory(InventoryCloseEvent.Reason.PLAYER);
            return new Answer();
        }, InventoryCloseEvent.class);
    }
}
