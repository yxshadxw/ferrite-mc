package dev.ferrite.api.server;

import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import dev.ferrite.api.entity.FerriteEntity;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;
import org.bukkit.NamespacedKey;
import org.bukkit.advancement.Advancement;

/** The advancements of the data packs, asked for when a plugin first looks at them. */
final class Advancements {

    private Map<String, FerriteAdvancement> all;

    synchronized Map<String, FerriteAdvancement> known() {
        if (all == null) {
            if (!(find() instanceof JsonObject files)) {
                return Map.of();
            }
            all = new TreeMap<>();
            for (Map.Entry<String, JsonElement> file : files.entrySet()) {
                NamespacedKey key = NamespacedKey.fromString(file.getKey());
                if (key != null) {
                    all.put(file.getKey(), new FerriteAdvancement(this, key, file.getValue().getAsJsonObject()));
                }
            }
        }
        return all;
    }

    private static JsonElement find() {
        try {
            return FerriteEntity.find("advancement.all", new JsonObject());
        } catch (IllegalStateException noServer) {
            return null;
        }
    }

    Advancement get(NamespacedKey key) {
        return known().get(key.toString());
    }

    List<Advancement> all() {
        return List.copyOf(known().values());
    }
}
