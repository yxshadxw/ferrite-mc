package dev.ferrite.api.test;

import dev.ferrite.api.entity.FerriteEntity;
import dev.ferrite.api.world.FerriteWorld;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.UUID;
import org.bukkit.entity.Entity;
import org.bukkit.entity.EntityType;

/** Entities without a server behind them. */
public final class TestEntities {
    private TestEntities() {}

    public static Entity create(
            FerriteWorld world, UUID uuid, EntityType type, double x, double y, double z, int id) {
        Map<String, Object> saved = new LinkedHashMap<>();
        saved.put("Pos", List.of(x, y, z));
        saved.put("Rotation", List.of(0f, 0f));
        if (type.isAlive()) {
            saved.put("Health", 10f);
        }
        return FerriteEntity.local(world, uuid, type, id, saved);
    }
}
