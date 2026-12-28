package dev.ferrite.api.event;

import dev.ferrite.api.FerriteRuntime;
import dev.ferrite.api.entity.FerritePlayer;
import dev.ferrite.api.world.FerriteWorld;
import java.util.List;
import java.util.Map;
import java.util.UUID;
import org.bukkit.Location;
import org.bukkit.block.Block;
import org.bukkit.block.BlockFace;

/** What the server said about an event. */
final class EventData {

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

    Block block() {
        return world().getBlockAt(whole("x"), whole("y"), whole("z"));
    }

    BlockFace face() {
        int face = whole("face");
        return face >= 0 && face < FACES.length ? FACES[face] : BlockFace.SELF;
    }

    /** The place in {@code <before>x} and so on. */
    Location location(String before) {
        return new Location(
                world(),
                number(before + "x"),
                number(before + "y"),
                number(before + "z"),
                (float) number(before + "yaw"),
                (float) number(before + "pitch"));
    }
}
