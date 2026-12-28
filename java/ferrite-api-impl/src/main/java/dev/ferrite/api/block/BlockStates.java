package dev.ferrite.api.block;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import dev.ferrite.host.Bootstrap;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.EnumMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import org.bukkit.Material;

/**
 * The server's block states: which properties each block has, and which number stands for which
 * combination. Read from the server once; without a server, blocks have no properties.
 */
public final class BlockStates {

    /** One property of a block. The values stand in the order in which they count. */
    record Property(String name, List<String> values) {
        int indexOf(String value) {
            return this.values.indexOf(value);
        }
    }

    /** A block and its properties, the one that counts slowest first. */
    static final class Kind {
        final Material material;
        final String key;
        final int first;
        final int initial;
        final List<Property> properties;
        final int count;

        Kind(Material material, String key, int first, int initial, List<Property> properties) {
            this.material = material;
            this.key = key;
            this.first = first;
            this.initial = initial;
            this.properties = properties;
            int product = 1;
            for (Property property : properties) {
                product *= property.values.size();
            }
            this.count = product;
        }

        int property(String name) {
            for (int at = 0; at < properties.size(); at++) {
                if (properties.get(at).name.equals(name)) {
                    return at;
                }
            }
            return -1;
        }

        /** Which value each property has in a state. */
        int[] values(int state) {
            int[] values = new int[properties.size()];
            int rest = state - first;
            for (int at = values.length - 1; at >= 0; at--) {
                int size = properties.get(at).values.size();
                values[at] = rest % size;
                rest /= size;
            }
            return values;
        }

        int state(int[] values) {
            int index = 0;
            for (int at = 0; at < values.length; at++) {
                index = index * properties.get(at).values.size() + values[at];
            }
            return first + index;
        }
    }

    /** What the server knows about one state. */
    record Physics(
            int light,
            int mapColor,
            boolean occluding,
            boolean solid,
            float hardness,
            float resistance,
            boolean requiresTool,
            boolean replaceable,
            boolean ticksRandomly,
            boolean water,
            String item,
            String piston,
            List<double[]> boxes) {}

    private record Table(Map<Material, Kind> kinds, Kind[] byState) {}

    private static final Map<Integer, Physics> PHYSICS = new ConcurrentHashMap<>();
    private static volatile Table table;

    private BlockStates() {}

    private static Table table() {
        Table known = table;
        if (known == null) {
            synchronized (BlockStates.class) {
                known = table;
                if (known == null) {
                    JsonElement blocks = ask("registry.blocks", "{}");
                    known = read(blocks == null ? new JsonArray() : blocks.getAsJsonArray());
                    table = known;
                }
            }
        }
        return known;
    }

    /** Uses the given table, in the form of the server's {@code registry.blocks}. For tests. */
    static void use(String blocks) {
        PHYSICS.clear();
        table = blocks == null ? null : read(JsonParser.parseString(blocks).getAsJsonArray());
    }

    private static Table read(JsonArray blocks) {
        Map<Material, Kind> kinds = new EnumMap<>(Material.class);
        List<Kind> all = new ArrayList<>();
        int states = 0;
        for (JsonElement element : blocks) {
            JsonArray block = element.getAsJsonArray();
            String key = block.get(0).getAsString();
            List<Property> properties = new ArrayList<>();
            for (JsonElement property : block.get(3).getAsJsonArray()) {
                List<String> values = new ArrayList<>();
                property.getAsJsonArray().get(1).getAsJsonArray()
                        .forEach(value -> values.add(value.getAsString()));
                properties.add(new Property(
                        property.getAsJsonArray().get(0).getAsString(), List.copyOf(values)));
            }
            Material material = Material.matchMaterial(key);
            if (material == null) {
                continue;
            }
            Kind kind = new Kind(
                    material, key, block.get(1).getAsInt(), block.get(2).getAsInt(), List.copyOf(properties));
            kinds.put(material, kind);
            all.add(kind);
            states = Math.max(states, kind.first + kind.count);
        }
        Kind[] byState = new Kind[states];
        for (Kind kind : all) {
            Arrays.fill(byState, kind.first, kind.first + kind.count, kind);
        }
        return new Table(kinds, byState);
    }

    /** Whether the server told its states, so that blocks can be read and written by number. */
    public static boolean known() {
        return table().byState.length > 0;
    }

    /** The block of a material; one without properties when the server does not know it. */
    static Kind of(Material material) {
        Kind kind = table().kinds.get(material);
        return kind != null ? kind : new Kind(material, material.getKey().asString(), -1, -1, List.of());
    }

    static Kind of(int state) {
        Kind[] all = table().byState;
        return state >= 0 && state < all.length ? all[state] : null;
    }

    /** The material of a state; air for a number that is none. */
    public static Material material(int state) {
        Kind kind = of(state);
        return kind == null ? Material.AIR : kind.material;
    }

    /** The state a freshly created block of this material has, or -1. */
    public static int initial(Material material) {
        return of(material).initial;
    }

    /** What the server knows about a state, or {@code null} without a server. */
    static Physics physics(int state) {
        if (state < 0) {
            return null;
        }
        Physics known = PHYSICS.get(state);
        if (known != null) {
            return known;
        }
        JsonElement answer = ask("registry.block_state", "{\"state\":" + state + "}");
        if (answer == null) {
            return null;
        }
        JsonObject json = answer.getAsJsonObject();
        List<double[]> boxes = new ArrayList<>();
        for (JsonElement box : json.getAsJsonArray("boxes")) {
            double[] corners = new double[6];
            for (int at = 0; at < 6; at++) {
                corners[at] = box.getAsJsonArray().get(at).getAsDouble();
            }
            boxes.add(corners);
        }
        Physics read = new Physics(
                json.get("light").getAsInt(),
                json.get("map_color").getAsInt(),
                json.get("occluding").getAsBoolean(),
                json.get("solid").getAsBoolean(),
                json.get("hardness").getAsFloat(),
                json.get("resistance").getAsFloat(),
                json.get("requires_tool").getAsBoolean(),
                json.get("replaceable").getAsBoolean(),
                json.get("ticks_randomly").getAsBoolean(),
                json.get("water").getAsBoolean(),
                json.get("item").isJsonNull() ? null : json.get("item").getAsString(),
                json.get("piston").getAsString(),
                List.copyOf(boxes));
        PHYSICS.put(state, read);
        return read;
    }

    private static JsonElement ask(String op, String request) {
        JsonElement answer = JsonParser.parseString(Bootstrap.hostCall(op, request));
        if (answer instanceof JsonObject object
                && object.has("ok")
                && object.get("ok").getAsBoolean()
                && object.has("result")) {
            return object.get("result");
        }
        return null;
    }
}
