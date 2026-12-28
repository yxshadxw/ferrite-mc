package dev.ferrite.api.block;

import dev.ferrite.api.item.FerriteItemNbt;
import dev.ferrite.api.item.FerriteItemTree;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import org.bukkit.Material;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.ItemStack;

/** The items in the saved data of a block. */
final class TileItems {
    private TileItems() {}

    private static final String ITEMS = "Items";
    private static final String SLOT = "Slot";

    /** The field of a block that keeps one item, or {@code null} for the others. */
    static String single(Material material) {
        return switch (material) {
            case JUKEBOX -> "RecordItem";
            case DECORATED_POT -> "item";
            case LECTERN -> "Book";
            default -> null;
        };
    }

    static void read(Material material, Map<String, Object> data, Inventory into) {
        String single = single(material);
        if (single != null) {
            into.setItem(0, item(data.get(single)));
            return;
        }
        for (Object entry : FerriteItemTree.list(data.get(ITEMS))) {
            int slot = FerriteItemTree.integer(FerriteItemTree.map(entry).get(SLOT), 0) & 0xff;
            if (slot < into.getSize()) {
                into.setItem(slot, item(entry));
            }
        }
    }

    static void write(Material material, Map<String, Object> data, ItemStack[] items) {
        String single = single(material);
        if (single != null) {
            if (items[0] == null) {
                data.remove(single);
            } else {
                data.put(single, FerriteItemNbt.itemTree(items[0]));
            }
            return;
        }
        List<Object> all = new ArrayList<>();
        for (int slot = 0; slot < items.length; slot++) {
            if (items[slot] != null) {
                Map<String, Object> entry = new LinkedHashMap<>(FerriteItemNbt.itemTree(items[slot]));
                entry.put(SLOT, (byte) slot);
                all.add(entry);
            }
        }
        data.put(ITEMS, all);
    }

    /** The items as they are now, with {@code null} for empty slots. */
    static ItemStack[] copy(Inventory inventory) {
        ItemStack[] all = inventory.getContents();
        ItemStack[] copy = new ItemStack[all.length];
        for (int slot = 0; slot < all.length; slot++) {
            copy[slot] = all[slot] == null || all[slot].isEmpty() ? null : all[slot].clone();
        }
        return copy;
    }

    static ItemStack item(Object tree) {
        return tree == null ? null : FerriteItemNbt.treeItem(tree);
    }
}
