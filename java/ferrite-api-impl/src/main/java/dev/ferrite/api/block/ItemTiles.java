package dev.ferrite.api.block;

import dev.ferrite.api.item.FerriteItemMeta;
import dev.ferrite.api.item.FerriteItemTree;
import io.papermc.paper.block.TileStateInventoryHolder;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import org.bukkit.Material;
import org.bukkit.block.BlockState;

/**
 * The block an item places, with the data the item keeps for it. The items in a shulker box and some
 * other data are components of the item, and the rest is its {@code block_entity_data}.
 */
public final class ItemTiles {
    private ItemTiles() {}

    private static final String REST = "minecraft:block_entity_data";
    private static final String CONTAINER = "minecraft:container";
    private static final String LOOT = "minecraft:container_loot";
    private static final String ITEMS = "Items";
    private static final String POT_ITEM = "item";

    /** Fields of a block that are components of the item, which has them in the same form. */
    private static final Map<String, String> SHARED = Map.of(
            "bees", "minecraft:bees",
            "sherds", "minecraft:pot_decorations",
            "lock", "minecraft:lock");

    /** Whether the item has a block with data. */
    public static boolean has(Material item) {
        return item.isBlock() && TileMethods.api(item) != null;
    }

    /** Whether an item has data for its block. */
    public static boolean filled(FerriteItemMeta item) {
        return item.component(REST) != null
                || item.component(CONTAINER) != null
                || item.component(LOOT) != null
                || SHARED.values().stream().anyMatch(id -> item.component(id) != null);
    }

    public static void clear(FerriteItemMeta item) {
        item.component(REST, null);
        item.component(CONTAINER, null);
        item.component(LOOT, null);
        SHARED.values().forEach(id -> item.component(id, null));
    }

    /** A new state of the block the item places. */
    public static BlockState read(Material material, FerriteItemMeta item) {
        Map<String, Object> data = new LinkedHashMap<>(FerriteItemTree.map(item.component(REST)));
        data.remove("id");
        SHARED.forEach((field, id) -> {
            if (item.component(id) != null) {
                data.put(field, item.component(id));
            }
        });
        Map<String, Object> loot = FerriteItemTree.map(item.component(LOOT));
        if (!loot.isEmpty()) {
            data.put("LootTable", loot.get("loot_table"));
            data.put("LootTableSeed", loot.getOrDefault("seed", 0L));
        }
        List<Object> items = new ArrayList<>();
        for (Object entry : FerriteItemTree.list(item.component(CONTAINER))) {
            Map<String, Object> slot = FerriteItemTree.map(entry);
            if (material == Material.DECORATED_POT) {
                data.put(POT_ITEM, slot.get("item"));
                continue;
            }
            Map<String, Object> stack = new LinkedHashMap<>(FerriteItemTree.map(slot.get("item")));
            stack.put("Slot", (byte) FerriteItemTree.integer(slot.get("slot"), 0));
            items.add(stack);
        }
        if (!items.isEmpty()) {
            data.put(ITEMS, items);
        }
        if (item.hasCustomName()) {
            data.put("CustomName", FerriteItemTree.fromText(item.customName()));
        }
        return Tile.of(new FerriteBlockState(material, null), true, data);
    }

    /** Gives the item the data of a state. */
    public static void write(Material material, FerriteItemMeta item, BlockState state) {
        Objects.requireNonNull(state, "blockState");
        if (!(Tile.behind(state) instanceof Tile tile) || TileMethods.api(material) != TileMethods.api(tile.getType())) {
            throw new IllegalArgumentException("Invalid blockState for " + material);
        }
        Map<String, Object> data = tile.saved();
        clear(item);
        SHARED.forEach((field, id) -> item.component(id, data.remove(field)));
        Object table = data.remove("LootTable");
        Object seed = data.remove("LootTableSeed");
        if (table != null) {
            item.component(LOOT, Map.of("loot_table", table, "seed", seed == null ? 0L : seed));
        }
        List<Object> slots = new ArrayList<>();
        if (material == Material.DECORATED_POT) {
            Object stack = data.remove(POT_ITEM);
            if (stack != null) {
                slots.add(Map.of("slot", 0, "item", stack));
            }
        } else if (state instanceof TileStateInventoryHolder && TileItems.single(material) == null) {
            for (Object entry : FerriteItemTree.list(data.remove(ITEMS))) {
                Map<String, Object> stack = new LinkedHashMap<>(FerriteItemTree.map(entry));
                int slot = FerriteItemTree.integer(stack.remove("Slot"), 0) & 0xff;
                slots.add(Map.of("slot", slot, "item", stack));
            }
        }
        item.component(CONTAINER, slots.isEmpty() ? null : slots);
        Object name = data.remove("CustomName");
        if (name != null) {
            item.customName(FerriteItemTree.toText(name));
        }
        for (String place : List.of("id", "x", "y", "z", "components")) {
            data.remove(place);
        }
        if (!data.isEmpty()) {
            Map<String, Object> rest = new LinkedHashMap<>();
            rest.put("id", id(material));
            rest.putAll(data);
            item.component(REST, rest);
        }
    }

    /** The id of the block entity type. Most have the name of their block. */
    private static String id(Material material) {
        String name = material.getKey().getKey();
        String kind = switch (material) {
            case SPAWNER -> "mob_spawner";
            case BEE_NEST -> "beehive";
            case SOUL_CAMPFIRE -> "campfire";
            case SUSPICIOUS_SAND, SUSPICIOUS_GRAVEL -> "brushable_block";
            case CHAIN_COMMAND_BLOCK, REPEATING_COMMAND_BLOCK -> "command_block";
            case ENDER_CHEST, TRAPPED_CHEST -> name;
            default -> {
                for (String end : List.of(
                        "shulker_box", "hanging_sign", "sign", "banner", "copper_golem_statue", "chest", "shelf")) {
                    if (name.endsWith(end) && material != Material.CHISELED_BOOKSHELF) {
                        yield end;
                    }
                }
                yield name.endsWith("_skull") || name.endsWith("_head") ? "skull" : name;
            }
        };
        return "minecraft:" + kind;
    }
}
