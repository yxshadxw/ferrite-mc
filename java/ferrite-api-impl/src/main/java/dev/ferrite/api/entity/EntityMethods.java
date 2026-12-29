package dev.ferrite.api.entity;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import dev.ferrite.api.item.FerriteComponentCodec;
import dev.ferrite.api.item.FerriteItemNbt;
import dev.ferrite.api.item.FerriteItemTree;
import dev.ferrite.api.scheduler.FerriteEntityScheduler;
import dev.ferrite.api.world.FerriteWorld;
import io.papermc.paper.entity.LookAnchor;
import io.papermc.paper.math.Angle;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.Collection;
import java.util.HashMap;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Set;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ConcurrentHashMap;
import net.kyori.adventure.key.Key;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.event.HoverEvent;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer;
import org.bukkit.Art;
import org.bukkit.Bukkit;
import org.bukkit.Color;
import org.bukkit.DyeColor;
import org.bukkit.FluidCollisionMode;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.Registry;
import org.bukkit.attribute.Attribute;
import org.bukkit.attribute.AttributeInstance;
import org.bukkit.attribute.AttributeModifier;
import org.bukkit.block.Block;
import org.bukkit.block.BlockFace;
import org.bukkit.entity.AbstractArrow;
import org.bukkit.entity.AbstractCubeMob;
import org.bukkit.entity.AbstractVillager;
import org.bukkit.entity.Ageable;
import org.bukkit.entity.AnimalTamer;
import org.bukkit.entity.Animals;
import org.bukkit.entity.AreaEffectCloud;
import org.bukkit.entity.ArmorStand;
import org.bukkit.entity.Creeper;
import org.bukkit.entity.Damageable;
import org.bukkit.entity.Display;
import org.bukkit.entity.Entity;
import org.bukkit.entity.EntitySnapshot;
import org.bukkit.entity.Firework;
import org.bukkit.entity.Hanging;
import org.bukkit.entity.Horse;
import org.bukkit.entity.ItemFrame;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.Minecart;
import org.bukkit.entity.Mob;
import org.bukkit.entity.Painting;
import org.bukkit.entity.PiglinAbstract;
import org.bukkit.entity.Player;
import org.bukkit.entity.Pose;
import org.bukkit.entity.Projectile;
import org.bukkit.entity.Rabbit;
import org.bukkit.entity.Steerable;
import org.bukkit.entity.TNTPrimed;
import org.bukkit.entity.Tameable;
import org.bukkit.entity.TextDisplay;
import org.bukkit.entity.ThrownPotion;
import org.bukkit.entity.TropicalFish;
import org.bukkit.entity.Zoglin;
import org.bukkit.entity.Zombie;
import org.bukkit.event.entity.CreatureSpawnEvent;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.MerchantRecipe;
import org.bukkit.inventory.meta.FireworkMeta;
import org.bukkit.inventory.meta.PotionMeta;
import org.bukkit.metadata.MetadataValue;
import org.bukkit.permissions.PermissibleBase;
import org.bukkit.permissions.ServerOperator;
import org.bukkit.plugin.Plugin;
import org.bukkit.potion.PotionEffect;
import org.bukkit.potion.PotionEffectType;
import org.bukkit.projectiles.ProjectileSource;
import org.bukkit.util.BoundingBox;
import org.bukkit.util.RayTraceResult;
import org.bukkit.util.Transformation;
import org.bukkit.util.Vector;
import org.joml.Matrix4f;
import org.joml.Quaternionf;
import org.joml.Vector3f;

/** The methods of entities that do more than read or write one saved field. */
final class EntityMethods {

    /** What a method of an entity does. */
    @FunctionalInterface
    interface Call {
        Object run(FerriteEntity entity, Object[] args) throws Throwable;
    }

    private record Entry(Class<?> of, Call call) {}

    private record Wanted(Class<?> api, String name, int parameters) {}

    private static final List<String> PACKAGES = List.of(
            "org.bukkit.entity.", "org.bukkit.entity.minecart.", "io.papermc.paper.entity.");

    private static final Map<String, List<Entry>> CALLS = new HashMap<>();
    private static final Map<Wanted, List<Call>> FOUND = new ConcurrentHashMap<>();

    static {
        EntityFields.register();
        everything();
        looks();
        riding();
        living();
        mobs();
        things();
    }

    private EntityMethods() {}

    static Class<?> type(String name) {
        for (String in : PACKAGES) {
            try {
                return Class.forName(in + name);
            } catch (ClassNotFoundException elsewhere) {
                // The next package.
            }
        }
        throw new IllegalStateException("no entity type " + name);
    }

    static Method method(Class<?> of, String name, int parameters) {
        for (Method method : of.getMethods()) {
            if (method.getName().equals(name) && method.getParameterCount() == parameters && !method.isBridge()) {
                return method;
            }
        }
        throw new IllegalStateException(of.getSimpleName() + " has no " + name + " with " + parameters);
    }

    static void on(Class<?> of, String name, int parameters, Call call) {
        List<Entry> entries = CALLS.computeIfAbsent(name + "/" + parameters, key -> new ArrayList<>());
        entries.removeIf(entry -> entry.of == of);
        entries.add(new Entry(of, call));
    }

    /** What the method does for entities of the type {@code api}; {@code null} when nothing does. */
    static Call find(Class<?> api, Method method) {
        Wanted wanted = new Wanted(api, method.getName(), method.getParameterCount());
        List<Call> found = FOUND.get(wanted);
        if (found == null) {
            Entry best = null;
            for (Entry entry : CALLS.getOrDefault(wanted.name + "/" + wanted.parameters, List.of())) {
                if (entry.of.isAssignableFrom(api) && (best == null || best.of.isAssignableFrom(entry.of))) {
                    best = entry;
                }
            }
            found = best == null ? List.of() : List.of(best.call);
            FOUND.put(wanted, found);
        }
        return found.isEmpty() ? null : found.getFirst();
    }

    private static UUID id(Object entity) {
        return entity == null ? null : ((Entity) entity).getUniqueId();
    }

    private static Object saved(UUID id) {
        return id == null ? null : FerriteItemTree.fromUuid(id);
    }

    private static Entity other(FerriteEntity entity, String field) {
        UUID id = FerriteItemTree.toUuid(entity.get(field));
        return id == null ? null : entity.runtime().server().getEntity(id);
    }

    private static JsonObject request(String name, Number value) {
        JsonObject request = new JsonObject();
        request.addProperty(name, value);
        return request;
    }

    // --- Entity ---

    private static void everything() {
        Class<Entity> of = Entity.class;
        on(Object.class, "equals", 1, (e, a) ->
                a[0] instanceof Entity other && !(other instanceof Player) && e.uuid().equals(other.getUniqueId()));
        on(Object.class, "hashCode", 0, (e, a) -> e.uuid().hashCode());
        on(Object.class, "toString", 0, (e, a) -> e.toString());
        on(of, "getUniqueId", 0, (e, a) -> e.uuid());
        on(of, "getEntityId", 0, (e, a) -> e.networkId());
        on(of, "getType", 0, (e, a) -> e.type());
        on(of, "getServer", 0, (e, a) -> Bukkit.getServer());
        on(of, "getWorld", 0, (e, a) -> e.world());
        on(of, "getLocation", 0, (e, a) -> e.location());
        on(of, "getLocation", 1, (e, a) -> {
            Location at = e.location();
            return a[0] == null ? null : ((Location) a[0]).set(at.getX(), at.getY(), at.getZ()).setRotation(at.getYaw(), at.getPitch());
        });
        on(of, "getX", 0, (e, a) -> e.numbers("Pos", 3)[0]);
        on(of, "getY", 0, (e, a) -> e.numbers("Pos", 3)[1]);
        on(of, "getZ", 0, (e, a) -> e.numbers("Pos", 3)[2]);
        on(of, "getYaw", 0, (e, a) -> (float) e.numbers("Rotation", 2)[0]);
        on(of, "getPitch", 0, (e, a) -> (float) e.numbers("Rotation", 2)[1]);
        on(of, "getVelocity", 0, (e, a) -> e.velocity());
        on(of, "setVelocity", 1, (e, a) -> {
            e.velocity((Vector) a[0]);
            return null;
        });
        for (int count = 1; count <= 3; count++) {
            on(of, "teleport", count, (e, a) -> e.place(target(a[0])));
        }
        on(of, "teleportAsync", 3, (e, a) -> CompletableFuture.completedFuture(e.place(target(a[0]))));
        on(of, "spawnAt", 2, (e, a) -> spawn(e, (Location) a[0], e.uuid()) != null);
        on(of, "setRotation", 2, (e, a) -> {
            Location at = e.location();
            float yaw = a[0] instanceof Angle turn ? turn.degrees() + (turn.relative() ? at.getYaw() : 0) : (float) a[0];
            float pitch = a[1] instanceof Angle turn ? turn.degrees() + (turn.relative() ? at.getPitch() : 0) : (float) a[1];
            e.place(at.setRotation(yaw, pitch));
            return null;
        });
        on(of, "lookAt", 4, (e, a) -> {
            lookAt(e, (double) a[0], (double) a[1], (double) a[2], a[3] == LookAnchor.EYES);
            return null;
        });
        on(of, "getWidth", 0, (e, a) -> size(e, "width"));
        on(of, "getHeight", 0, (e, a) -> size(e, "height"));
        on(of, "getBoundingBox", 0, (e, a) -> {
            Location at = e.location();
            double half = size(e, "width") / 2;
            return new BoundingBox(
                    at.getX() - half, at.getY(), at.getZ() - half,
                    at.getX() + half, at.getY() + size(e, "height"), at.getZ() + half);
        });
        on(of, "isValid", 0, (e, a) -> e.valid());
        on(of, "isInWorld", 0, (e, a) -> e.live() && e.valid());
        on(of, "isTicking", 0, (e, a) -> e.live() && e.valid());
        on(of, "isDead", 0, (e, a) -> !e.valid()
                || LivingEntity.class.isAssignableFrom(e.api()) && e.number("Health", 1) <= 0);
        on(of, "remove", 0, (e, a) -> {
            e.remove();
            return null;
        });
        on(of, "isPersistent", 0, (e, a) -> !e.flag("Paper.Fleeting"));
        on(of, "setPersistent", 1, (e, a) -> {
            e.put("Paper.Fleeting", (boolean) a[0] ? null : (byte) 1);
            return null;
        });
        on(of, "getMaxFireTicks", 0, (e, a) -> 20);
        on(of, "getMaxFreezeTicks", 0, (e, a) -> 140);
        on(of, "isFrozen", 0, (e, a) -> e.number("TicksFrozen", 0) >= 140);
        on(of, "isInvisible", 0, (e, a) -> e.flag("Invisible"));
        on(of, "setInvisible", 1, (e, a) -> {
            e.put("Invisible", (byte) ((boolean) a[0] ? 1 : 0));
            return null;
        });
        on(of, "isInvulnerableTo", 1, (e, a) -> e.flag("Invulnerable"));
        on(of, "getScoreboardTags", 0, (e, a) -> Set.copyOf(tags(e)));
        on(of, "addScoreboardTag", 1, (e, a) -> {
            List<Object> tags = tags(e);
            if (tags.size() >= 1024 || tags.contains(Objects.requireNonNull(a[0], "tag"))) {
                return false;
            }
            tags.add(a[0]);
            e.put("Tags", tags);
            return true;
        });
        on(of, "removeScoreboardTag", 1, (e, a) -> {
            List<Object> tags = tags(e);
            boolean had = tags.remove(a[0]);
            if (had) {
                e.put("Tags", tags);
            }
            return had;
        });
        on(of, "getScoreboardEntryName", 0, (e, a) -> e.uuid().toString());
        on(of, "customName", 0, (e, a) -> customName(e));
        on(of, "customName", 1, (e, a) -> {
            e.put("CustomName", a[0] == null ? null : FerriteItemTree.fromText((Component) a[0]));
            return null;
        });
        on(of, "getCustomName", 0, (e, a) -> {
            Component name = customName(e);
            return name == null ? null : LegacyComponentSerializer.legacySection().serialize(name);
        });
        on(of, "setCustomName", 1, (e, a) -> {
            String name = (String) a[0];
            e.put("CustomName", name == null || name.isEmpty()
                    ? null
                    : FerriteItemTree.fromText(LegacyComponentSerializer.legacySection().deserialize(name)));
            return null;
        });
        on(of, "name", 0, (e, a) -> name(e));
        on(of, "teamDisplayName", 0, (e, a) -> name(e));
        on(of, "getName", 0, (e, a) -> {
            JsonElement name = e.about("name");
            return customName(e) == null && name != null
                    ? name.getAsString()
                    : PlainTextComponentSerializer.plainText().serialize(name(e));
        });
        on(of, "asHoverEvent", 1, (e, a) -> hover(e, a[0]));
        on(of, "getPersistentDataContainer", 0, (e, a) -> e.stored());
        on(of, "getScheduler", 0, (e, a) -> new FerriteEntityScheduler(e.runtime().scheduler(), e.self()));
        on(of, "spigot", 0, (e, a) -> new Entity.Spigot());
        on(of, "getMetadata", 1, (e, a) -> e.runtime().entityMetadata().getMetadata(e.self(), (String) a[0]));
        on(of, "hasMetadata", 1, (e, a) -> e.runtime().entityMetadata().hasMetadata(e.self(), (String) a[0]));
        on(of, "setMetadata", 2, (e, a) -> {
            e.runtime().entityMetadata().setMetadata(e.self(), (String) a[0], (MetadataValue) a[1]);
            return null;
        });
        on(of, "removeMetadata", 2, (e, a) -> {
            e.runtime().entityMetadata().removeMetadata(e.self(), (String) a[0], (Plugin) a[1]);
            return null;
        });
        for (int count = 1; count <= 2; count++) {
            // An entity reads no messages.
            on(of, "sendMessage", count, (e, a) -> null);
        }
        permissions();
        on(of, "getNearbyEntities", 3, (e, a) -> {
            List<Entity> near = new ArrayList<>(e.world().getNearbyEntities(
                    e.self().getBoundingBox().expand((double) a[0], (double) a[1], (double) a[2])));
            near.remove(e.self());
            return near;
        });
        on(of, "createSnapshot", 0, (e, a) -> snapshot(e.type(), e.saved()));
        on(of, "getAsString", 0, (e, a) -> FerriteItemTree.toJson(e.saved()).toString());
        on(of, "copy", 0, (e, a) -> spawn(e, e.location(), UUID.randomUUID()));
        on(of, "copy", 1, (e, a) -> spawn(e, (Location) a[0], UUID.randomUUID()));
        on(of, "getSpawnCategory", 0, (e, a) -> {
            JsonElement category = e.about("category");
            for (var known : org.bukkit.entity.SpawnCategory.values()) {
                if (category != null && known.name().equalsIgnoreCase(category.getAsString())) {
                    return known;
                }
            }
            return org.bukkit.entity.SpawnCategory.MISC;
        });
        on(of, "getTrackedBy", 0, (e, a) -> watchers(e));
        on(of, "getTrackedPlayers", 0, (e, a) -> watchers(e));
        on(of, "isTrackedBy", 1, (e, a) -> watchers(e).contains(a[0]));
        on(of, "isVisibleByDefault", 0, (e, a) -> !e.runtime().entityMetadata().hidden().contains(e.uuid()));
        on(of, "setVisibleByDefault", 1, (e, a) -> {
            e.runtime().entityMetadata().visible(e.self(), (boolean) a[0]);
            return null;
        });
        on(of, "getLastDamageCause", 0, (e, a) -> e.runtime().entityMetadata().lastDamage(e.uuid()));
        on(of, "setLastDamageCause", 1, (e, a) -> {
            e.runtime().entityMetadata().lastDamage(e.uuid(), (org.bukkit.event.entity.EntityDamageEvent) a[0]);
            return null;
        });
        on(of, "getOrigin", 0, (e, a) -> {
            double[] at = e.numbers("Paper.Origin", 3);
            return e.get("Paper.Origin") == null ? null : new Location(e.world(), at[0], at[1], at[2]);
        });
        on(of, "getEntitySpawnReason", 0, (e, a) -> e.get("Paper.SpawnReason") instanceof String reason
                ? CreatureSpawnEvent.SpawnReason.valueOf(reason)
                : CreatureSpawnEvent.SpawnReason.DEFAULT);
        on(of, "fromMobSpawner", 0, (e, a) -> "SPAWNER".equals(e.get("Paper.SpawnReason")));
    }

    private static Location target(Object to) {
        return to instanceof Entity entity ? entity.getLocation() : (Location) to;
    }

    private static List<Object> tags(FerriteEntity entity) {
        return new ArrayList<>(FerriteItemTree.list(entity.get("Tags")));
    }

    private static Component customName(FerriteEntity entity) {
        Object name = entity.get("CustomName");
        return name == null ? null : FerriteItemTree.toText(name);
    }

    private static Component name(FerriteEntity entity) {
        Component name = customName(entity);
        return name != null ? name : Component.translatable(entity.type().translationKey());
    }

    @SuppressWarnings("unchecked")
    private static HoverEvent<HoverEvent.ShowEntity> hover(FerriteEntity entity, Object change) {
        HoverEvent.ShowEntity shown =
                HoverEvent.ShowEntity.showEntity(entity.type().getKey(), entity.uuid(), name(entity));
        return HoverEvent.showEntity(
                ((java.util.function.UnaryOperator<HoverEvent.ShowEntity>) change).apply(shown));
    }

    private static double size(FerriteEntity entity, String side) {
        JsonElement size = entity.about(side);
        return size == null ? side.equals("width") ? 0.6 : 1.8 : size.getAsDouble();
    }

    private static Set<Player> watchers(FerriteEntity entity) {
        Set<Player> watchers = new HashSet<>();
        Location at = entity.location();
        int range = at.getWorld().getViewDistance() * 16;
        for (Player player : at.getWorld().getPlayers()) {
            if (player.getLocation().distanceSquared(at) <= range * range && player.canSee(entity.self())) {
                watchers.add(player);
            }
        }
        return watchers;
    }

    private static Entity spawn(FerriteEntity entity, Location at, UUID uuid) {
        FerriteWorld world = at.getWorld() == null ? entity.world() : (FerriteWorld) at.getWorld();
        return world.spawn(entity.type(), at, uuid, without(entity.saved()), null, CreatureSpawnEvent.SpawnReason.CUSTOM);
    }

    /** Saved data without what makes it this one entity in this one place. */
    static Map<String, Object> without(Map<String, Object> saved) {
        Map<String, Object> copy = new LinkedHashMap<>(saved);
        List.of("id", "UUID", "Pos", "Rotation", "Passengers", "block_pos").forEach(copy::remove);
        return copy;
    }

    static EntitySnapshot snapshot(org.bukkit.entity.EntityType type, Map<String, Object> saved) {
        Map<String, Object> kept = without(saved);
        return new EntitySnapshot() {
            @Override
            public Entity createEntity(org.bukkit.World world) {
                return createEntity(new Location(world, 0, 0, 0));
            }

            @Override
            public Entity createEntity(Location at) {
                return ((FerriteWorld) at.getWorld())
                        .spawn(type, at, UUID.randomUUID(), kept, null, CreatureSpawnEvent.SpawnReason.CUSTOM);
            }

            @Override
            public org.bukkit.entity.EntityType getEntityType() {
                return type;
            }

            @Override
            public String getAsString() {
                Map<String, Object> full = new LinkedHashMap<>(kept);
                full.put("id", type.getKey().toString());
                return FerriteItemTree.toJson(full).toString();
            }
        };
    }

    private static void permissions() {
        for (Method method : org.bukkit.permissions.Permissible.class.getMethods()) {
            if (method.isDefault()) {
                continue;
            }
            // One table entry stands for all methods of a name, so the types choose among them.
            on(Entity.class, method.getName(), method.getParameterCount(), (e, a) -> {
                PermissibleBase rights = new PermissibleBase((ServerOperator) e.self()) {
                    @Override
                    public boolean isOp() {
                        return false;
                    }
                };
                for (Method one : PermissibleBase.class.getMethods()) {
                    if (one.getName().equals(method.getName()) && fits(one.getParameterTypes(), a)) {
                        return one.invoke(rights, a);
                    }
                }
                return null;
            });
        }
        on(Entity.class, "isOp", 0, (e, a) -> false);
        on(Entity.class, "setOp", 1, (e, a) -> null);
        on(Entity.class, "recalculatePermissions", 0, (e, a) -> null);
    }

    private static boolean fits(Class<?>[] types, Object[] args) {
        if (types.length != args.length) {
            return false;
        }
        for (int index = 0; index < types.length; index++) {
            if (args[index] != null && !types[index].isPrimitive() && !types[index].isInstance(args[index])) {
                return false;
            }
        }
        return true;
    }

    // --- Where it is and what it sees ---

    private static void looks() {
        Class<Entity> of = Entity.class;
        on(of, "isInWater", 0, (e, a) -> inside(e) == Material.WATER);
        on(of, "isInLava", 0, (e, a) -> inside(e) == Material.LAVA);
        on(of, "isInPowderedSnow", 0, (e, a) -> inside(e) == Material.POWDER_SNOW);
        on(of, "isUnderWater", 0, (e, a) -> eye(e).getBlock().getType() == Material.WATER);
        on(of, "isInRain", 0, (e, a) -> e.world().hasStorm()
                && e.world().getHighestBlockYAt(e.location()) < e.location().getBlockY());
        on(of, "getFacing", 0, (e, a) -> facing(e.location().getYaw()));
        on(of, "getPose", 0, (e, a) -> e.flag("FallFlying") ? Pose.FALL_FLYING : e.flag("Sleeping") ? Pose.SLEEPING : Pose.STANDING);
        on(of, "isSneaking", 0, (e, a) -> false);
        on(of, "setSneaking", 1, (e, a) -> null);
        on(of, "collidesAt", 1, (e, a) -> {
            Location to = (Location) a[0];
            Location at = e.location();
            return blocked(to.getWorld() == null ? e.world() : to.getWorld(),
                    e.self().getBoundingBox().shift(to.getX() - at.getX(), to.getY() - at.getY(), to.getZ() - at.getZ()));
        });
        on(of, "wouldCollideUsing", 1, (e, a) -> blocked(e.world(), (BoundingBox) a[0]));

        Class<LivingEntity> living = LivingEntity.class;
        on(living, "getEyeHeight", 0, (e, a) -> eyeHeight(e));
        on(living, "getEyeHeight", 1, (e, a) -> eyeHeight(e));
        on(living, "getEyeLocation", 0, (e, a) -> eye(e));
        on(living, "hasLineOfSight", 1, (e, a) -> {
            Location to = a[0] instanceof LivingEntity other ? other.getEyeLocation() : target(a[0]);
            Location eye = eye(e);
            if (to.getWorld() != null && !to.getWorld().equals(eye.getWorld())) {
                return false;
            }
            Vector way = to.toVector().subtract(eye.toVector());
            double far = way.length();
            return far < 1e-6 || eye.getWorld()
                    .rayTraceBlocks(eye, way.normalize(), far, FluidCollisionMode.NEVER, true) == null;
        });
        on(living, "rayTraceBlocks", 2, (e, a) -> sight(e, ((Number) a[0]).doubleValue(), (FluidCollisionMode) a[1]));
        on(living, "getTargetBlockExact", 2, (e, a) -> {
            RayTraceResult hit = sight(e, ((Number) a[0]).doubleValue(), (FluidCollisionMode) a[1]);
            return hit == null ? null : hit.getHitBlock();
        });
        on(living, "getLineOfSight", 2, (e, a) -> line(e, a[0], (int) a[1]));
        on(living, "getTargetBlock", 2, (e, a) -> {
            if (a[0] instanceof Integer far) {
                RayTraceResult hit = sight(
                        e, far, ((com.destroystokyo.paper.block.TargetBlockInfo.FluidMode) a[1]).bukkit);
                return hit == null ? null : hit.getHitBlock();
            }
            return line(e, a[0], (int) a[1]).getLast();
        });
        on(living, "getLastTwoTargetBlocks", 2, (e, a) -> {
            List<Block> line = line(e, a[0], (int) a[1]);
            return line.subList(Math.max(0, line.size() - 2), line.size());
        });
        on(living, "rayTraceEntities", 2, (e, a) -> {
            Location eye = eye(e);
            return eye.getWorld().rayTraceEntities(
                    eye, eye.getDirection(), (int) a[0], other -> !other.equals(e.self()));
        });
        on(living, "getTargetEntity", 2, (e, a) -> {
            Location eye = eye(e);
            RayTraceResult hit = eye.getWorld().rayTraceEntities(
                    eye, eye.getDirection(), (int) a[0], other -> !other.equals(e.self()));
            return hit == null ? null : hit.getHitEntity();
        });
        for (int count : new int[] {1, 3}) {
            on(Mob.class, "lookAt", count, (e, a) -> {
                Location to = a[0] instanceof LivingEntity other ? other.getEyeLocation() : target(a[0]);
                lookAt(e, to.getX(), to.getY(), to.getZ(), true);
                return null;
            });
        }
    }

    private static void lookAt(FerriteEntity entity, double x, double y, double z, boolean eyes) {
        Location from = eyes ? eye(entity) : entity.location();
        Location at = entity.location();
        at.setDirection(new Vector(x - from.getX(), y - from.getY(), z - from.getZ()));
        entity.place(at);
    }

    private static Material inside(FerriteEntity entity) {
        return entity.location().getBlock().getType();
    }

    private static double eyeHeight(FerriteEntity entity) {
        JsonElement eye = entity.about("eye_height");
        return eye != null ? eye.getAsDouble() : size(entity, "height") * 0.85;
    }

    private static Location eye(FerriteEntity entity) {
        return entity.location().add(0, eyeHeight(entity), 0);
    }

    private static RayTraceResult sight(FerriteEntity entity, double far, FluidCollisionMode fluids) {
        Location eye = eye(entity);
        return eye.getWorld().rayTraceBlocks(
                eye, eye.getDirection(), far, fluids == null ? FluidCollisionMode.NEVER : fluids, false);
    }

    private static List<Block> line(FerriteEntity entity, Object transparent, int far) {
        Set<?> through = (Set<?>) transparent;
        Location at = eye(entity);
        Vector step = at.getDirection().multiply(0.25);
        List<Block> line = new ArrayList<>();
        for (int steps = 0; steps <= Math.max(0, far) * 4; steps++, at.add(step)) {
            Block block = at.getBlock();
            if (!line.isEmpty() && line.getLast().equals(block)) {
                continue;
            }
            line.add(block);
            if (through == null ? !block.isEmpty() : !through.contains(block.getType())) {
                break;
            }
        }
        return line;
    }

    private static boolean blocked(org.bukkit.World world, BoundingBox box) {
        for (int x = (int) Math.floor(box.getMinX()); x < box.getMaxX(); x++) {
            for (int y = (int) Math.floor(box.getMinY()) - 1; y < box.getMaxY(); y++) {
                for (int z = (int) Math.floor(box.getMinZ()); z < box.getMaxZ(); z++) {
                    Block block = world.getBlockAt(x, y, z);
                    BoundingBox local = box.clone().shift(-x, -y, -z);
                    if (!block.isPassable() && block.getCollisionShape().overlaps(local)) {
                        return true;
                    }
                }
            }
        }
        return false;
    }

    private static BlockFace facing(float yaw) {
        return switch (Math.floorMod(Math.round(yaw / 90f), 4)) {
            case 0 -> BlockFace.SOUTH;
            case 1 -> BlockFace.WEST;
            case 2 -> BlockFace.NORTH;
            default -> BlockFace.EAST;
        };
    }

    // --- Riding and leashes ---

    private static void riding() {
        Class<Entity> of = Entity.class;
        on(of, "getPassengers", 0, (e, a) -> e.others("passengers"));
        on(of, "getPassenger", 0, (e, a) -> e.others("passengers").stream().findFirst().orElse(null));
        on(of, "isEmpty", 0, (e, a) -> e.others("passengers").isEmpty());
        on(of, "addPassenger", 1, (e, a) -> mount(e, (Entity) a[0]));
        on(of, "setPassenger", 1, (e, a) -> {
            e.others("passengers").forEach(EntityMethods::dismount);
            return mount(e, (Entity) a[0]);
        });
        on(of, "removePassenger", 1, (e, a) -> e.others("passengers").contains(a[0]) && dismount((Entity) a[0]));
        on(of, "eject", 0, (e, a) -> {
            List<Entity> riders = e.others("passengers");
            riders.forEach(EntityMethods::dismount);
            return !riders.isEmpty();
        });
        on(of, "getVehicle", 0, (e, a) -> vehicle(e));
        on(of, "isInsideVehicle", 0, (e, a) -> e.about("vehicle") != null);
        on(of, "leaveVehicle", 0, (e, a) -> e.about("vehicle") != null && dismount(e.self()));

        for (Class<?> leashed : List.of(LivingEntity.class, io.papermc.paper.entity.Leashable.class)) {
            on(leashed, "isLeashed", 0, (e, a) -> e.get("leash") != null);
            on(leashed, "getLeashHolder", 0, (e, a) -> {
                Entity holder = other(e, "leash.UUID");
                if (holder == null) {
                    throw new IllegalStateException("Entity not leashed");
                }
                return holder;
            });
            on(leashed, "setLeashHolder", 1, (e, a) -> {
                if (a[0] instanceof Player || a[0] == null || FerriteEntity.behind(a[0]) != null) {
                    e.put("leash", a[0] == null ? null : Map.of("UUID", saved(id(a[0]))));
                    return true;
                }
                return false;
            });
        }
    }

    private static Entity vehicle(FerriteEntity entity) {
        JsonElement vehicle = entity.about("vehicle");
        return vehicle == null ? null : entity.runtime().server().getEntity(UUID.fromString(vehicle.getAsString()));
    }

    private static boolean mount(FerriteEntity vehicle, Entity rider) {
        JsonObject request = new JsonObject();
        request.addProperty("rider", rider.getUniqueId().toString());
        JsonElement answer = vehicle.call("entity.mount", request);
        return answer != null && answer.getAsJsonObject().get("done").getAsBoolean();
    }

    /** Takes a rider, who may be a player, off what they ride. */
    static boolean dismount(Entity rider) {
        JsonObject request = new JsonObject();
        request.addProperty("uuid", rider.getUniqueId().toString());
        return FerriteEntity.call("entity.dismount", request.toString())
                .getAsJsonObject()
                .get("done")
                .getAsBoolean();
    }

    // --- Health, effects, attributes ---

    private static void living() {
        Class<Damageable> hurt = Damageable.class;
        on(hurt, "getHealth", 0, (e, a) -> e.number("Health", 0));
        on(hurt, "setHealth", 1, (e, a) -> {
            double health = (double) a[0];
            if (!(health >= 0) || health > maxHealth(e)) {
                throw new IllegalArgumentException(
                        "Health value (" + health + ") must be between 0 and " + maxHealth(e));
            }
            if (health == 0 && e.live()) {
                e.call("entity.kill", new JsonObject());
                e.set("Health", 0f);
            } else {
                e.put("Health", (float) health);
            }
            return null;
        });
        on(hurt, "heal", 2, (e, a) -> {
            e.put("Health", (float) Math.min(maxHealth(e), e.number("Health", 0) + (double) a[0]));
            return null;
        });
        on(hurt, "getMaxHealth", 0, (e, a) -> maxHealth(e));
        on(hurt, "setMaxHealth", 1, (e, a) -> {
            attribute(e, Attribute.MAX_HEALTH).setBaseValue((double) a[0]);
            return null;
        });
        on(hurt, "resetMaxHealth", 0, (e, a) -> {
            AttributeInstance most = attribute(e, Attribute.MAX_HEALTH);
            most.setBaseValue(most.getDefaultValue());
            return null;
        });
        for (int count = 1; count <= 2; count++) {
            on(hurt, "damage", count, (e, a) -> {
                JsonObject request = request("amount", (double) a[0]);
                Entity by = a.length < 2 || a[1] == null
                        ? null
                        : a[1] instanceof Entity entity
                                ? entity
                                : ((org.bukkit.damage.DamageSource) a[1]).getCausingEntity();
                if (by != null) {
                    request.addProperty("by", by.getUniqueId().toString());
                }
                e.call("entity.damage", request);
                return null;
            });
        }
        on(hurt, "kill", 1, (e, a) -> {
            e.call("entity.kill", new JsonObject());
            return null;
        });

        Class<LivingEntity> of = LivingEntity.class;
        on(of, "getMaximumAir", 0, (e, a) -> 300);
        on(of, "getMaximumNoDamageTicks", 0, (e, a) -> 20);
        on(of, "isCollidable", 0, (e, a) -> true);
        on(of, "isSleeping", 0, (e, a) -> e.get("sleeping_pos") != null || e.flag("Sleeping"));
        on(of, "isSwimming", 0, (e, a) -> false);
        on(of, "isRiptiding", 0, (e, a) -> false);
        on(of, "isClimbing", 0, (e, a) -> org.bukkit.Tag.CLIMBABLE.isTagged(inside(e)));
        on(of, "getBodyYaw", 0, (e, a) -> e.location().getYaw());
        on(of, "setBodyYaw", 1, (e, a) -> {
            Location at = e.location();
            at.setYaw((float) a[0]);
            e.place(at);
            return null;
        });
        on(of, "getKiller", 0, (e, a) -> other(e, "last_hurt_by_player") instanceof Player player ? player : null);
        on(of, "setKiller", 1, (e, a) -> {
            e.put("last_hurt_by_player", saved(id(a[0])));
            e.put("last_hurt_by_player_memory_time", a[0] == null ? null : 100);
            return null;
        });
        on(of, "getEquipment", 0, (e, a) -> new FerriteEntityEquipment(e));
        on(of, "canUseEquipmentSlot", 1, (e, a) -> true);
        on(of, "knockback", 3, (e, a) -> {
            Vector away = new Vector((double) a[1], 0, (double) a[2]);
            if (away.lengthSquared() > 0) {
                Vector old = e.velocity();
                Vector push = away.normalize().multiply((double) a[0]);
                e.velocity(new Vector(
                        old.getX() / 2 - push.getX(),
                        e.flag("OnGround") ? Math.min(0.4, old.getY() / 2 + (double) a[0]) : old.getY(),
                        old.getZ() / 2 - push.getZ()));
            }
            return null;
        });

        on(of, "getActivePotionEffects", 0, (e, a) -> effects(e));
        on(of, "hasPotionEffect", 1, (e, a) -> effect(e, a[0]) != null);
        on(of, "getPotionEffect", 1, (e, a) -> effect(e, a[0]));
        on(of, "addPotionEffect", 1, (e, a) -> affect(e, (PotionEffect) a[0]));
        on(of, "addPotionEffect", 2, (e, a) -> affect(e, (PotionEffect) a[0]));
        on(of, "addPotionEffects", 1, (e, a) -> {
            boolean all = true;
            for (Object effect : (Collection<?>) a[0]) {
                all &= affect(e, (PotionEffect) effect);
            }
            return all;
        });
        on(of, "removePotionEffect", 1, (e, a) -> {
            cure(e, (PotionEffectType) a[0]);
            return null;
        });
        on(of, "clearActivePotionEffects", 0, (e, a) -> {
            List<PotionEffect> effects = effects(e);
            effects.forEach(effect -> cure(e, effect.getType()));
            return !effects.isEmpty();
        });

        on(of, "getAttribute", 1, (e, a) -> attribute(e, (Attribute) a[0]));
        on(of, "registerAttribute", 1, (e, a) -> null);
        on(of, "launchProjectile", 3, (e, a) -> launch(e.self(), eye(e), a));
    }

    /** Shoots a projectile from the eyes of {@code shooter}, who may be a player. */
    @SuppressWarnings("unchecked")
    static Projectile launch(Entity shooter, Location eye, Object[] args) {
        Vector speed = args[1] == null ? eye.getDirection().multiply(1.5) : (Vector) args[1];
        return ((FerriteWorld) eye.getWorld()).spawn(eye, (Class<Projectile>) args[0], projectile -> {
            projectile.setShooter((ProjectileSource) shooter);
            projectile.setVelocity(speed);
            if (args[2] != null) {
                ((java.util.function.Consumer<Projectile>) args[2]).accept(projectile);
            }
        });
    }

    private static double maxHealth(FerriteEntity entity) {
        AttributeInstance most = attribute(entity, Attribute.MAX_HEALTH);
        return most == null ? 20 : most.getValue();
    }

    private static List<PotionEffect> effects(FerriteEntity entity) {
        List<PotionEffect> effects = new ArrayList<>();
        for (Object tree : FerriteItemTree.list(entity.get("active_effects"))) {
            if (FerriteComponentCodec.read(PotionEffect.class, tree) instanceof PotionEffect effect) {
                effects.add(effect);
            }
        }
        return effects;
    }

    private static PotionEffect effect(FerriteEntity entity, Object type) {
        return effects(entity).stream()
                .filter(effect -> effect.getType().equals(type))
                .findFirst()
                .orElse(null);
    }

    private static boolean affect(FerriteEntity entity, PotionEffect effect) {
        PotionEffect old = effect(entity, effect.getType());
        if (old != null && (old.getAmplifier() > effect.getAmplifier()
                || old.getAmplifier() == effect.getAmplifier() && !old.isShorterThan(effect))) {
            return false;
        }
        List<Object> all = new ArrayList<>(FerriteItemTree.list(entity.get("active_effects")));
        String key = effect.getType().getKey().toString();
        all.removeIf(tree -> key.equals(FerriteItemTree.map(tree).get("id")));
        all.add(FerriteComponentCodec.write(PotionEffect.class, effect));
        if (entity.live()) {
            JsonObject request = request("effect", effect.getType().getId());
            request.addProperty("ticks", effect.getDuration());
            request.addProperty("amplifier", effect.getAmplifier());
            entity.call("entity.effect_add", request);
            entity.set("active_effects", all);
        } else {
            entity.put("active_effects", all);
        }
        return true;
    }

    private static void cure(FerriteEntity entity, PotionEffectType type) {
        List<Object> left = new ArrayList<>(FerriteItemTree.list(entity.get("active_effects")));
        String key = type.getKey().toString();
        if (!left.removeIf(tree -> key.equals(FerriteItemTree.map(tree).get("id")))) {
            return;
        }
        if (entity.live()) {
            entity.call("entity.effect_remove", request("effect", type.getId()));
            entity.set("active_effects", left);
        } else {
            entity.put("active_effects", left);
        }
    }

    private static AttributeInstance attribute(FerriteEntity entity, Attribute attribute) {
        String name = attribute.getKey().toString();
        JsonElement defaults = entity.about("attributes");
        JsonElement usual = defaults == null ? null : defaults.getAsJsonObject().get(name);
        Map<String, Object> saved = null;
        for (Object one : FerriteItemTree.list(entity.get("attributes"))) {
            if (name.equals(FerriteItemTree.map(one).get("id"))) {
                saved = FerriteItemTree.map(one);
            }
        }
        if (usual == null && saved == null && defaults != null) {
            // Entities of this type do not have it.
            return null;
        }
        double base = usual != null ? usual.getAsDouble() : 20;
        FerriteAttributeInstance[] made = new FerriteAttributeInstance[1];
        boolean[] ready = new boolean[1];
        made[0] = new FerriteAttributeInstance(attribute, base, () -> {
            if (ready[0]) {
                save(entity, made[0]);
            }
        });
        if (saved != null) {
            if (saved.get("base") instanceof Number number) {
                made[0].setBaseValue(number.doubleValue());
            }
            for (Object one : FerriteItemTree.list(saved.get("modifiers"))) {
                Map<String, Object> modifier = FerriteItemTree.map(one);
                NamespacedKey id = NamespacedKey.fromString(String.valueOf(modifier.get("id")));
                if (id != null && modifier.get("amount") instanceof Number amount) {
                    made[0].addModifier(new AttributeModifier(
                            id, amount.doubleValue(), operation(modifier.get("operation"))));
                }
            }
        }
        ready[0] = true;
        return made[0];
    }

    private static AttributeModifier.Operation operation(Object name) {
        return switch (String.valueOf(name)) {
            case "add_multiplied_base" -> AttributeModifier.Operation.ADD_SCALAR;
            case "add_multiplied_total" -> AttributeModifier.Operation.MULTIPLY_SCALAR_1;
            default -> AttributeModifier.Operation.ADD_NUMBER;
        };
    }

    private static void save(FerriteEntity entity, AttributeInstance attribute) {
        List<Object> modifiers = new ArrayList<>();
        for (AttributeModifier modifier : attribute.getModifiers()) {
            modifiers.add(Map.of(
                    "id", modifier.getKey().toString(),
                    "amount", modifier.getAmount(),
                    "operation", switch (modifier.getOperation()) {
                        case ADD_NUMBER -> "add_value";
                        case ADD_SCALAR -> "add_multiplied_base";
                        case MULTIPLY_SCALAR_1 -> "add_multiplied_total";
                    }));
        }
        String name = attribute.getAttribute().getKey().toString();
        Map<String, Object> tree = new LinkedHashMap<>();
        tree.put("id", name);
        tree.put("base", attribute.getBaseValue());
        if (!modifiers.isEmpty()) {
            tree.put("modifiers", modifiers);
        }
        List<Object> all = new ArrayList<>(FerriteItemTree.list(entity.get("attributes")));
        all.removeIf(one -> name.equals(FerriteItemTree.map(one).get("id")));
        all.add(tree);
        entity.put("attributes", all);
    }

    // --- Kinds of mobs ---

    private static void mobs() {
        Class<Mob> of = Mob.class;
        on(of, "getTarget", 0, (e, a) -> other(e, "ferrite.Target") instanceof LivingEntity target ? target : null);
        on(of, "setTarget", 1, (e, a) -> {
            e.put("ferrite.Target", saved(id(a[0])));
            return null;
        });
        on(of, "isAware", 0, (e, a) -> !e.flag("Paper.Unaware"));
        on(of, "setAware", 1, (e, a) -> {
            e.put("Paper.Unaware", (boolean) a[0] ? null : (byte) 1);
            return null;
        });
        on(of, "isInDaylight", 0, (e, a) -> e.world().isDayTime()
                && eye(e).getBlock().getLightFromSky() == 15);
        on(of, "getHeadRotationSpeed", 0, (e, a) -> 10);
        on(of, "getMaxHeadPitch", 0, (e, a) -> 40);
        on(of, "getLootTable", 0, (e, a) -> {
            String table = e.get("DeathLootTable") instanceof String own
                    ? own
                    : "minecraft:entities/" + e.type().getKey().getKey();
            return Bukkit.getLootTable(NamespacedKey.fromString(table));
        });
        on(of, "setLootTable", 1, (e, a) -> {
            e.put("DeathLootTable", a[0] == null ? null : ((org.bukkit.loot.LootTable) a[0]).getKey().toString());
            return null;
        });

        on(Ageable.class, "isAdult", 0, (e, a) -> !baby(e));
        on(Ageable.class, "setBaby", 0, (e, a) -> grow(e, true));
        on(Ageable.class, "setAdult", 0, (e, a) -> grow(e, false));
        on(Ageable.class, "canBreed", 0, (e, a) -> e.number("Age", 0) == 0);
        on(Ageable.class, "setBreed", 1, (e, a) -> {
            if ((boolean) a[0]) {
                e.put("Age", 0);
            } else if (!baby(e)) {
                e.put("Age", 6000);
            }
            return null;
        });
        for (Class<?> small : List.of(Zombie.class, PiglinAbstract.class, Zoglin.class)) {
            on(small, "isBaby", 0, (e, a) -> baby(e));
            on(small, "setBaby", 1, (e, a) -> grow(e, (boolean) a[0]));
        }

        on(Tameable.class, "isTamed", 0, (e, a) -> e.get("Owner") != null);
        on(Tameable.class, "setTamed", 1, (e, a) -> {
            if (!(boolean) a[0]) {
                e.put("Owner", null);
            }
            return null;
        });
        on(Tameable.class, "getOwner", 0, (e, a) -> {
            UUID owner = FerriteItemTree.toUuid(e.get("Owner"));
            Player online = owner == null ? null : Bukkit.getPlayer(owner);
            return owner == null ? null : online != null ? online : Bukkit.getOfflinePlayer(owner);
        });
        on(Tameable.class, "setOwner", 1, (e, a) -> {
            e.put("Owner", a[0] == null ? null : saved(((AnimalTamer) a[0]).getUniqueId()));
            return null;
        });
        on(Animals.class, "isBreedItem", 1, (e, a) -> {
            Material food = a[0] instanceof ItemStack item ? item.getType() : (Material) a[0];
            Key tag = Key.key(e.type().getKey().getKey() + "_food");
            var foods = Bukkit.getTag("items", new NamespacedKey(tag.namespace(), tag.value()), Material.class);
            return foods != null && foods.isTagged(food);
        });

        on(AbstractCubeMob.class, "getSize", 0, (e, a) -> (int) e.number("Size", 0) + 1);
        on(AbstractCubeMob.class, "setSize", 1, (e, a) -> {
            if ((int) a[0] < 1) {
                throw new IllegalArgumentException("Size must be greater than zero");
            }
            e.put("Size", (int) a[0] - 1);
            return null;
        });
        on(Steerable.class, "hasSaddle", 0, (e, a) -> e.get("equipment.saddle") != null);
        on(Steerable.class, "setSaddle", 1, (e, a) -> {
            new FerriteEntityEquipment(e)
                    .setItem(EquipmentSlot.SADDLE, (boolean) a[0] ? new ItemStack(Material.SADDLE) : null);
            return null;
        });

        on(Horse.class, "getColor", 0, (e, a) -> Horse.Color.values()[Math.min(6, (int) e.number("Variant", 0) & 0xff)]);
        on(Horse.class, "getStyle", 0, (e, a) -> Horse.Style.values()[Math.min(4, (int) e.number("Variant", 0) >> 8 & 0xff)]);
        on(Horse.class, "setColor", 1, (e, a) -> {
            e.put("Variant", (int) e.number("Variant", 0) & 0xff00 | ((Horse.Color) a[0]).ordinal());
            return null;
        });
        on(Horse.class, "setStyle", 1, (e, a) -> {
            e.put("Variant", (int) e.number("Variant", 0) & 0xff | ((Horse.Style) a[0]).ordinal() << 8);
            return null;
        });

        on(Rabbit.class, "getRabbitType", 0, (e, a) -> {
            int type = (int) e.number("RabbitType", 0);
            return type == 99 ? Rabbit.Type.THE_KILLER_BUNNY : Rabbit.Type.values()[Math.min(5, Math.max(0, type))];
        });
        on(Rabbit.class, "setRabbitType", 1, (e, a) -> {
            e.put("RabbitType", a[0] == Rabbit.Type.THE_KILLER_BUNNY ? 99 : ((Rabbit.Type) a[0]).ordinal());
            return null;
        });

        // Two bytes for the pattern, then one for each colour.
        on(TropicalFish.class, "getPattern", 0, (e, a) -> {
            int variant = (int) e.number("Variant", 0);
            return TropicalFish.Pattern.values()[(variant & 1) * 6 + Math.min(5, variant >> 8 & 0xff)];
        });
        on(TropicalFish.class, "setPattern", 1, (e, a) -> {
            int pattern = ((TropicalFish.Pattern) a[0]).ordinal();
            return fish(e, 0xffff, pattern / 6 | pattern % 6 << 8);
        });
        on(TropicalFish.class, "getBodyColor", 0, (e, a) -> DyeColor.values()[(int) e.number("Variant", 0) >> 16 & 15]);
        on(TropicalFish.class, "setBodyColor", 1, (e, a) -> fish(e, 0xff0000, ((DyeColor) a[0]).ordinal() << 16));
        on(TropicalFish.class, "getPatternColor", 0, (e, a) -> DyeColor.values()[(int) e.number("Variant", 0) >> 24 & 15]);
        on(TropicalFish.class, "setPatternColor", 1, (e, a) -> fish(e, 0xff000000, ((DyeColor) a[0]).ordinal() << 24));

        on(Creeper.class, "ignite", 0, (e, a) -> {
            e.put("ignited", (byte) 1);
            return null;
        });

        on(AbstractVillager.class, "getRecipes", 0, (e, a) -> offers(e));
        on(AbstractVillager.class, "setRecipes", 1, (e, a) -> {
            offers(e, (List<?>) a[0]);
            return null;
        });
        on(AbstractVillager.class, "getRecipeCount", 0, (e, a) -> offers(e).size());
        on(AbstractVillager.class, "getRecipe", 1, (e, a) -> offers(e).get((int) a[0]));
        on(AbstractVillager.class, "setRecipe", 2, (e, a) -> {
            List<MerchantRecipe> offers = offers(e);
            offers.set((int) a[0], (MerchantRecipe) a[1]);
            offers(e, offers);
            return null;
        });
        on(AbstractVillager.class, "resetOffers", 0, (e, a) -> {
            e.put("Offers", null);
            return null;
        });
    }

    private static boolean baby(FerriteEntity entity) {
        return entity.flag("IsBaby") || entity.number("Age", 0) < 0;
    }

    private static Object grow(FerriteEntity entity, boolean baby) {
        if (entity.get("IsBaby") != null) {
            entity.put("IsBaby", (byte) (baby ? 1 : 0));
        } else if (baby(entity) != baby) {
            entity.put("Age", baby ? -24000 : 0);
        }
        return null;
    }

    private static Object fish(FerriteEntity entity, int bits, int value) {
        entity.put("Variant", (int) entity.number("Variant", 0) & ~bits | value);
        return null;
    }

    private static List<MerchantRecipe> offers(FerriteEntity entity) {
        List<MerchantRecipe> offers = new ArrayList<>();
        for (Object one : FerriteItemTree.list(entity.get("Offers.Recipes"))) {
            Map<String, Object> tree = FerriteItemTree.map(one);
            ItemStack sold = FerriteItemNbt.treeItem(tree.get("sell"));
            if (sold == null) {
                continue;
            }
            MerchantRecipe offer = new MerchantRecipe(
                    sold,
                    FerriteItemTree.integer(tree.get("uses"), 0),
                    FerriteItemTree.integer(tree.get("maxUses"), 4),
                    FerriteItemTree.flag(tree.get("rewardExp"), true),
                    FerriteItemTree.integer(tree.get("xp"), 1),
                    tree.get("priceMultiplier") instanceof Number number ? number.floatValue() : 0f,
                    FerriteItemTree.integer(tree.get("demand"), 0),
                    FerriteItemTree.integer(tree.get("specialPrice"), 0));
            for (String cost : List.of("buy", "buyB")) {
                ItemStack item = tree.containsKey(cost) ? FerriteItemNbt.treeItem(tree.get(cost)) : null;
                if (item != null) {
                    offer.addIngredient(item);
                }
            }
            offers.add(offer);
        }
        return offers;
    }

    private static void offers(FerriteEntity entity, List<?> offers) {
        List<Object> trees = new ArrayList<>();
        for (Object one : offers) {
            MerchantRecipe offer = (MerchantRecipe) one;
            Map<String, Object> tree = new LinkedHashMap<>();
            List<ItemStack> costs = offer.getIngredients();
            tree.put("buy", FerriteItemNbt.itemTree(costs.getFirst()));
            if (costs.size() > 1 && !costs.get(1).isEmpty()) {
                tree.put("buyB", FerriteItemNbt.itemTree(costs.get(1)));
            }
            tree.put("sell", FerriteItemNbt.itemTree(offer.getResult()));
            tree.put("uses", offer.getUses());
            tree.put("maxUses", offer.getMaxUses());
            tree.put("rewardExp", (byte) (offer.hasExperienceReward() ? 1 : 0));
            tree.put("xp", offer.getVillagerExperience());
            tree.put("priceMultiplier", offer.getPriceMultiplier());
            tree.put("demand", offer.getDemand());
            tree.put("specialPrice", offer.getSpecialPrice());
            trees.add(tree);
        }
        entity.put("Offers", Map.of("Recipes", trees));
    }

    // --- Things that are no mobs ---

    private static void things() {
        shooters();
        displays();

        slot("ItemInHand", EquipmentSlot.HAND);
        slot("Boots", EquipmentSlot.FEET);
        slot("Leggings", EquipmentSlot.LEGS);
        slot("Chestplate", EquipmentSlot.CHEST);
        slot("Helmet", EquipmentSlot.HEAD);
        on(ArmorStand.class, "getItem", 1, (e, a) -> item(new FerriteEntityEquipment(e).getItem((EquipmentSlot) a[0])));
        on(ArmorStand.class, "setItem", 2, (e, a) -> {
            new FerriteEntityEquipment(e).setItem((EquipmentSlot) a[0], (ItemStack) a[1]);
            return null;
        });
        on(ArmorStand.class, "canMove", 0, (e, a) -> true);
        on(ArmorStand.class, "canTick", 0, (e, a) -> true);

        on(Hanging.class, "getFacing", 0, (e, a) -> hangs(e));
        on(Hanging.class, "getAttachedFace", 0, (e, a) -> hangs(e).getOppositeFace());
        for (int count = 1; count <= 2; count++) {
            on(Hanging.class, "setFacingDirection", count, (e, a) -> {
                if (Painting.class.isAssignableFrom(e.api())) {
                    e.put("facing", (byte) FLAT.indexOf(a[0]));
                } else {
                    e.put("Facing", (byte) EntityFields.side((BlockFace) a[0]));
                }
                return a.length == 2 ? true : null;
            });
            on(Painting.class, "setArt", count, (e, a) -> {
                e.put("variant", FerriteComponentCodec.write(Art.class, a[0]));
                return true;
            });
        }
        on(ItemFrame.class, "setItem", 2, (e, a) -> {
            e.put("Item", EntityFields.saved(ItemStack.class, a[0]));
            return null;
        });

        on(Firework.class, "getFireworkMeta", 0, (e, a) -> rocket(e).getItemMeta());
        on(Firework.class, "setFireworkMeta", 1, (e, a) -> {
            ItemStack rocket = rocket(e);
            rocket.setItemMeta((FireworkMeta) a[0]);
            e.put("FireworksItem", FerriteItemNbt.itemTree(rocket));
            return null;
        });
        on(Firework.class, "detonate", 0, (e, a) -> {
            e.put("LifeTime", 0);
            return null;
        });

        on(AreaEffectCloud.class, "getCustomEffects", 0, (e, a) -> clouds(e));
        on(AreaEffectCloud.class, "hasCustomEffects", 0, (e, a) -> !clouds(e).isEmpty());
        on(AreaEffectCloud.class, "hasCustomEffect", 1, (e, a) ->
                clouds(e).stream().anyMatch(effect -> effect.getType().equals(a[0])));
        on(AreaEffectCloud.class, "addCustomEffect", 2, (e, a) -> {
            PotionEffect effect = (PotionEffect) a[0];
            List<PotionEffect> effects = clouds(e);
            if (!(boolean) a[1] && effects.stream().anyMatch(old -> old.getType().equals(effect.getType()))) {
                return false;
            }
            effects.removeIf(old -> old.getType().equals(effect.getType()));
            effects.add(effect);
            clouds(e, effects);
            return true;
        });
        on(AreaEffectCloud.class, "removeCustomEffect", 1, (e, a) -> {
            List<PotionEffect> effects = clouds(e);
            boolean had = effects.removeIf(old -> old.getType().equals(a[0]));
            clouds(e, effects);
            return had;
        });
        on(AreaEffectCloud.class, "clearCustomEffects", 0, (e, a) -> {
            clouds(e, List.of());
            return null;
        });

        on(Minecart.class, "getMinecartMaterial", 0, (e, a) -> Material.matchMaterial(e.type().getKey().toString()));
        on(org.bukkit.entity.Boat.class, "getBoatMaterial", 0, (e, a) -> Material.matchMaterial(e.type().getKey().toString()));
        on(org.bukkit.entity.FallingBlock.class, "getMaterial", 0, (e, a) -> EntityFields.block(e.get("BlockState")).getMaterial());
        on(org.bukkit.entity.LightningStrike.class, "isEffect", 0, (e, a) -> false);
    }

    private static final List<BlockFace> FLAT =
            List.of(BlockFace.SOUTH, BlockFace.WEST, BlockFace.NORTH, BlockFace.EAST);

    private static BlockFace hangs(FerriteEntity entity) {
        return Painting.class.isAssignableFrom(entity.api())
                ? FLAT.get((int) entity.number("facing", 0) & 3)
                : EntityFields.side((int) entity.number("Facing", 3));
    }

    private static ItemStack item(ItemStack stack) {
        return stack == null ? new ItemStack(Material.AIR) : stack;
    }

    private static void slot(String name, EquipmentSlot slot) {
        on(ArmorStand.class, "get" + name, 0, (e, a) -> item(new FerriteEntityEquipment(e).getItem(slot)));
        on(ArmorStand.class, "set" + name, 1, (e, a) -> {
            new FerriteEntityEquipment(e).setItem(slot, (ItemStack) a[0]);
            return null;
        });
    }

    private static ItemStack rocket(FerriteEntity entity) {
        ItemStack rocket = FerriteItemNbt.treeItem(entity.get("FireworksItem"));
        return rocket == null ? new ItemStack(Material.FIREWORK_ROCKET) : rocket;
    }

    private static List<PotionEffect> clouds(FerriteEntity entity) {
        List<PotionEffect> effects = new ArrayList<>();
        for (Object tree : FerriteItemTree.list(entity.get("potion_contents.custom_effects"))) {
            if (FerriteComponentCodec.read(PotionEffect.class, tree) instanceof PotionEffect effect) {
                effects.add(effect);
            }
        }
        return effects;
    }

    private static void clouds(FerriteEntity entity, List<PotionEffect> effects) {
        List<Object> trees = new ArrayList<>();
        effects.forEach(effect -> trees.add(FerriteComponentCodec.write(PotionEffect.class, effect)));
        entity.put("potion_contents.custom_effects", trees.isEmpty() ? null : trees);
    }

    private static void shooters() {
        for (Object[] owned : new Object[][] {
            {Projectile.class, "Shooter", "Owner"},
            {AreaEffectCloud.class, "Source", "Owner"},
            {TNTPrimed.class, "Source", "owner"},
            {org.bukkit.entity.EvokerFangs.class, "Owner", "Owner"},
            {org.bukkit.entity.Vex.class, "Owner", "owner"},
        }) {
            Class<?> of = (Class<?>) owned[0];
            String field = (String) owned[2];
            on(of, "get" + owned[1], 0, (e, a) -> other(e, field));
            on(of, "set" + owned[1], 1, (e, a) -> {
                e.put(field, a[0] instanceof Entity owner ? saved(owner.getUniqueId()) : null);
                return null;
            });
        }
        on(AbstractArrow.class, "setShooter", 2, (e, a) -> {
            e.put("Owner", a[0] instanceof Entity owner ? saved(owner.getUniqueId()) : null);
            return null;
        });
        on(AbstractArrow.class, "isShotFromCrossbow", 0, (e, a) -> "minecraft:crossbow".equals(e.get("weapon.id")));
        on(ThrownPotion.class, "getPotionMeta", 0, (e, a) -> item(FerriteItemNbt.treeItem(e.get("Item"))).getItemMeta());
        on(ThrownPotion.class, "setPotionMeta", 1, (e, a) -> {
            ItemStack potion = FerriteItemNbt.treeItem(e.get("Item"));
            if (potion != null) {
                potion.setItemMeta((PotionMeta) a[0]);
                e.put("Item", FerriteItemNbt.itemTree(potion));
            }
            return null;
        });
        on(ThrownPotion.class, "getEffects", 0, (e, a) -> {
            ItemStack potion = FerriteItemNbt.treeItem(e.get("Item"));
            if (potion == null || !(potion.getItemMeta() instanceof PotionMeta meta)) {
                return List.of();
            }
            List<PotionEffect> effects = new ArrayList<>(meta.getCustomEffects());
            if (meta.getBasePotionType() != null) {
                effects.addAll(meta.getBasePotionType().getPotionEffects());
            }
            return effects;
        });
    }

    private static void displays() {
        Class<Display> of = Display.class;
        on(of, "getBrightness", 0, (e, a) -> e.get("brightness") == null
                ? null
                : new Display.Brightness((int) e.number("brightness.block", 0), (int) e.number("brightness.sky", 0)));
        on(of, "setBrightness", 1, (e, a) -> {
            Display.Brightness light = (Display.Brightness) a[0];
            e.put("brightness", light == null
                    ? null
                    : Map.of("block", light.getBlockLight(), "sky", light.getSkyLight()));
            return null;
        });
        on(of, "getGlowColorOverride", 0, (e, a) -> {
            int color = (int) e.number("glow_color_override", -1);
            return color == -1 ? null : Color.fromARGB(color);
        });
        on(of, "setGlowColorOverride", 1, (e, a) -> {
            e.put("glow_color_override", a[0] == null ? -1 : ((Color) a[0]).asARGB());
            return null;
        });
        on(of, "getTransformation", 0, (e, a) -> {
            double[] moved = e.numbers("transformation.translation", 3);
            double[] left = e.numbers("transformation.left_rotation", 4);
            double[] scale = e.numbers("transformation.scale", 3);
            double[] right = e.numbers("transformation.right_rotation", 4);
            return new Transformation(
                    new Vector3f((float) moved[0], (float) moved[1], (float) moved[2]),
                    turn(left),
                    new Vector3f((float) scale[0], (float) scale[1], (float) scale[2]),
                    turn(right));
        });
        on(of, "setTransformation", 1, (e, a) -> {
            Transformation to = (Transformation) a[0];
            transform(e, to.getTranslation(), to.getLeftRotation(), to.getScale(), to.getRightRotation());
            return null;
        });
        on(of, "setTransformationMatrix", 1, (e, a) -> {
            // The parts a matrix without shear is made of.
            Matrix4f matrix = (Matrix4f) a[0];
            transform(
                    e,
                    matrix.getTranslation(new Vector3f()),
                    matrix.getNormalizedRotation(new Quaternionf()),
                    matrix.getScale(new Vector3f()),
                    new Quaternionf());
            return null;
        });
        on(TextDisplay.class, "getText", 0, (e, a) -> LegacyComponentSerializer.legacySection()
                .serialize(FerriteItemTree.toText(e.get("text"))));
        on(TextDisplay.class, "setText", 1, (e, a) -> {
            e.put("text", FerriteItemTree.fromText(
                    LegacyComponentSerializer.legacySection().deserialize(a[0] == null ? "" : (String) a[0])));
            return null;
        });
    }

    private static Quaternionf turn(double[] parts) {
        return parts[0] == 0 && parts[1] == 0 && parts[2] == 0 && parts[3] == 0
                ? new Quaternionf()
                : new Quaternionf((float) parts[0], (float) parts[1], (float) parts[2], (float) parts[3]);
    }

    private static void transform(
            FerriteEntity entity, Vector3f moved, Quaternionf left, Vector3f scale, Quaternionf right) {
        entity.put("transformation", Map.of(
                "translation", List.of(moved.x, moved.y, moved.z),
                "left_rotation", List.of(left.x, left.y, left.z, left.w),
                "scale", List.of(scale.x, scale.y, scale.z),
                "right_rotation", List.of(right.x, right.y, right.z, right.w)));
    }

    /** Every method the tables know, as {@code Type#name/parameters}; for the API report. */
    static List<String> known() {
        List<String> known = new ArrayList<>();
        CALLS.forEach((name, entries) -> entries.forEach(entry -> known.add(entry.of.getName() + "#" + name)));
        known.sort(null);
        return known;
    }
}
