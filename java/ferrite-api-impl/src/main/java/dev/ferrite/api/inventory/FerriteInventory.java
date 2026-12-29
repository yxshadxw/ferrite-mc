package dev.ferrite.api.inventory;

import com.google.gson.Gson;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import dev.ferrite.api.FerriteRuntime;
import dev.ferrite.api.entity.FerritePlayer;
import dev.ferrite.api.internal.Unsupported;
import dev.ferrite.api.item.FerriteItemNbt;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.ListIterator;
import java.util.NoSuchElementException;
import java.util.Objects;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.function.Supplier;
import net.kyori.adventure.text.Component;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.entity.HumanEntity;
import org.bukkit.event.inventory.InventoryCloseEvent;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.InventoryHolder;
import org.bukkit.inventory.ItemStack;

/**
 * The slots of a block, a window, an entity or of an inventory a plugin made.
 *
 * <p>A stack that is put in is copied. A stack that is read is the one in the slot: a change to it
 * reaches the server when the call into the plugin returns.
 */
public class FerriteInventory implements Inventory, Flushed {

    private static final Gson GSON = new Gson();

    private final FerriteRuntime runtime;
    private final InventoryType type;
    private final ItemStack[] slots;
    /** What the server has, as far as this knows. */
    private final ItemStack[] synced;
    private final JsonElement[] known;
    /** The change of a slot the server has to know of before its word on it counts again. */
    private final long[] sent;
    private final List<HumanEntity> viewers = new CopyOnWriteArrayList<>();
    private Slots source;
    private Supplier<InventoryHolder> holder = () -> null;
    private Component title;
    private int maxStackSize = 99;
    private int readAt = -1;
    private boolean reading;

    protected FerriteInventory(FerriteRuntime runtime, InventoryType type, int size, Slots source) {
        this.runtime = Objects.requireNonNull(runtime, "runtime");
        this.type = Objects.requireNonNull(type, "type");
        this.source = source;
        this.slots = new ItemStack[size];
        this.synced = new ItemStack[size];
        this.known = new JsonElement[size];
        this.sent = new long[size];
    }

    /** An inventory with the interface Bukkit has for its type. */
    public static FerriteInventory of(FerriteRuntime runtime, InventoryType type, int size, Slots source) {
        return switch (type) {
            case WORKBENCH, CRAFTING -> new Stations.Crafting(runtime, type, size, source);
            case FURNACE, BLAST_FURNACE, SMOKER -> new Stations.Furnace(runtime, type, size, source);
            case ANVIL -> new Stations.Anvil(runtime, type, size, source);
            case BREWING -> new Stations.Brewer(runtime, type, size, source);
            case ENCHANTING -> new Stations.Enchanting(runtime, type, size, source);
            case SMITHING -> new Stations.Smithing(runtime, type, size, source);
            case GRINDSTONE -> new Stations.Grindstone(runtime, type, size, source);
            case STONECUTTER -> new Stations.Stonecutter(runtime, type, size, source);
            case CARTOGRAPHY -> new Stations.Cartography(runtime, type, size, source);
            case LOOM -> new Stations.Loom(runtime, type, size, source);
            case BEACON -> new Stations.Beacon(runtime, type, size, source);
            case CRAFTER -> new Stations.Crafter(runtime, type, size, source);
            case MERCHANT -> new Stations.Trading(runtime, type, size, source);
            case JUKEBOX -> new Stations.Jukebox(runtime, type, size, source);
            case DECORATED_POT -> new Stations.Pot(runtime, type, size, source);
            case CHISELED_BOOKSHELF -> new Stations.Bookshelf(runtime, type, size, source);
            case SHELF -> new Stations.Shelf(runtime, type, size, source);
            case LECTERN -> new Stations.Lectern(runtime, type, size, source);
            default -> new FerriteInventory(runtime, type, size, source);
        };
    }

    /** The slots of {@code size / 9} rows (multiple of 9, 9..54) that a plugin fills. */
    public static FerriteInventory createChest(
            FerriteRuntime runtime, InventoryHolder holder, int size, Component title) {
        if (size <= 0 || size % 9 != 0 || size > 54) {
            throw new IllegalArgumentException(
                    "A chest inventory size must be a positive multiple of 9 up to 54, got " + size);
        }
        return made(runtime, holder, InventoryType.CHEST, size, title);
    }

    /** The slots of a container of this type, which a plugin fills. */
    public static FerriteInventory createTyped(
            FerriteRuntime runtime, InventoryHolder holder, InventoryType type, Component title) {
        Objects.requireNonNull(type, "type");
        int size = switch (type) {
            case CHEST, BARREL, ENDER_CHEST, SHULKER_BOX -> 27;
            case FURNACE, BLAST_FURNACE, SMOKER, ANVIL, MERCHANT, CARTOGRAPHY, GRINDSTONE -> 3;
            case WORKBENCH -> 10;
            case CRAFTING, HOPPER, BREWING -> 5;
            case ENCHANTING, STONECUTTER -> 2;
            case LOOM, SMITHING -> 4;
            case DISPENSER, DROPPER, CRAFTER -> 9;
            case BEACON, LECTERN -> 1;
            // Only container types with a known slot count can be created.
            default -> throw Unsupported.exception("Server#createInventory(" + type.name() + ")");
        };
        return made(runtime, holder, type, size, title);
    }

    private static FerriteInventory made(
            FerriteRuntime runtime, InventoryHolder holder, InventoryType type, int size, Component title) {
        FerriteInventory made = of(runtime, type, size, Slots.HERE);
        made.maxStackSize = 64;
        made.holder = () -> holder;
        made.title = title == null ? type.defaultTitle() : title;
        return made;
    }

    /** The title a plugin gave it, or {@code null} for the one of its type. */
    public Component title() {
        return title;
    }

    FerriteInventory holder(Supplier<InventoryHolder> holder) {
        this.holder = holder;
        return this;
    }

    protected final FerriteRuntime runtime() {
        return runtime;
    }

    final Slots source() {
        return source;
    }

    /** Gives the items to {@code source}, which has them from now on. */
    final void moveTo(Slots source) {
        contents();
        this.source = source;
        for (int slot = 0; slot < slots.length; slot++) {
            synced[slot] = copyOrNull(slots[slot]);
            known[slot] = null;
        }
        readAt = -1;
    }

    /** {@code was} and {@code now} of everything in it, for who takes it over. */
    final JsonObject filled() {
        JsonObject filled = new JsonObject();
        ItemStack[] slots = contents();
        for (int slot = 0; slot < slots.length; slot++) {
            if (copyOrNull(slots[slot]) != null) {
                filled.add(Integer.toString(slot), change(null, slots[slot]));
            }
        }
        return filled;
    }

    static JsonObject change(ItemStack was, ItemStack now) {
        JsonObject change = new JsonObject();
        change.add("was", GSON.toJsonTree(FerriteItemNbt.toServer(was)));
        change.add("now", GSON.toJsonTree(FerriteItemNbt.toServer(now)));
        return change;
    }

    /** The slots, as the server has them now unless a plugin changed them. */
    private ItemStack[] contents() {
        if (upToDate()) {
            return slots;
        }
        // Another object for the same slots may have changes of this call. This one is not locked
        // meanwhile: the thread of another region may be writing the two the other way round.
        flush();
        runtime.flush();
        return read();
    }

    private synchronized boolean upToDate() {
        return reading || !source.remote() || readAt == runtime.moment();
    }

    private synchronized ItemStack[] read() {
        if (upToDate()) {
            return slots;
        }
        reading = true;
        try {
            readAt = runtime.moment();
            JsonObject filled = source.read();
            if (filled != null) {
                receive(filled);
            }
        } finally {
            reading = false;
        }
        return slots;
    }

    private void receive(JsonObject filled) {
        long applied = source.applied();
        for (int slot = 0; slot < slots.length; slot++) {
            if (applied < sent[slot]) {
                continue;
            }
            JsonElement one = filled.get(Integer.toString(slot));
            if (!Objects.equals(one, known[slot]) || known[slot] == null) {
                known[slot] = one;
                synced[slot] = copyOrNull(one == null ? null : FerriteItemNbt.fromServer(one));
            }
            if (!same(slots[slot], synced[slot])) {
                slots[slot] = copyOrNull(synced[slot]);
            }
        }
    }

    @Override
    public synchronized void flush() {
        if (!source.remote()) {
            return;
        }
        JsonObject changes = new JsonObject();
        for (int slot = 0; slot < slots.length; slot++) {
            if (!same(slots[slot], synced[slot])) {
                changes.add(Integer.toString(slot), change(synced[slot], slots[slot]));
                synced[slot] = copyOrNull(slots[slot]);
                known[slot] = null;
            }
        }
        if (!changes.isEmpty()) {
            long number = source.write(changes);
            changes.keySet().forEach(slot -> sent[Integer.parseInt(slot)] = number);
        }
    }

    /** A plugin changed a slot, or has the stack in it to change it. */
    private void touched() {
        if (source.remote()) {
            runtime.touched(this);
        }
    }

    private ItemStack shown(int slot) {
        ItemStack item = contents()[slot];
        if (item == null || item.isEmpty()) {
            return null;
        }
        touched();
        return item;
    }

    private static boolean same(ItemStack one, ItemStack other) {
        return one == null || one.isEmpty() ? other == null : one.equals(other);
    }

    void addViewer(HumanEntity viewer) {
        if (!viewers.contains(viewer)) {
            viewers.add(viewer);
        }
    }

    void removeViewer(HumanEntity viewer) {
        viewers.remove(viewer);
    }

    @Override
    public int getSize() {
        return slots.length;
    }

    @Override
    public int getMaxStackSize() {
        return maxStackSize;
    }

    @Override
    public void setMaxStackSize(int size) {
        if (size <= 0 || size > 99) {
            throw new IllegalArgumentException("maxStackSize must be between 1 and 99, got " + size);
        }
        this.maxStackSize = size;
    }

    @Override
    public ItemStack getItem(int index) {
        checkIndex(index);
        return shown(index);
    }

    @Override
    public void setItem(int index, ItemStack item) {
        checkIndex(index);
        requirePrimaryThread("setItem");
        contents()[index] = copyOrNull(item);
        touched();
    }

    @Override
    public HashMap<Integer, ItemStack> addItem(ItemStack... items) {
        Objects.requireNonNull(items, "items");
        for (ItemStack item : items) {
            if (item == null) {
                throw new IllegalArgumentException("Item cannot be null");
            }
        }
        requirePrimaryThread("addItem");
        ItemStack[] contents = contents();
        touched();
        HashMap<Integer, ItemStack> leftover = new HashMap<>();
        for (int i = 0; i < items.length; i++) {
            ItemStack item = items[i];
            if (item.getType() == Material.AIR || item.getAmount() <= 0) {
                continue;
            }
            int remaining = item.getAmount();
            int cap = Math.min(maxStackSize, Math.max(1, item.getMaxStackSize()));
            for (int slot = 0; slot < slots.length && remaining > 0; slot++) {
                ItemStack existing = contents[slot];
                if (existing != null && existing.isSimilar(item) && existing.getAmount() < cap) {
                    int add = Math.min(remaining, cap - existing.getAmount());
                    existing.setAmount(existing.getAmount() + add);
                    remaining -= add;
                }
            }
            for (int slot = 0; slot < slots.length && remaining > 0; slot++) {
                if (contents[slot] == null || contents[slot].isEmpty()) {
                    int add = Math.min(remaining, cap);
                    ItemStack placed = item.clone();
                    placed.setAmount(add);
                    contents[slot] = placed;
                    remaining -= add;
                }
            }
            if (remaining > 0) {
                ItemStack rem = item.clone();
                rem.setAmount(remaining);
                leftover.put(i, rem);
            }
        }
        return leftover;
    }

    @Override
    public HashMap<Integer, ItemStack> removeItem(ItemStack... items) {
        Objects.requireNonNull(items, "items");
        for (ItemStack item : items) {
            if (item == null) {
                throw new IllegalArgumentException("Item cannot be null");
            }
        }
        requirePrimaryThread("removeItem");
        ItemStack[] contents = contents();
        touched();
        HashMap<Integer, ItemStack> missing = new HashMap<>();
        for (int i = 0; i < items.length; i++) {
            ItemStack item = items[i];
            if (item.getType() == Material.AIR || item.getAmount() <= 0) {
                continue;
            }
            int remaining = item.getAmount();
            for (int slot = 0; slot < slots.length && remaining > 0; slot++) {
                ItemStack existing = contents[slot];
                if (existing != null && existing.isSimilar(item)) {
                    int take = Math.min(remaining, existing.getAmount());
                    int left = existing.getAmount() - take;
                    contents[slot] = left <= 0 ? null : withAmount(existing, left);
                    remaining -= take;
                }
            }
            if (remaining > 0) {
                ItemStack rem = item.clone();
                rem.setAmount(remaining);
                missing.put(i, rem);
            }
        }
        return missing;
    }

    @Override
    public HashMap<Integer, ItemStack> removeItemAnySlot(ItemStack... items) {
        return removeItem(items);
    }

    @Override
    public ItemStack[] getContents() {
        ItemStack[] copy = new ItemStack[slots.length];
        for (int i = 0; i < slots.length; i++) {
            copy[i] = shown(i);
        }
        return copy;
    }

    @Override
    public void setContents(ItemStack[] items) {
        if (items != null && items.length > slots.length) {
            throw new IllegalArgumentException(
                    "Inventory has " + slots.length + " slots, got " + items.length);
        }
        requirePrimaryThread("setContents");
        ItemStack[] contents = contents();
        touched();
        Arrays.fill(contents, null);
        if (items != null) {
            for (int i = 0; i < items.length; i++) {
                contents[i] = copyOrNull(items[i]);
            }
        }
    }

    @Override
    public ItemStack[] getStorageContents() {
        return getContents();
    }

    @Override
    public void setStorageContents(ItemStack[] items) {
        setContents(items);
    }

    @Override
    public boolean contains(Material material) {
        Objects.requireNonNull(material, "material");
        return first(material) >= 0;
    }

    @Override
    public boolean contains(ItemStack item) {
        return item != null && first(item) >= 0;
    }

    @Override
    public boolean contains(Material material, int amount) {
        Objects.requireNonNull(material, "material");
        if (amount <= 0) {
            return true;
        }
        int found = 0;
        for (ItemStack stack : contents()) {
            if (stack != null && stack.getType() == material) {
                found += stack.getAmount();
                if (found >= amount) {
                    return true;
                }
            }
        }
        return false;
    }

    @Override
    public boolean contains(ItemStack item, int amount) {
        if (item == null) {
            return false;
        }
        if (amount <= 0) {
            return true;
        }
        int found = 0;
        for (ItemStack stack : contents()) {
            if (stack != null && stack.equals(item)) {
                found++;
                if (found >= amount) {
                    return true;
                }
            }
        }
        return false;
    }

    @Override
    public boolean containsAtLeast(ItemStack item, int amount) {
        if (item == null) {
            return false;
        }
        if (amount <= 0) {
            return true;
        }
        int found = 0;
        for (ItemStack stack : contents()) {
            if (stack != null && stack.isSimilar(item)) {
                found += stack.getAmount();
                if (found >= amount) {
                    return true;
                }
            }
        }
        return false;
    }

    @Override
    public HashMap<Integer, ItemStack> all(Material material) {
        Objects.requireNonNull(material, "material");
        ItemStack[] contents = contents();
        HashMap<Integer, ItemStack> map = new HashMap<>();
        for (int i = 0; i < slots.length; i++) {
            if (contents[i] != null && contents[i].getType() == material) {
                map.put(i, shown(i));
            }
        }
        return map;
    }

    @Override
    public HashMap<Integer, ItemStack> all(ItemStack item) {
        ItemStack[] contents = contents();
        HashMap<Integer, ItemStack> map = new HashMap<>();
        if (item == null) {
            return map;
        }
        for (int i = 0; i < slots.length; i++) {
            if (contents[i] != null && contents[i].equals(item)) {
                map.put(i, shown(i));
            }
        }
        return map;
    }

    @Override
    public int first(Material material) {
        Objects.requireNonNull(material, "material");
        ItemStack[] contents = contents();
        for (int i = 0; i < slots.length; i++) {
            if (contents[i] != null && contents[i].getType() == material) {
                return i;
            }
        }
        return -1;
    }

    @Override
    public int first(ItemStack item) {
        ItemStack[] contents = contents();
        if (item == null) {
            return -1;
        }
        for (int i = 0; i < slots.length; i++) {
            if (contents[i] != null && contents[i].equals(item)) {
                return i;
            }
        }
        return -1;
    }

    @Override
    public int firstEmpty() {
        ItemStack[] contents = contents();
        for (int i = 0; i < slots.length; i++) {
            if (contents[i] == null || contents[i].isEmpty()) {
                return i;
            }
        }
        return -1;
    }

    @Override
    public boolean isEmpty() {
        for (ItemStack stack : contents()) {
            if (stack != null && stack.getType() != Material.AIR && stack.getAmount() > 0) {
                return false;
            }
        }
        return true;
    }

    @Override
    public void remove(Material material) {
        Objects.requireNonNull(material, "material");
        requirePrimaryThread("remove");
        ItemStack[] contents = contents();
        touched();
        for (int i = 0; i < slots.length; i++) {
            if (contents[i] != null && contents[i].getType() == material) {
                contents[i] = null;
            }
        }
    }

    @Override
    public void remove(ItemStack item) {
        if (item == null) {
            return;
        }
        requirePrimaryThread("remove");
        ItemStack[] contents = contents();
        touched();
        for (int i = 0; i < slots.length; i++) {
            if (contents[i] != null && contents[i].equals(item)) {
                contents[i] = null;
            }
        }
    }

    @Override
    public void clear(int index) {
        checkIndex(index);
        requirePrimaryThread("clear");
        contents()[index] = null;
        touched();
    }

    @Override
    public void clear() {
        requirePrimaryThread("clear");
        Arrays.fill(contents(), null);
        touched();
    }

    @Override
    public int close() {
        requirePrimaryThread("close");
        List<HumanEntity> snapshot = getViewers();
        for (HumanEntity viewer : snapshot) {
            viewer.closeInventory(InventoryCloseEvent.Reason.PLUGIN);
        }
        return snapshot.size();
    }

    @Override
    public List<HumanEntity> getViewers() {
        if (source == Slots.HERE || source instanceof MadeSlots) {
            return List.copyOf(viewers);
        }
        // Everyone who looks into a block has an object of their own for it.
        List<HumanEntity> looking = new ArrayList<>();
        for (FerritePlayer player : runtime.onlinePlayers()) {
            if (equals(player.windows().view().getTopInventory())) {
                looking.add(player);
            }
        }
        return looking;
    }

    @Override
    public InventoryType getType() {
        return type;
    }

    @Override
    public InventoryHolder getHolder() {
        return holder.get();
    }

    @Override
    public InventoryHolder getHolder(boolean useSnapshot) {
        return getHolder();
    }

    @Override
    public ListIterator<ItemStack> iterator() {
        return iterator(0);
    }

    @Override
    public ListIterator<ItemStack> iterator(int index) {
        if (index < 0 || index > slots.length) {
            throw new IndexOutOfBoundsException("Index " + index + " out of bounds for " + slots.length);
        }
        return new ListIterator<>() {
            private int cursor = index;
            private int lastReturned = -1;

            @Override
            public boolean hasNext() {
                return cursor < slots.length;
            }

            @Override
            public ItemStack next() {
                if (!hasNext()) {
                    throw new NoSuchElementException();
                }
                lastReturned = cursor;
                return shown(cursor++);
            }

            @Override
            public boolean hasPrevious() {
                return cursor > 0;
            }

            @Override
            public ItemStack previous() {
                if (!hasPrevious()) {
                    throw new NoSuchElementException();
                }
                lastReturned = --cursor;
                return shown(cursor);
            }

            @Override
            public int nextIndex() {
                return cursor;
            }

            @Override
            public int previousIndex() {
                return cursor - 1;
            }

            @Override
            public void remove() {
                if (lastReturned < 0) {
                    throw new IllegalStateException("next() or previous() has not been called");
                }
                setItem(lastReturned, null);
                if (lastReturned < cursor) {
                    cursor--;
                }
                lastReturned = -1;
            }

            @Override
            public void set(ItemStack item) {
                if (lastReturned < 0) {
                    throw new IllegalStateException("next() or previous() has not been called");
                }
                setItem(lastReturned, item);
            }

            @Override
            public void add(ItemStack item) {
                // Bukkit's Inventory iterator is a view over slots; ListIterator#add is not part
                // of the contract and would have to shift every later slot.
                throw new UnsupportedOperationException("Inventory iterator does not support add");
            }
        };
    }

    @Override
    public Location getLocation() {
        return source.location();
    }

    private void checkIndex(int index) {
        if (index < 0 || index >= slots.length) {
            throw new IndexOutOfBoundsException(
                    "Slot " + index + " out of bounds for size " + slots.length);
        }
    }

    /** The same slots of the same block or player are the same inventory. */
    @Override
    public boolean equals(Object other) {
        return this == other
                || source != Slots.HERE && other instanceof FerriteInventory inventory && source.equals(inventory.source);
    }

    @Override
    public int hashCode() {
        return Objects.hash(type, slots.length);
    }

    private void requirePrimaryThread(String operation) {
        if (!runtime.isPrimaryThread()) {
            throw new IllegalStateException(
                    "Inventory#" + operation + " must run on the owning server/region thread");
        }
    }

    private static ItemStack copyOrNull(ItemStack stack) {
        if (stack == null || stack.getType() == Material.AIR || stack.getAmount() <= 0) {
            return null;
        }
        return stack.clone();
    }

    private static ItemStack withAmount(ItemStack stack, int amount) {
        ItemStack copy = stack.clone();
        copy.setAmount(amount);
        return copy;
    }
}
