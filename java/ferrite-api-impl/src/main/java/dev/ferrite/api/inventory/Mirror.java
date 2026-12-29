package dev.ferrite.api.inventory;

import dev.ferrite.api.FerriteRuntime;
import dev.ferrite.api.entity.FerritePlayer;
import java.util.Map;
import net.kyori.adventure.text.Component;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.ItemStack;

/**
 * Shows a player slots that are kept elsewhere, such as the inventory of another player: a window
 * of its own over a copy, in which every tick carries over what changed on either side.
 */
public final class Mirror {

    /** Ticks after which nothing a player did in the window is still on its way. */
    private static final int LAST = 5;

    private final FerriteRuntime runtime;
    private final FerritePlayer viewer;
    private final Inventory shown;
    private final FerriteInventory made;
    private final ItemStack[] last;
    private int until = Integer.MAX_VALUE;

    Mirror(FerriteRuntime runtime, FerritePlayer viewer, Inventory shown) {
        this.runtime = runtime;
        this.viewer = viewer;
        this.shown = shown;
        InventoryType type = shown.getType();
        int size = shown.getSize();
        this.made = type == InventoryType.CHEST || type == InventoryType.PLAYER || !type.isCreatable()
                ? FerriteInventory.createChest(
                        runtime, null, Math.min(54, (size + 8) / 9 * 9), Component.empty())
                : FerriteInventory.createTyped(runtime, null, type, null);
        this.last = new ItemStack[made.getSize()];
        for (int slot = 0; slot < last.length; slot++) {
            last[slot] = there(slot);
            made.setItem(slot, last[slot]);
        }
        runtime.mirrors().add(this);
    }

    FerriteInventory made() {
        return made;
    }

    void stop() {
        until = runtime.currentTick() + LAST;
    }

    private ItemStack there(int slot) {
        return slot < shown.getSize() ? copy(shown.getItem(slot)) : null;
    }

    private static ItemStack copy(ItemStack item) {
        return item == null || item.isEmpty() ? null : item.clone();
    }

    /** Carries over what changed; {@code false} once the window is closed for good. */
    public boolean tick() {
        for (int slot = 0; slot < last.length; slot++) {
            ItemStack there = there(slot);
            ItemStack here = copy(made.getItem(slot));
            if (!java.util.Objects.equals(there, last[slot])) {
                made.setItem(slot, there);
                last[slot] = there;
            } else if (!java.util.Objects.equals(here, last[slot])) {
                if (slot < shown.getSize()) {
                    shown.setItem(slot, here);
                    last[slot] = here;
                } else {
                    // A row is longer than what is shown in it.
                    made.setItem(slot, null);
                    back(here);
                }
            }
        }
        return runtime.currentTick() < until;
    }

    private void back(ItemStack item) {
        for (Map.Entry<Integer, ItemStack> rest : viewer.getInventory().addItem(item).entrySet()) {
            viewer.getWorld().dropItem(viewer.getLocation(), rest.getValue());
        }
    }
}
