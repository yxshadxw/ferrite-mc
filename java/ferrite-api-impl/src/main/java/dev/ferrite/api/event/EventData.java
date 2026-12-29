package dev.ferrite.api.event;

import com.google.gson.Gson;
import com.google.gson.JsonElement;
import dev.ferrite.api.FerriteRuntime;
import dev.ferrite.api.entity.FerriteEntity;
import dev.ferrite.api.entity.FerritePlayer;
import dev.ferrite.api.item.FerriteItemNbt;
import dev.ferrite.api.world.FerriteWorld;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.UUID;
import org.bukkit.Location;
import org.bukkit.block.Block;
import org.bukkit.block.BlockFace;
import org.bukkit.entity.Entity;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;

/** What the server said about an event. */
final class EventData {

    static final Gson JSON = new Gson();
    private static final BlockFace[] FACES = {
        BlockFace.DOWN, BlockFace.UP, BlockFace.NORTH, BlockFace.SOUTH, BlockFace.WEST, BlockFace.EAST
    };

    private final FerriteRuntime runtime;
    private final Map<String, Object> values;

    EventData(FerriteRuntime runtime, Map<String, Object> values) {
        this.runtime = runtime;
        this.values = values;
    }

    boolean has(String name) {
        return this.values.get(name) != null;
    }

    Object raw(String name) {
        return this.values.get(name);
    }

    String text(String name) {
        Object value = this.values.get(name);
        return value == null ? null : String.valueOf(value);
    }

    double number(String name) {
        Object value = this.values.get(name);
        return value == null ? 0 : value instanceof Number number
                ? number.doubleValue()
                : Double.parseDouble(String.valueOf(value));
    }

    int whole(String name) {
        return (int) number(name);
    }

    boolean flag(String name) {
        return Boolean.TRUE.equals(this.values.get(name));
    }

    UUID id(String name) {
        String text = text(name);
        return text == null ? null : UUID.fromString(text);
    }

    List<?> list(String name) {
        return this.values.get(name) instanceof List<?> list ? list : List.of();
    }

    private JsonElement json(String name) {
        return JSON.toJsonTree(this.values.get(name));
    }

    /** An item; an empty stack for none. */
    ItemStack item(String name) {
        return FerriteItemNbt.fromServer(json(name));
    }

    List<ItemStack> items(String name) {
        List<ItemStack> items = new ArrayList<>();
        for (Object item : list(name)) {
            items.add(FerriteItemNbt.fromServer(JSON.toJsonTree(item)));
        }
        return items;
    }

    /** An entity in the world by its id, or {@code null} when it is gone. */
    Entity entity(String name) {
        UUID id = id(name);
        return id == null ? null : this.runtime.server().getEntity(id);
    }

    /** An entity the server described. */
    Entity described(String name) {
        return read(json(name), false);
    }

    /** An entity that comes into the world after the event. */
    Entity coming(String name) {
        return read(json(name), true);
    }

    List<Entity> allComing(String name) {
        return all(name, true);
    }

    List<Entity> allDescribed(String name) {
        return all(name, false);
    }

    private List<Entity> all(String name, boolean coming) {
        List<Entity> entities = new ArrayList<>();
        for (Object entity : list(name)) {
            Entity read = read(JSON.toJsonTree(entity), coming);
            if (read != null) {
                entities.add(read);
            }
        }
        return entities;
    }

    private Entity read(JsonElement described, boolean coming) {
        if (!described.isJsonObject()) {
            return null;
        }
        JsonElement type = described.getAsJsonObject().get("type");
        if (type == null || "minecraft:player".equals(type.getAsString())) {
            UUID id = UUID.fromString(described.getAsJsonObject().get("uuid").getAsString());
            Entity player = this.runtime.player(id);
            return player != null || type != null ? player : this.runtime.server().getEntity(id);
        }
        return coming
                ? FerriteEntity.draft(this.runtime, described)
                : FerriteEntity.of(this.runtime, described);
    }

    /** A constant of an enum by its name, or {@code otherwise} when it has no such constant. */
    <T extends Enum<T>> T constant(String name, Class<T> type, T otherwise) {
        try {
            return Enum.valueOf(type, String.valueOf(text(name)));
        } catch (IllegalArgumentException unknown) {
            return otherwise;
        }
    }

    EquipmentSlot hand() {
        return flag("off_hand") ? EquipmentSlot.OFF_HAND : EquipmentSlot.HAND;
    }

    /** The player the event is about, or {@code null} when they are gone. */
    FerritePlayer player() {
        return player("player_uuid");
    }

    FerritePlayer player(String name) {
        UUID id = id(name);
        return id == null ? null : this.runtime.player(id);
    }

    FerriteWorld world() {
        return world("world");
    }

    FerriteWorld world(String name) {
        FerriteWorld named = has(name) ? this.runtime.world(text(name)) : null;
        return named == null ? this.runtime.world("world") : named;
    }

    /** The fields of an object in the data, or {@code null} without it. */
    @SuppressWarnings("unchecked")
    EventData inner(String name) {
        return this.values.get(name) instanceof Map<?, ?> map
                ? new EventData(this.runtime, (Map<String, Object>) map)
                : null;
    }

    /** The objects of a list in the data. */
    @SuppressWarnings("unchecked")
    List<EventData> inners(String name) {
        List<EventData> inners = new ArrayList<>();
        for (Object inner : list(name)) {
            inners.add(new EventData(this.runtime, (Map<String, Object>) inner));
        }
        return inners;
    }

    Block block() {
        return block(world());
    }

    Block block(FerriteWorld world) {
        return world.getBlockAt(whole("x"), whole("y"), whole("z"));
    }

    /** The blocks at a list of places. */
    List<Block> blocks(String name) {
        List<Block> blocks = new ArrayList<>();
        FerriteWorld world = world();
        for (Object place : list(name)) {
            List<?> at = (List<?>) place;
            blocks.add(world.getBlockAt(
                    ((Number) at.get(0)).intValue(),
                    ((Number) at.get(1)).intValue(),
                    ((Number) at.get(2)).intValue()));
        }
        return blocks;
    }

    /** The block at one place, or {@code null} without one. */
    Block at(String name) {
        return this.values.get(name) instanceof List<?> at
                ? world().getBlockAt(
                        ((Number) at.get(0)).intValue(),
                        ((Number) at.get(1)).intValue(),
                        ((Number) at.get(2)).intValue())
                : null;
    }

    BlockFace face() {
        int face = whole("face");
        return face >= 0 && face < FACES.length ? FACES[face] : BlockFace.SELF;
    }

    /** The place in {@code <before>x} and so on. */
    Location location(String before) {
        return location(world(), before);
    }

    Location location(FerriteWorld world, String before) {
        return new Location(
                world,
                number(before + "x"),
                number(before + "y"),
                number(before + "z"),
                (float) number(before + "yaw"),
                (float) number(before + "pitch"));
    }
}
