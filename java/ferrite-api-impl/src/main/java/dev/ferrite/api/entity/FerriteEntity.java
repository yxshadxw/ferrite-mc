package dev.ferrite.api.entity;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import dev.ferrite.api.FerriteRuntime;
import dev.ferrite.api.internal.Unsupported;
import dev.ferrite.api.item.FerriteItemNbt;
import dev.ferrite.api.item.FerriteItemTree;
import dev.ferrite.api.item.FerritePersistentDataContainer;
import dev.ferrite.api.world.FerriteWorld;
import dev.ferrite.host.Bootstrap;
import java.lang.reflect.InvocationHandler;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.UUID;
import org.bukkit.Location;
import org.bukkit.entity.Entity;
import org.bukkit.entity.EntityType;
import org.bukkit.util.Vector;

/**
 * An entity that is not a player. It holds no state of its own: a read looks into the saved data
 * the server has of the entity, at most once a tick, and a write goes to the region that owns it.
 *
 * <p>The entity types of the API are interfaces; {@link EntityFields} and {@link EntityMethods} say
 * what their methods do. A method neither knows fails loudly.
 */
public final class FerriteEntity implements InvocationHandler {

    /** Ticks an entity may stay unknown to the server after it was made. */
    private static final int ARRIVAL = 3;

    private final FerriteRuntime runtime;
    private final UUID uuid;
    private final EntityType type;
    private final Class<?> api;
    private final Entity self;
    private FerriteWorld world;
    private int networkId;
    private Map<String, Object> tree;
    private JsonObject about = new JsonObject();
    private int readAt = Integer.MIN_VALUE;
    /** The tick the place of an entity is known for whose data was not read yet. */
    private int placeAt = Integer.MIN_VALUE;
    private int missingUntil;
    private boolean gone;
    /** What changed on an entity that is not in the world yet; {@code null} for one that is. */
    private Draft draft;

    private static final class Draft {
        final Set<String> removed = new LinkedHashSet<>();
        final Map<String, Object> set = new LinkedHashMap<>();
    }

    private FerriteEntity(FerriteWorld world, UUID uuid, EntityType type, int networkId, Map<String, Object> tree) {
        this.runtime = world.runtime();
        this.world = world;
        this.uuid = uuid;
        this.type = type;
        this.networkId = networkId;
        this.tree = tree;
        Class<? extends Entity> specific = type.getEntityClass();
        this.api = specific != null && specific.isInterface() ? specific : Entity.class;
        this.self = (Entity) Proxy.newProxyInstance(
                FerriteEntity.class.getClassLoader(), new Class<?>[] {this.api}, this);
    }

    /** An entity without a server behind it, with the saved data {@code tree}. */
    public static Entity local(FerriteWorld world, UUID uuid, EntityType type, int networkId, Map<String, Object> tree) {
        FerriteEntity entity = new FerriteEntity(world, uuid, type, networkId, new LinkedHashMap<>(tree));
        entity.draft = new Draft();
        return entity.self;
    }

    /** An entity of the server, from its own description of it; {@code null} for none. */
    public static Entity of(FerriteRuntime runtime, JsonElement described) {
        FerriteEntity entity = read(runtime, described);
        return entity == null ? null : entity.self;
    }

    /** The same for an entity that is about to come into the world. */
    public static Entity draft(FerriteRuntime runtime, JsonElement described) {
        FerriteEntity entity = read(runtime, described);
        if (entity == null) {
            return null;
        }
        entity.draft = new Draft();
        return entity.self;
    }

    private static FerriteEntity read(FerriteRuntime runtime, JsonElement described) {
        if (described == null || !described.isJsonObject()) {
            return null;
        }
        JsonObject from = described.getAsJsonObject();
        FerriteWorld world = runtime.world(from.get("world").getAsString());
        EntityType type = typeOf(from.get("type").getAsString());
        if (world == null || type == null) {
            return null;
        }
        FerriteEntity entity = new FerriteEntity(
                world, UUID.fromString(from.get("uuid").getAsString()), type, 0, new LinkedHashMap<>());
        entity.take(from);
        return entity;
    }

    static EntityType typeOf(String key) {
        String name = key.startsWith("minecraft:") ? key.substring("minecraft:".length()) : key;
        return EntityType.fromName(name);
    }

    /** What stands behind an entity of the API; {@code null} for a player. */
    public static FerriteEntity behind(Object entity) {
        return entity != null
                        && Proxy.isProxyClass(entity.getClass())
                        && Proxy.getInvocationHandler(entity) instanceof FerriteEntity one
                ? one
                : null;
    }

    private void take(JsonObject from) {
        this.about = from;
        if (from.has("network_id") && !from.get("network_id").isJsonNull()) {
            this.networkId = from.get("network_id").getAsInt();
        }
        FerriteWorld now = this.runtime.world(from.get("world").getAsString());
        if (now != null) {
            this.world = now;
        }
        if (from.has("nbt") && !from.get("nbt").isJsonNull()) {
            this.tree = FerriteItemNbt.readTree(from.get("nbt").getAsString());
            this.readAt = this.runtime.currentTick();
        } else if (from.has("at")) {
            // From a list of entities: the place is known, the rest is asked for when needed.
            this.tree = new LinkedHashMap<>();
            this.tree.put("Pos", FerriteItemTree.fromJson(from.get("at")));
            this.tree.put("Rotation", FerriteItemTree.fromJson(from.get("turn")));
            this.placeAt = this.runtime.currentTick();
        }
        this.missingUntil = this.runtime.currentTick() + ARRIVAL;
    }

    /**
     * What a plugin changed on an entity that comes into the world now: {@code uuid}, {@code set}
     * and {@code remove}. From here on its changes go to the server.
     */
    public static Map<String, Object> release(Entity entity) {
        FerriteEntity one = behind(entity);
        if (one == null || one.draft == null) {
            return null;
        }
        Draft draft = one.draft;
        one.draft = null;
        one.readAt = one.runtime.currentTick();
        one.missingUntil = one.readAt + ARRIVAL;
        Map<String, Object> change = new HashMap<>();
        change.put("uuid", one.uuid.toString());
        change.put("set", FerriteItemNbt.writeTree(draft.set));
        change.put("remove", List.copyOf(draft.removed));
        return change;
    }

    /**
     * Has {@code spawn} bring an entity with all its saved data into the world. It answers with
     * what the server says about the entity.
     */
    public static void enter(Entity entity, java.util.function.Function<Map<String, Object>, JsonElement> spawn) {
        FerriteEntity one = behind(entity);
        if (one == null || one.draft == null) {
            throw new IllegalArgumentException("The entity is already in a world");
        }
        JsonElement described = spawn.apply(one.saved());
        one.draft = null;
        if (described != null && described.isJsonObject()) {
            one.take(described.getAsJsonObject());
        } else {
            one.gone = true;
        }
    }

    /** Whether a plugin changed something {@link #release} would report. */
    public static boolean changed(Entity entity) {
        FerriteEntity one = behind(entity);
        return one != null && one.draft != null && !(one.draft.set.isEmpty() && one.draft.removed.isEmpty());
    }

    /** All saved data, for an entity that is spawned as it is. */
    Map<String, Object> saved() {
        return new LinkedHashMap<>(data());
    }

    // --- What the methods of an entity work with ---

    FerriteRuntime runtime() {
        return this.runtime;
    }

    Entity self() {
        return this.self;
    }

    Class<?> api() {
        return this.api;
    }

    UUID uuid() {
        return this.uuid;
    }

    EntityType type() {
        return this.type;
    }

    FerriteWorld world() {
        data();
        return this.world;
    }

    int networkId() {
        return this.networkId;
    }

    /** Whether the entity is in the world of a server. */
    boolean live() {
        return this.draft == null;
    }

    boolean valid() {
        data();
        return !this.gone;
    }

    /** What the server says about the entity besides its saved data. */
    JsonElement about(String name) {
        data();
        JsonElement value = this.about.get(name);
        return value == null || value.isJsonNull() ? null : value;
    }

    /** The saved data, in the layout of vanilla. */
    Map<String, Object> data() {
        int now = this.runtime.currentTick();
        if (this.draft != null || this.gone || this.readAt == now) {
            return this.tree;
        }
        JsonElement described = call("entity.data", new JsonObject());
        if (described != null && described.isJsonObject()) {
            take(described.getAsJsonObject());
        } else if (now - this.missingUntil >= 0) {
            this.gone = true;
        }
        this.readAt = now;
        return this.tree;
    }

    /** A value of the saved data; the names of {@code path} are divided by dots. */
    Object get(String path) {
        Object at = data();
        for (String name : path.split("\\.")) {
            if (!(at instanceof Map<?, ?> map)) {
                return null;
            }
            at = map.get(name);
        }
        return at;
    }

    double number(String path, double otherwise) {
        return get(path) instanceof Number number ? number.doubleValue() : otherwise;
    }

    boolean flag(String path) {
        return get(path) instanceof Number number && number.intValue() != 0;
    }

    /** Writes a value of the saved data; {@code null} removes it. */
    @SuppressWarnings("unchecked")
    void put(String path, Object value) {
        String[] names = path.split("\\.");
        data();
        Map<String, Object> top = this.tree = new LinkedHashMap<>(this.tree);
        Map<String, Object> at = top;
        for (int depth = 0; depth < names.length - 1; depth++) {
            Map<String, Object> inner = new LinkedHashMap<>(FerriteItemTree.map(at.get(names[depth])));
            at.put(names[depth], inner);
            at = inner;
        }
        String last = names[names.length - 1];
        if (value == null) {
            at.remove(last);
        } else {
            at.put(last, value);
        }
        // Data is merged into what the entity has, so a compound goes as a whole.
        Object whole = top.get(names[0]);
        if (whole == null || whole instanceof Map<?, ?>) {
            send(Set.of(names[0]), whole == null ? Map.of() : Map.of(names[0], whole));
        } else {
            send(Set.of(), Map.of(names[0], whole));
        }
    }

    private void send(Set<String> removed, Map<String, Object> set) {
        if (this.draft != null) {
            this.draft.removed.addAll(removed);
            removed.forEach(this.draft.set::remove);
            this.draft.set.putAll(set);
            return;
        }
        JsonObject request = new JsonObject();
        request.addProperty("set", FerriteItemNbt.writeTree(set));
        JsonArray gone = new JsonArray();
        removed.forEach(gone::add);
        request.add("remove", gone);
        call("entity.change", request);
    }

    /** Asks the server for something about this entity; {@code null} when there is no server. */
    JsonElement call(String op, JsonObject request) {
        if (!this.world.hosted()) {
            return null;
        }
        request.addProperty("uuid", this.uuid.toString());
        return call(op, request.toString());
    }

    /** Asks the server something. */
    public static JsonElement ask(String op, JsonObject request) {
        return call(op, request.toString());
    }

    /** Like {@link #ask}, but {@code null} while the worlds of the server are not there yet. */
    public static JsonElement find(String op, JsonObject request) {
        JsonObject answer =
                JsonParser.parseString(Bootstrap.hostCall(op, request.toString())).getAsJsonObject();
        return answer.has("error")
                        && "state_unavailable".equals(
                                answer.getAsJsonObject("error").get("code").getAsString())
                ? null
                : result(op, answer);
    }

    static JsonElement call(String op, String request) {
        return result(op, JsonParser.parseString(Bootstrap.hostCall(op, request)).getAsJsonObject());
    }

    private static JsonElement result(String op, JsonObject answer) {
        if (!answer.has("ok") || !answer.get("ok").getAsBoolean()) {
            throw new IllegalStateException(op + " failed: " + answer);
        }
        return answer.get("result");
    }

    Location location() {
        if (this.placeAt != this.runtime.currentTick()) {
            data();
        }
        double[] at = numbers(this.tree.get("Pos"), 3);
        double[] turn = numbers(this.tree.get("Rotation"), 2);
        return new Location(this.world, at[0], at[1], at[2], (float) turn[0], (float) turn[1]);
    }

    Vector velocity() {
        double[] speed = numbers("Motion", 3);
        return new Vector(speed[0], speed[1], speed[2]);
    }

    void velocity(Vector velocity) {
        velocity.checkFinite();
        List<Object> motion = List.of(velocity.getX(), velocity.getY(), velocity.getZ());
        if (this.draft != null) {
            put("Motion", motion);
            return;
        }
        JsonObject request = new JsonObject();
        request.addProperty("x", velocity.getX());
        request.addProperty("y", velocity.getY());
        request.addProperty("z", velocity.getZ());
        call("entity.velocity", request);
        set("Motion", motion);
    }

    /** Moves the entity; whether it could. */
    boolean place(Location to) {
        to.checkFinite();
        FerriteWorld target = to.getWorld() == null ? this.world : (FerriteWorld) to.getWorld();
        List<Object> pos = List.of(to.getX(), to.getY(), to.getZ());
        List<Object> turn = List.of(to.getYaw(), to.getPitch());
        if (this.draft != null) {
            if (!target.equals(this.world)) {
                return false;
            }
            put("Pos", pos);
            put("Rotation", turn);
            return true;
        }
        if (!valid()) {
            return false;
        }
        JsonObject request = new JsonObject();
        request.addProperty("world", target.getKey().asString());
        request.addProperty("x", to.getX());
        request.addProperty("y", to.getY());
        request.addProperty("z", to.getZ());
        request.addProperty("yaw", to.getYaw());
        request.addProperty("pitch", to.getPitch());
        call("entity.place", request);
        this.world = target;
        set("Pos", pos);
        set("Rotation", turn);
        return true;
    }

    void remove() {
        if (!this.world.hosted()) {
            this.world.unregisterEntity(this.uuid);
        }
        if (this.draft == null && !this.gone) {
            call("entity.remove", new JsonObject());
        }
        this.gone = true;
    }

    /** Notes a value the server has been told about in another way. */
    void set(String name, Object value) {
        this.tree = new LinkedHashMap<>(this.tree);
        this.tree.put(name, value);
    }

    double[] numbers(String path, int count) {
        return numbers(get(path), count);
    }

    private static double[] numbers(Object tree, int count) {
        double[] numbers = new double[count];
        if (tree instanceof List<?> list) {
            for (int index = 0; index < count && index < list.size(); index++) {
                numbers[index] = list.get(index) instanceof Number number ? number.doubleValue() : 0;
            }
        }
        return numbers;
    }

    /** What plugins store on the entity; a change is saved with it. */
    FerritePersistentDataContainer stored() {
        FerritePersistentDataContainer[] stored = new FerritePersistentDataContainer[1];
        boolean[] ready = new boolean[1];
        stored[0] = new FerritePersistentDataContainer(() -> {
            if (ready[0]) {
                put("BukkitValues", stored[0].isEmpty() ? null : FerriteItemNbt.storedTree(stored[0]));
            }
        });
        FerriteItemNbt.readStored(get("BukkitValues"), stored[0]);
        ready[0] = true;
        return stored[0];
    }

    /** The entities the server names in {@code about(name)}. */
    List<Entity> others(String name) {
        List<Entity> others = new ArrayList<>();
        if (about(name) instanceof JsonArray ids) {
            for (JsonElement id : ids) {
                Entity other = this.runtime.server().getEntity(UUID.fromString(id.getAsString()));
                if (other != null) {
                    others.add(other);
                }
            }
        }
        return others;
    }

    @Override
    public Object invoke(Object proxy, Method method, Object[] args) throws Throwable {
        EntityMethods.Call call = EntityMethods.find(this.api, method);
        if (call != null) {
            return call.run(this, args == null ? new Object[0] : args);
        }
        if (method.isDefault()) {
            return InvocationHandler.invokeDefault(proxy, method, args);
        }
        throw Unsupported.exception(this.api.getSimpleName() + "#" + method.getName());
    }

    @Override
    public String toString() {
        return this.api.getSimpleName() + "{uuid=" + this.uuid + "}";
    }
}
