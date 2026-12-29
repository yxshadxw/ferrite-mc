package dev.ferrite.api.block;

import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import com.google.gson.JsonPrimitive;
import dev.ferrite.api.entity.FerriteEntity;
import dev.ferrite.api.internal.Unsupported;
import dev.ferrite.api.inventory.BlockInventories;
import dev.ferrite.api.item.FerriteItemNbt;
import dev.ferrite.api.item.FerriteItemTree;
import dev.ferrite.api.item.FerritePersistentDataContainer;
import dev.ferrite.api.world.FerriteWorld;
import java.lang.reflect.InvocationHandler;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;
import java.util.Arrays;
import java.util.LinkedHashMap;
import java.util.Map;
import org.bukkit.Location;
import org.bukkit.block.BlockState;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.ItemStack;

/**
 * The state of a block with data, such as the text of a sign. Plugins get a proxy with the interface
 * of the block; {@link TileMethods} has what its methods do.
 *
 * <p>The data is what the server saves. Only what a plugin changed goes back, so that a furnace that
 * went on burning is not set back. The items of a placed block are not part of this: they are in
 * {@link BlockInventories}.
 */
final class Tile extends FerriteBlockState implements InvocationHandler {

    private static final String STORED = "PublicBukkitValues";

    private final Class<?> api;
    private final boolean snapshot;
    private final BlockState proxy;
    private Map<String, Object> data;
    /** What the server had when this was read or last sent. */
    private Map<String, Object> synced;
    private FerritePersistentDataContainer stored;
    private boolean storedChanged;
    private Inventory items;
    /** The items when they were read, to see whether a plugin changed them. */
    private ItemStack[] itemsWere;

    private Tile(FerriteBlockState state, Class<?> api, boolean snapshot, Map<String, Object> data) {
        super(state);
        this.api = api;
        this.snapshot = snapshot;
        this.data = data;
        this.synced = data == null ? null : Map.copyOf(data);
        this.proxy = (BlockState) Proxy.newProxyInstance(Tile.class.getClassLoader(), new Class<?>[] {api}, this);
    }

    /** The state with the interface its block has; the state itself for blocks without data. */
    static BlockState of(FerriteBlockState state, boolean snapshot, Map<String, Object> data) {
        Class<?> api = TileMethods.api(state.getType());
        if (api == null) {
            return state;
        }
        Tile tile = new Tile(state, api, snapshot, data);
        if (snapshot) {
            // What the block has now, whatever happens to it until a plugin looks.
            tile.data();
        }
        return tile.proxy;
    }

    /** What stands behind a state plugins have. */
    static FerriteBlockState behind(Object state) {
        if (state instanceof FerriteBlockState plain) {
            return plain;
        }
        return state != null
                        && Proxy.isProxyClass(state.getClass())
                        && Proxy.getInvocationHandler(state) instanceof Tile tile
                ? tile
                : null;
    }

    // --- The data ---

    Map<String, Object> data() {
        if (data == null) {
            FerriteWorld world = world();
            if (world != null) {
                world.runtime().flush();
            }
            Map<String, Object> read = world == null
                    ? Map.of()
                    : BlockStates.ask("block.entity_get", request().toString())
                                    instanceof JsonPrimitive saved
                            ? FerriteItemNbt.readTree(saved.getAsString())
                            : Map.of();
            data = new LinkedHashMap<>(read);
            synced = Map.copyOf(data);
        }
        return data;
    }

    /** All data as it would be saved, with what plugins stored and the items. */
    Map<String, Object> saved() {
        collect();
        return new LinkedHashMap<>(data());
    }

    private JsonObject request() {
        JsonObject request = new JsonObject();
        request.addProperty("world", world().getKey().asString());
        request.addProperty("x", getX());
        request.addProperty("y", getY());
        request.addProperty("z", getZ());
        return request;
    }

    Object get(String path) {
        Object at = data();
        for (String name : path.split("\\.")) {
            at = FerriteItemTree.map(at).get(name);
        }
        return at;
    }

    /** Writes a value; {@code null} removes it. */
    void put(String path, Object value) {
        String[] names = path.split("\\.");
        Map<String, Object> at = data();
        for (int depth = 0; depth < names.length - 1; depth++) {
            Map<String, Object> inner = new LinkedHashMap<>(FerriteItemTree.map(at.get(names[depth])));
            at.put(names[depth], inner);
            at = inner;
        }
        if (value == null) {
            at.remove(names[names.length - 1]);
        } else {
            at.put(names[names.length - 1], value);
        }
        if (!snapshot) {
            send();
        }
    }

    boolean snapshot() {
        return snapshot;
    }

    BlockState proxy() {
        return proxy;
    }

    FerritePersistentDataContainer stored() {
        if (stored == null) {
            FerritePersistentDataContainer read = new FerritePersistentDataContainer(() -> {
                if (stored != null) {
                    storedChanged = true;
                    if (!snapshot) {
                        send();
                    }
                }
            });
            FerriteItemNbt.readStored(data().get(STORED), read);
            stored = read;
        }
        return stored;
    }

    /** The items in this state, which are the block's only after {@link #update}. */
    Inventory items() {
        if (items == null) {
            items = BlockInventories.unplaced(getType(), () -> BlockInventories.holder(proxy));
            if (items != null) {
                TileItems.read(getType(), data(), items);
                itemsWere = TileItems.copy(items);
            }
        }
        return items;
    }

    /** The items of the block in the world, or those of this state when it stands nowhere. */
    Inventory liveItems(boolean both) {
        Inventory there = isPlaced() ? BlockInventories.at(getBlock(), both) : null;
        // A lectern is no container of its own.
        return there == null ? items() : there;
    }

    private void collect() {
        data();
        if (storedChanged) {
            Map<String, Object> tree = FerriteItemNbt.storedTree(stored);
            if (tree.isEmpty()) {
                data.remove(STORED);
            } else {
                data.put(STORED, tree);
            }
            storedChanged = false;
        }
        if (items != null) {
            ItemStack[] now = TileItems.copy(items);
            if (!Arrays.equals(now, itemsWere)) {
                TileItems.write(getType(), data, now);
                itemsWere = now;
            }
        }
    }

    /** Tells the server what changed. */
    private void send() {
        if (world() == null) {
            return;
        }
        collect();
        Map<String, Object> changed = new LinkedHashMap<>();
        data.forEach((name, value) -> {
            if (!FerriteItemTree.same(value, synced.get(name))) {
                changed.put(name, value);
            }
        });
        JsonArray gone = new JsonArray();
        synced.keySet().stream().filter(name -> !data.containsKey(name)).forEach(gone::add);
        if (changed.isEmpty() && gone.isEmpty()) {
            return;
        }
        synced = Map.copyOf(data);
        JsonObject request = request();
        request.addProperty("set", FerriteItemNbt.writeTree(changed));
        request.add("remove", gone);
        FerriteEntity.ask("block.entity_change", request);
    }

    // --- BlockState ---

    @Override
    public boolean update(boolean force, boolean applyPhysics) {
        boolean another = isPlaced() && getBlock().getType() != getType();
        if (!super.update(force, applyPhysics)) {
            return false;
        }
        if (another) {
            collect();
            synced = Map.of();
        }
        // A plugin can turn the state into another block, which has none of this data.
        if (isPlaced() && TileMethods.api(getType()) == api) {
            send();
        }
        return true;
    }

    @Override
    public BlockState copy() {
        return of((FerriteBlockState) super.copy(), true, saved());
    }

    @Override
    public BlockState copy(Location location) {
        BlockState copy = of((FerriteBlockState) super.copy(location), true, saved());
        // The block there has none of this yet.
        if (behind(copy) instanceof Tile tile) {
            tile.synced = Map.of();
        }
        return copy;
    }

    @Override
    public boolean equals(Object object) {
        return behind(object) instanceof Tile other
                && super.equals(other)
                && FerriteItemTree.same(saved(), other.saved());
    }

    @Override
    public int hashCode() {
        return super.hashCode();
    }

    @Override
    public Object invoke(Object proxy, Method method, Object[] args) throws Throwable {
        TileMethods.Call call = TileMethods.find(api, method);
        if (call != null) {
            return call.run(this, args == null ? new Object[0] : args);
        }
        if (method.getDeclaringClass().isAssignableFrom(FerriteBlockState.class)) {
            try {
                return method.invoke(this, args);
            } catch (InvocationTargetException thrown) {
                throw thrown.getCause();
            }
        }
        if (method.isDefault()) {
            return InvocationHandler.invokeDefault(proxy, method, args);
        }
        throw Unsupported.exception(api.getSimpleName() + "#" + method.getName());
    }
}
