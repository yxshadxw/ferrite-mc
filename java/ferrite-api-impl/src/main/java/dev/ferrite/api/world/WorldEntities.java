package dev.ferrite.api.world;

import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import dev.ferrite.api.FerriteRuntime;
import dev.ferrite.api.entity.FerriteEntity;
import dev.ferrite.api.item.FerriteItemNbt;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.UUID;
import java.util.function.Consumer;
import org.bukkit.Location;
import org.bukkit.entity.Entity;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Item;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.Projectile;
import org.bukkit.event.entity.CreatureSpawnEvent;
import org.bukkit.event.entity.EntitySpawnEvent;
import org.bukkit.event.entity.ItemSpawnEvent;
import org.bukkit.event.entity.ProjectileLaunchEvent;
import org.bukkit.util.BoundingBox;

/** The entities of a world that are not players: the server's, or in memory without one. */
final class WorldEntities {

    private final FerriteRuntime runtime;
    private final FerriteWorld world;
    /** Those of a world without a server. */
    private final Map<UUID, Entity> local = new LinkedHashMap<>();

    WorldEntities(FerriteRuntime runtime, FerriteWorld world) {
        this.runtime = runtime;
        this.world = world;
    }

    void register(Entity entity) {
        synchronized (this.local) {
            this.local.put(entity.getUniqueId(), entity);
        }
    }

    boolean unregister(UUID uuid) {
        synchronized (this.local) {
            return this.local.remove(uuid) != null;
        }
    }

    /** All of them, or those that touch {@code box}. */
    List<Entity> all(BoundingBox box) {
        List<Entity> found = new ArrayList<>();
        if (this.world.hosted()) {
            JsonObject request = new JsonObject();
            request.addProperty("world", this.world.getKey().asString());
            if (box != null) {
                com.google.gson.JsonArray corners = new com.google.gson.JsonArray();
                for (double corner : new double[] {
                    box.getMinX(), box.getMinY(), box.getMinZ(), box.getMaxX(), box.getMaxY(), box.getMaxZ()
                }) {
                    corners.add(corner);
                }
                request.add("box", corners);
            }
            JsonElement all = FerriteEntity.find("world.entities", request);
            for (JsonElement one : all == null ? new com.google.gson.JsonArray() : all.getAsJsonArray()) {
                Entity entity = FerriteEntity.of(this.runtime, one);
                if (entity != null) {
                    found.add(entity);
                }
            }
            return found;
        }
        synchronized (this.local) {
            this.local.values().removeIf(Entity::isDead);
            for (Entity entity : this.local.values()) {
                if (box == null || entity.getBoundingBox().overlaps(box)) {
                    found.add(entity);
                }
            }
        }
        return found;
    }

    Entity get(UUID uuid) {
        if (!this.world.hosted()) {
            synchronized (this.local) {
                return this.local.get(uuid);
            }
        }
        JsonObject request = new JsonObject();
        request.addProperty("uuid", uuid.toString());
        JsonElement found = FerriteEntity.find("entity.data", request);
        Entity entity = found == null ? null : FerriteEntity.of(this.runtime, found);
        return entity != null && this.world.equals(entity.getWorld()) ? entity : null;
    }

    /** An entity that is not in the world yet. */
    Entity make(EntityType type, Location at, UUID uuid, Map<String, Object> saved) {
        if (type == EntityType.PLAYER || type == EntityType.UNKNOWN || type.getKey() == null) {
            throw new IllegalArgumentException("Cannot spawn an entity of type " + type);
        }
        at.checkFinite();
        Map<String, Object> tree = new LinkedHashMap<>(saved);
        tree.put("Pos", List.of(at.getX(), at.getY(), at.getZ()));
        tree.put("Rotation", List.of(at.getYaw(), at.getPitch()));
        if (!this.world.hosted()) {
            if (type.isAlive()) {
                tree.putIfAbsent("Health", 20f);
            }
            return FerriteEntity.local(this.world, uuid, type, Math.abs(uuid.hashCode()), tree);
        }
        Entity made = FerriteEntity.draft(
                this.runtime, FerriteEntity.ask("entity.new", request(type, uuid, at, tree)));
        if (made == null) {
            throw new IllegalArgumentException("The server cannot make an entity of type " + type);
        }
        return made;
    }

    /** Brings an entity of {@link #make} into the world, unless a plugin keeps it out. */
    boolean add(Entity entity, CreatureSpawnEvent.SpawnReason reason) {
        if (this.runtime.isPrimaryThread()) {
            EntitySpawnEvent event = switch (entity) {
                case Item item -> new ItemSpawnEvent(item);
                case Projectile projectile -> new ProjectileLaunchEvent(projectile);
                case LivingEntity living -> new CreatureSpawnEvent(living, reason);
                default -> new EntitySpawnEvent(entity);
            };
            this.runtime.plugins().callEvent(event);
            if (event.isCancelled()) {
                entity.remove();
                return false;
            }
        }
        if (!this.world.hosted()) {
            register(entity);
            return true;
        }
        FerriteEntity.enter(entity, saved -> FerriteEntity.ask(
                "entity.spawn", request(entity.getType(), entity.getUniqueId(), entity.getLocation(), saved)));
        return true;
    }

    Entity spawn(
            EntityType type,
            Location at,
            UUID uuid,
            Map<String, Object> saved,
            Consumer<? super Entity> before,
            CreatureSpawnEvent.SpawnReason reason) {
        Entity entity = make(type, at, uuid, saved);
        if (before != null) {
            before.accept(entity);
        }
        add(entity, reason);
        return entity;
    }

    private JsonObject request(EntityType type, UUID uuid, Location at, Map<String, Object> saved) {
        JsonObject request = new JsonObject();
        request.addProperty("world", this.world.getKey().asString());
        request.addProperty("type", type.getKey().asString());
        request.addProperty("uuid", uuid.toString());
        request.addProperty("x", at.getX());
        request.addProperty("y", at.getY());
        request.addProperty("z", at.getZ());
        request.addProperty("nbt", FerriteItemNbt.writeTree(saved));
        return request;
    }

    /** The type whose entities are {@code of}. */
    static EntityType type(Class<?> of) {
        EntityType close = null;
        for (EntityType type : EntityType.values()) {
            Class<?> api = type.getEntityClass();
            if (api == of) {
                return type;
            }
            if (close == null && api != null && type != EntityType.PLAYER && of.isAssignableFrom(api)) {
                close = type;
            }
        }
        if (close == null) {
            throw new IllegalArgumentException("Cannot spawn an entity for " + of.getName());
        }
        return close;
    }
}
