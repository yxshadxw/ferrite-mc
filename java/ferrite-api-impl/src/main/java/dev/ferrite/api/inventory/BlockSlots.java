package dev.ferrite.api.inventory;

import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import dev.ferrite.api.FerriteRuntime;
import dev.ferrite.api.entity.FerriteEntity;
import dev.ferrite.api.world.FerriteWorld;
import java.util.List;
import java.util.Map;
import org.bukkit.Location;
import org.bukkit.block.Block;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.inventory.InventoryHolder;

/** The slots of a block, or of the two halves of a double chest one after the other. */
record BlockSlots(FerriteWorld world, List<List<Integer>> parts) implements Slots {

    private static final int HALF = 27;

    /** The inventory of a block, or {@code null} when it has none. */
    static FerriteInventory inventory(FerriteWorld world, List<List<Integer>> parts, InventoryType type) {
        FerriteRuntime runtime = world.runtime();
        BlockSlots slots = new BlockSlots(world, parts);
        if (parts.size() == 2) {
            return new Stations.Double(
                    runtime,
                    slots,
                    inventory(world, parts.subList(0, 1), type),
                    inventory(world, parts.subList(1, 2), type));
        }
        if (!(slots.ask(0) instanceof JsonObject block)) {
            return null;
        }
        int size = block.get("size").getAsInt();
        InventoryType kind = type != null ? type : type(block.get("block").getAsString());
        return FerriteInventory.of(runtime, kind, size, slots).holder(() -> holder(slots.block(0)));
    }

    static InventoryHolder holder(Block block) {
        return block.getState() instanceof InventoryHolder holder ? holder : null;
    }

    /** What Bukkit calls the inventory of a block. */
    static InventoryType type(String block) {
        String name = block.substring(block.indexOf(':') + 1);
        return switch (name) {
            case "furnace" -> InventoryType.FURNACE;
            case "blast_furnace" -> InventoryType.BLAST_FURNACE;
            case "smoker" -> InventoryType.SMOKER;
            case "brewing_stand" -> InventoryType.BREWING;
            case "hopper" -> InventoryType.HOPPER;
            case "dispenser" -> InventoryType.DISPENSER;
            case "dropper" -> InventoryType.DROPPER;
            case "crafter" -> InventoryType.CRAFTER;
            case "barrel" -> InventoryType.BARREL;
            case "lectern" -> InventoryType.LECTERN;
            case "jukebox" -> InventoryType.JUKEBOX;
            case "decorated_pot" -> InventoryType.DECORATED_POT;
            case "chiseled_bookshelf" -> InventoryType.CHISELED_BOOKSHELF;
            default -> name.endsWith("shulker_box")
                    ? InventoryType.SHULKER_BOX
                    : name.endsWith("_shelf") ? InventoryType.SHELF : InventoryType.CHEST;
        };
    }

    Block block(int part) {
        List<Integer> at = parts.get(part);
        return world.getBlockAt(at.get(0), at.get(1), at.get(2));
    }

    private JsonObject request(int part) {
        List<Integer> at = parts.get(part);
        JsonObject request = new JsonObject();
        request.addProperty("world", world.getKey().asString());
        request.addProperty("x", at.get(0));
        request.addProperty("y", at.get(1));
        request.addProperty("z", at.get(2));
        return request;
    }

    private JsonElement ask(int part) {
        return FerriteEntity.ask("block.items", request(part));
    }

    @Override
    public boolean remote() {
        return true;
    }

    @Override
    public JsonObject read() {
        JsonObject all = new JsonObject();
        for (int part = 0; part < parts.size(); part++) {
            if (ask(part) instanceof JsonObject block) {
                for (Map.Entry<String, JsonElement> slot : block.getAsJsonObject("slots").entrySet()) {
                    all.add(Integer.toString(Integer.parseInt(slot.getKey()) + part * HALF), slot.getValue());
                }
            }
        }
        return all;
    }

    @Override
    public long write(JsonObject slots) {
        for (int part = 0; part < parts.size(); part++) {
            JsonObject here = new JsonObject();
            for (Map.Entry<String, JsonElement> change : slots.entrySet()) {
                int slot = Integer.parseInt(change.getKey());
                if (parts.size() == 1 || slot / HALF == part) {
                    here.add(Integer.toString(slot - part * HALF), change.getValue());
                }
            }
            if (!here.isEmpty()) {
                JsonObject request = request(part);
                request.add("slots", here);
                FerriteEntity.ask("block.items_change", request);
            }
        }
        return 0;
    }

    @Override
    public Location location() {
        return block(0).getLocation();
    }
}
