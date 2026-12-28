package dev.ferrite.api.item;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonPrimitive;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.UUID;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.gson.GsonComponentSerializer;

/**
 * Reads and writes saved data as plain values: maps, lists, numbers, texts and arrays. Items,
 * entities and block entities all use it.
 */
public final class FerriteItemTree {

    private FerriteItemTree() {}

    /** The entries of a map value, or an empty map. */
    @SuppressWarnings("unchecked")
    public static Map<String, Object> map(Object value) {
        return value instanceof Map<?, ?> map ? (Map<String, Object>) map : Map.of();
    }

    public static List<?> list(Object value) {
        return value instanceof List<?> list ? list : List.of();
    }

    public static int integer(Object value, int otherwise) {
        return value instanceof Number number ? number.intValue() : otherwise;
    }

    public static boolean flag(Object value, boolean otherwise) {
        return value instanceof Number number ? number.intValue() != 0 : otherwise;
    }

    public static String string(Object value) {
        return value instanceof String text ? text : null;
    }

    /** A copy of the map without entries that are {@code null}; {@code null} for an empty one. */
    static Map<String, Object> with(Map<String, Object> map, String key, Object value) {
        Map<String, Object> copy = new LinkedHashMap<>(map);
        if (value == null) {
            copy.remove(key);
        } else {
            copy.put(key, value);
        }
        return copy.isEmpty() ? null : copy;
    }

    /** Book texts are stored as {@code {raw: …}}, or as the text itself when nothing else is there. */
    static Object raw(Object value) {
        return value instanceof Map<?, ?> map && map.containsKey("raw") ? map.get("raw") : value;
    }

    public static Object fromText(Component component) {
        return fromJson(GsonComponentSerializer.gson().serializeToTree(component));
    }

    public static Component toText(Object tree) {
        return tree == null
                ? Component.empty()
                : GsonComponentSerializer.gson().deserializeFromTree(toJson(tree));
    }

    public static int[] fromUuid(UUID id) {
        long most = id.getMostSignificantBits();
        long least = id.getLeastSignificantBits();
        return new int[] {(int) (most >> 32), (int) most, (int) (least >> 32), (int) least};
    }

    public static UUID toUuid(Object value) {
        if (!(value instanceof int[] parts) || parts.length != 4) {
            return null;
        }
        return new UUID(
                (long) parts[0] << 32 | parts[1] & 0xffffffffL,
                (long) parts[2] << 32 | parts[3] & 0xffffffffL);
    }

    public static Object fromJson(JsonElement json) {
        if (json instanceof JsonObject object) {
            Map<String, Object> map = new LinkedHashMap<>();
            object.entrySet().forEach(entry -> map.put(entry.getKey(), fromJson(entry.getValue())));
            return map;
        }
        if (json instanceof JsonArray array) {
            List<Object> list = new ArrayList<>(array.size());
            array.forEach(element -> list.add(fromJson(element)));
            return list;
        }
        JsonPrimitive primitive = json.getAsJsonPrimitive();
        if (primitive.isBoolean()) {
            return (byte) (primitive.getAsBoolean() ? 1 : 0);
        }
        if (primitive.isNumber()) {
            double number = primitive.getAsDouble();
            return number == (int) number ? (Object) (int) number : (Object) number;
        }
        return primitive.getAsString();
    }

    public static JsonElement toJson(Object tree) {
        return switch (tree) {
            case Map<?, ?> map -> {
                JsonObject object = new JsonObject();
                map.forEach((key, value) -> object.add(String.valueOf(key), toJson(value)));
                yield object;
            }
            case List<?> list -> {
                JsonArray array = new JsonArray();
                list.forEach(value -> array.add(toJson(value)));
                yield array;
            }
            case int[] ints -> {
                JsonArray array = new JsonArray();
                for (int value : ints) {
                    array.add(value);
                }
                yield array;
            }
            // Text has no numbers of one byte, only flags.
            case Byte flag -> new JsonPrimitive(flag != 0);
            case Number number -> new JsonPrimitive(number);
            default -> new JsonPrimitive(String.valueOf(tree));
        };
    }

    /** Equality that looks into arrays, which component values may contain. */
    public static boolean same(Object one, Object other) {
        if (one instanceof Map<?, ?> left && other instanceof Map<?, ?> right) {
            return left.size() == right.size()
                    && left.entrySet().stream()
                            .allMatch(entry -> same(entry.getValue(), right.get(entry.getKey())));
        }
        if (one instanceof List<?> left && other instanceof List<?> right) {
            if (left.size() != right.size()) {
                return false;
            }
            for (int index = 0; index < left.size(); index++) {
                if (!same(left.get(index), right.get(index))) {
                    return false;
                }
            }
            return true;
        }
        return Objects.deepEquals(one, other);
    }
}
