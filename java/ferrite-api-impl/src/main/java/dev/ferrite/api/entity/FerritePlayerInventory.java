package dev.ferrite.api.entity;

import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import dev.ferrite.api.inventory.Flushed;
import dev.ferrite.api.inventory.PlayerInventorySnapshot;
import dev.ferrite.api.inventory.UnsupportedPlayerInventoryBase;
import dev.ferrite.api.item.FerriteItemNbt;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.function.Consumer;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.entity.HumanEntity;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;

/**
 * Player inventory: 36 storage slots, 4 armor slots and the off hand (41 total).
 *
 * <p>A stack that is put in is copied. A stack that is read is the one in the slot: a change to it
 * reaches the server when the call into the plugin returns.
 *
 * <p>Holder-based menus, viewers and inventory events are outside the slice and inherit
 * explicit refusals from {@link UnsupportedPlayerInventoryBase}.
 */
public final class FerritePlayerInventory extends UnsupportedPlayerInventoryBase implements Flushed {

    private static final int MAIN_SLOTS = 36;
    private static final int ARMOR_START = 36;
    private static final int OFF_HAND = 40;

    private final FerritePlayer player;
    private final ItemStack[] contents = new ItemStack[PlayerInventorySnapshot.SIZE];
    /** What the server has, as far as this knows. */
    private final ItemStack[] synced = new ItemStack[PlayerInventorySnapshot.SIZE];
    private final JsonElement[] known = new JsonElement[PlayerInventorySnapshot.SIZE];
    /** The change of a slot the server has to know of before its word on it counts again. */
    private final long[] sent = new long[PlayerInventorySnapshot.SIZE];
    private long revision = -1;
    private int heldSlot;
    private int syncedHeld;
    private int maxStackSize = 64;
    private Consumer<JsonObject> sink;

    public FerritePlayerInventory(FerritePlayer player) {
        this.player = player;
    }

    /** Attach what hears of the changes to the slots, in place of the server. */
    public void setSink(Consumer<JsonObject> sink) {
        this.sink = sink;
    }

    /** The slots, as the server has them now unless a plugin changed them. */
    private ItemStack[] contents() {
        live();
        return contents;
    }

    private void live() {
        if (player != null) {
            player.state().live();
        }
    }

    /**
     * The stack in a slot itself: what a plugin changes on it changes the inventory, as with the
     * stacks CraftBukkit hands out.
     */
    private ItemStack shown(int slot) {
        ItemStack item = contents()[slot];
        if (item == null || item.getType() == Material.AIR || item.getAmount() <= 0) {
            return null;
        }
        if (player != null) {
            player.state().world().runtime().touched(this);
        }
        return item;
    }

    /** Which of the slots the server sent last this has. */
    long revision() {
        return revision;
    }

    /** Takes the slots the server has, but for those a plugin has just changed. */
    void receive(JsonObject from, long applied) {
        revision = from.get("revision").getAsLong();
        JsonObject slots = from.getAsJsonObject("slots");
        for (int slot = 0; slot < contents.length; slot++) {
            JsonElement one = slots.get(Integer.toString(slot));
            if (applied < sent[slot]) {
                // The server does not know the change yet; look again once it does.
                revision = -1;
                continue;
            }
            if (Objects.equals(one, known[slot])) {
                if (!same(contents[slot], synced[slot])) {
                    contents[slot] = copyOrNull(synced[slot]);
                }
                continue;
            }
            known[slot] = one;
            ItemStack item = one == null ? null : FerriteItemNbt.fromServer(one);
            contents[slot] = copyOrNull(item);
            synced[slot] = copyOrNull(item);
        }
    }

    void receiveHeld(int slot) {
        heldSlot = slot;
        syncedHeld = slot;
    }

    private static boolean same(ItemStack one, ItemStack other) {
        boolean none = one == null || one.getType() == Material.AIR || one.getAmount() <= 0;
        return none ? other == null : one.equals(other);
    }

    /** Tells the server which slots plugins changed since the last call. */
    @Override
    public void flush() {
        JsonObject slots = new JsonObject();
        for (int slot = 0; slot < contents.length; slot++) {
            if (same(contents[slot], synced[slot])) {
                continue;
            }
            ItemStack item = copyOrNull(contents[slot]);
            JsonObject change = new JsonObject();
            change.add("was", json(synced[slot]));
            change.add("now", json(item));
            slots.add(Integer.toString(slot), change);
            synced[slot] = item;
            known[slot] = null;
        }
        if (slots.isEmpty() && heldSlot == syncedHeld) {
            return;
        }
        JsonObject patch = new JsonObject();
        patch.add("slots", slots);
        if (heldSlot != syncedHeld) {
            patch.addProperty("slot", heldSlot);
            syncedHeld = heldSlot;
        }
        if (sink != null) {
            sink.accept(patch);
        } else if (player != null) {
            if (patch.has("slot")) {
                player.state().hold("slot");
            }
            long number = player.state().tellItems(patch);
            slots.keySet().forEach(slot -> sent[Integer.parseInt(slot)] = number);
        }
    }

    private static JsonElement json(ItemStack item) {
        return new com.google.gson.Gson().toJsonTree(FerriteItemNbt.toServer(item));
    }

    /** Capture an immutable defensive snapshot of all 41 slots and the held slot. */
    public PlayerInventorySnapshot snapshot() {
        return PlayerInventorySnapshot.capture(contents(), getHeldItemSlot());
    }

    /** Replace inventory state from an immutable host snapshot (main thread only). */
    public void applySnapshot(PlayerInventorySnapshot snapshot) {
        applySnapshotInternal(snapshot);
        publishSnapshot();
    }

    /**
     * Apply a host-authored snapshot without echoing it back through the snapshot sink.
     * Used for the initial join snapshot and host-side refreshes.
     */
    public void applyHostSnapshot(PlayerInventorySnapshot snapshot) {
        applySnapshotInternal(snapshot);
        for (int slot = 0; slot < contents.length; slot++) {
            synced[slot] = copyOrNull(contents[slot]);
        }
        syncedHeld = heldSlot;
    }

    private void applySnapshotInternal(PlayerInventorySnapshot snapshot) {
        Objects.requireNonNull(snapshot, "snapshot");
        ItemStack[] incoming = snapshot.contents();
        System.arraycopy(incoming, 0, contents, 0, contents.length);
        this.heldSlot = snapshot.heldSlot();
    }

    /** Serialize the current inventory snapshot for the host RPC/snapshot boundary. */
    public Map<String, Object> serializeSnapshot() {
        return snapshot().serialize();
    }

    /** Restore inventory state from a serialized host snapshot (main thread only). */
    public void restoreSnapshot(Map<String, Object> serialized) {
        applySnapshot(PlayerInventorySnapshot.deserialize(serialized));
    }

    @Override
    public int getSize() {
        return PlayerInventorySnapshot.SIZE;
    }

    @Override
    public ItemStack getItem(int index) {
        checkIndex(index);
        return shown(index);
    }

    @Override
    public void setItem(int index, ItemStack item) {
        checkIndex(index);
        contents()[index] = copyOrNull(item);
        publishSnapshot();
    }

    @Override
    public ItemStack[] getContents() {
        return copyRange(0, PlayerInventorySnapshot.SIZE);
    }

    @Override
    public void setContents(ItemStack[] items) {
        if (items != null && items.length > PlayerInventorySnapshot.SIZE) {
            throw new IllegalArgumentException(
                    "A player inventory has " + PlayerInventorySnapshot.SIZE + " slots, got " + items.length);
        }
        Arrays.fill(contents(), null);
        if (items != null) {
            for (int index = 0; index < items.length; index++) {
                contents()[index] = copyOrNull(items[index]);
            }
        }
        publishSnapshot();
    }

    @Override
    public ItemStack[] getStorageContents() {
        return copyRange(0, MAIN_SLOTS);
    }

    @Override
    public void setStorageContents(ItemStack[] items) {
        if (items != null && items.length > MAIN_SLOTS) {
            throw new IllegalArgumentException(
                    "A player inventory has " + MAIN_SLOTS + " storage slots, got " + items.length);
        }
        Arrays.fill(contents(), 0, MAIN_SLOTS, null);
        if (items != null) {
            for (int index = 0; index < items.length; index++) {
                contents()[index] = copyOrNull(items[index]);
            }
        }
        publishSnapshot();
    }

    @Override
    public HashMap<Integer, ItemStack> addItem(ItemStack... items) {
        Objects.requireNonNull(items, "items");
        for (ItemStack item : items) {
            if (item == null) {
                throw new IllegalArgumentException("Item cannot be null");
            }
        }
        HashMap<Integer, ItemStack> leftover = new HashMap<>();
        boolean modified = false;

        for (int index = 0; index < items.length; index++) {
            ItemStack item = items[index];
            if (item.getType() == Material.AIR || item.getAmount() <= 0) {
                continue;
            }
            int remaining = item.getAmount();
            int maxStack = effectiveMaxStackSize(item);

            // First pass: top up existing partial stacks in storage slots (0..35).
            for (int slot = 0; slot < MAIN_SLOTS && remaining > 0; slot++) {
                ItemStack existing = contents()[slot];
                if (existing != null && existing.isSimilar(item) && existing.getAmount() < maxStack) {
                    int space = maxStack - existing.getAmount();
                    int transfer = Math.min(remaining, space);
                    existing.setAmount(existing.getAmount() + transfer);
                    remaining -= transfer;
                    modified = true;
                }
            }

            // Second pass: place remaining items into empty storage slots.
            for (int slot = 0; slot < MAIN_SLOTS && remaining > 0; slot++) {
                if (contents()[slot] == null) {
                    int transfer = Math.min(remaining, maxStack);
                    ItemStack placed = item.clone();
                    placed.setAmount(transfer);
                    contents()[slot] = placed;
                    remaining -= transfer;
                    modified = true;
                }
            }

            if (remaining > 0) {
                ItemStack overflow = item.clone();
                overflow.setAmount(remaining);
                leftover.put(index, overflow);
            }
        }

        if (modified) {
            publishSnapshot();
        }
        return leftover;
    }

    @Override
    public HashMap<Integer, ItemStack> removeItem(ItemStack... items) {
        return removeMatching(MAIN_SLOTS, items);
    }

    @Override
    public HashMap<Integer, ItemStack> removeItemAnySlot(ItemStack... items) {
        return removeMatching(PlayerInventorySnapshot.SIZE, items);
    }

    private HashMap<Integer, ItemStack> removeMatching(
            int slotLimit, ItemStack... items) {
        Objects.requireNonNull(items, "items");
        for (ItemStack item : items) {
            if (item == null) {
                throw new IllegalArgumentException("Item cannot be null");
            }
        }
        HashMap<Integer, ItemStack> leftover = new HashMap<>();
        boolean modified = false;

        for (int index = 0; index < items.length; index++) {
            ItemStack item = items[index];
            int toDelete = item.getAmount();
            if (item.getType() == Material.AIR || toDelete <= 0) {
                continue;
            }
            for (int slot = 0; slot < slotLimit && toDelete > 0; slot++) {
                ItemStack existing = contents()[slot];
                if (existing != null && existing.isSimilar(item)) {
                    int existingAmount = existing.getAmount();
                    if (existingAmount <= toDelete) {
                        contents()[slot] = null;
                        toDelete -= existingAmount;
                    } else {
                        existing.setAmount(existingAmount - toDelete);
                        toDelete = 0;
                    }
                    modified = true;
                }
            }
            if (toDelete > 0) {
                ItemStack remaining = item.clone();
                remaining.setAmount(toDelete);
                leftover.put(index, remaining);
            }
        }

        if (modified) {
            publishSnapshot();
        }
        return leftover;
    }

    @Override
    public void clear() {
        Arrays.fill(contents(), null);
        publishSnapshot();
    }

    @Override
    public void clear(int index) {
        checkIndex(index);
        contents()[index] = null;
        publishSnapshot();
    }

    @Override
    public boolean isEmpty() {
        return Arrays.stream(contents())
                .allMatch(item -> item == null || item.getType() == Material.AIR || item.getAmount() <= 0);
    }

    @Override
    public boolean contains(Material material) {
        if (material == null) {
            throw new IllegalArgumentException("Material cannot be null");
        }
        for (ItemStack item : contents()) {
            if (item != null && item.getType() == material) {
                return true;
            }
        }
        return false;
    }

    @Override
    public boolean contains(ItemStack item) {
        return item != null && containsAtLeast(item, 1);
    }

    @Override
    public boolean contains(Material material, int amount) {
        if (material == null) {
            throw new IllegalArgumentException("Material cannot be null");
        }
        if (amount <= 0) {
            return true;
        }
        return count(material) >= amount;
    }

    @Override
    public boolean contains(ItemStack item, int amount) {
        return item != null && containsAtLeast(item, amount);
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
        for (ItemStack candidate : contents()) {
            if (candidate != null && candidate.isSimilar(item)) {
                found += candidate.getAmount();
            }
        }
        return found >= amount;
    }

    @Override
    public HashMap<Integer, ItemStack> all(Material material) {
        if (material == null) {
            throw new IllegalArgumentException("Material cannot be null");
        }
        HashMap<Integer, ItemStack> found = new HashMap<>();
        for (int slot = 0; slot < PlayerInventorySnapshot.SIZE; slot++) {
            ItemStack item = contents()[slot];
            if (item != null && item.getType() == material) {
                found.put(slot, item);
            }
        }
        return found;
    }

    @Override
    public HashMap<Integer, ItemStack> all(ItemStack item) {
        HashMap<Integer, ItemStack> found = new HashMap<>();
        if (item == null) {
            return found;
        }
        for (int slot = 0; slot < PlayerInventorySnapshot.SIZE; slot++) {
            ItemStack candidate = contents()[slot];
            if (candidate != null && candidate.equals(item)) {
                found.put(slot, candidate);
            }
        }
        return found;
    }

    @Override
    public int first(Material material) {
        if (material == null) {
            throw new IllegalArgumentException("Material cannot be null");
        }
        for (int slot = 0; slot < PlayerInventorySnapshot.SIZE; slot++) {
            ItemStack item = contents()[slot];
            if (item != null && item.getType() == material) {
                return slot;
            }
        }
        return -1;
    }

    @Override
    public int first(ItemStack item) {
        if (item == null) {
            return -1;
        }
        for (int slot = 0; slot < PlayerInventorySnapshot.SIZE; slot++) {
            ItemStack candidate = contents()[slot];
            if (candidate != null && candidate.equals(item)) {
                return slot;
            }
        }
        return -1;
    }

    @Override
    public int firstEmpty() {
        for (int slot = 0; slot < MAIN_SLOTS; slot++) {
            if (contents()[slot] == null) {
                return slot;
            }
        }
        return -1;
    }

    @Override
    public void remove(Material material) {
        if (material == null) {
            throw new IllegalArgumentException("Material cannot be null");
        }
        boolean modified = false;
        for (int slot = 0; slot < PlayerInventorySnapshot.SIZE; slot++) {
            if (contents()[slot] != null && contents()[slot].getType() == material) {
                contents()[slot] = null;
                modified = true;
            }
        }
        if (modified) {
            publishSnapshot();
        }
    }

    @Override
    public void remove(ItemStack item) {
        if (item == null) {
            return;
        }
        boolean modified = false;
        for (int slot = 0; slot < PlayerInventorySnapshot.SIZE; slot++) {
            if (contents()[slot] != null && contents()[slot].equals(item)) {
                contents()[slot] = null;
                modified = true;
            }
        }
        if (modified) {
            publishSnapshot();
        }
    }

    @Override
    public int getMaxStackSize() {
        return maxStackSize;
    }

    @Override
    public void setMaxStackSize(int size) {
        if (size < 1 || size > 99) {
            throw new IllegalArgumentException("maxStackSize must be between 1 and 99, was " + size);
        }
        this.maxStackSize = size;
    }

    @Override
    public org.bukkit.inventory.InventoryHolder getHolder(boolean useSnapshot) {
        return player;
    }

    @Override
    public java.util.ListIterator<ItemStack> iterator() {
        return Arrays.asList(getContents()).listIterator();
    }

    @Override
    public java.util.ListIterator<ItemStack> iterator(int index) {
        int adjusted = index < 0 ? PlayerInventorySnapshot.SIZE + 1 + index : index;
        return Arrays.asList(getContents()).listIterator(adjusted);
    }

    @Override
    public ItemStack getItemInMainHand() {
        return shown(getHeldItemSlot());
    }

    @Override
    public void setItemInMainHand(ItemStack item) {
        contents()[getHeldItemSlot()] = copyOrNull(item);
        publishSnapshot();
    }

    @Override
    public ItemStack getItemInOffHand() {
        return shown(OFF_HAND);
    }

    @Override
    public void setItemInOffHand(ItemStack item) {
        contents()[OFF_HAND] = copyOrNull(item);
        publishSnapshot();
    }

    @Override
    @SuppressWarnings("deprecation")
    public ItemStack getItemInHand() {
        return getItemInMainHand();
    }

    @Override
    @SuppressWarnings("deprecation")
    public void setItemInHand(ItemStack item) {
        setItemInMainHand(item);
    }

    @Override
    public int getHeldItemSlot() {
        live();
        return heldSlot;
    }

    @Override
    public void setHeldItemSlot(int slot) {
        if (slot < 0 || slot > 8) {
            throw new IllegalArgumentException("held slot must be between 0 and 8, was " + slot);
        }
        live();
        this.heldSlot = slot;
        publishSnapshot();
    }

    @Override
    public ItemStack[] getArmorContents() {
        return new ItemStack[] {
            shown(ARMOR_START + 3),
            shown(ARMOR_START + 2),
            shown(ARMOR_START + 1),
            shown(ARMOR_START)
        };
    }

    @Override
    public void setArmorContents(ItemStack[] items) {
        if (items != null && items.length > 4) {
            throw new IllegalArgumentException("Armor contents has 4 slots, got " + items.length);
        }
        Arrays.fill(contents(), ARMOR_START, ARMOR_START + 4, null);
        if (items != null) {
            for (int index = 0; index < items.length; index++) {
                contents()[ARMOR_START + 3 - index] = copyOrNull(items[index]);
            }
        }
        publishSnapshot();
    }

    @Override
    public ItemStack[] getExtraContents() {
        return new ItemStack[] {shown(OFF_HAND)};
    }

    @Override
    public void setExtraContents(ItemStack[] items) {
        if (items != null && items.length > 1) {
            throw new IllegalArgumentException("Extra contents has 1 slot, got " + items.length);
        }
        contents()[OFF_HAND] = items == null || items.length == 0 ? null : copyOrNull(items[0]);
        publishSnapshot();
    }

    @Override
    public ItemStack getHelmet() {
        return shown(ARMOR_START + 3);
    }

    @Override
    public void setHelmet(ItemStack item) {
        contents()[ARMOR_START + 3] = copyOrNull(item);
        publishSnapshot();
    }

    @Override
    public ItemStack getChestplate() {
        return shown(ARMOR_START + 2);
    }

    @Override
    public void setChestplate(ItemStack item) {
        contents()[ARMOR_START + 2] = copyOrNull(item);
        publishSnapshot();
    }

    @Override
    public ItemStack getLeggings() {
        return shown(ARMOR_START + 1);
    }

    @Override
    public void setLeggings(ItemStack item) {
        contents()[ARMOR_START + 1] = copyOrNull(item);
        publishSnapshot();
    }

    @Override
    public ItemStack getBoots() {
        return shown(ARMOR_START);
    }

    @Override
    public void setBoots(ItemStack item) {
        contents()[ARMOR_START] = copyOrNull(item);
        publishSnapshot();
    }

    @Override
    public ItemStack getItem(EquipmentSlot slot) {
        Objects.requireNonNull(slot, "slot");
        return switch (slot) {
            case HAND -> getItemInMainHand();
            case OFF_HAND -> getItemInOffHand();
            case HEAD -> getHelmet();
            case CHEST -> getChestplate();
            case LEGS -> getLeggings();
            case FEET -> getBoots();
            default -> throw new IllegalArgumentException("Unsupported equipment slot: " + slot);
        };
    }

    @Override
    public void setItem(EquipmentSlot slot, ItemStack item) {
        Objects.requireNonNull(slot, "slot");
        switch (slot) {
            case HAND -> setItemInMainHand(item);
            case OFF_HAND -> setItemInOffHand(item);
            case HEAD -> setHelmet(item);
            case CHEST -> setChestplate(item);
            case LEGS -> setLeggings(item);
            case FEET -> setBoots(item);
            default -> throw new IllegalArgumentException("Unsupported equipment slot: " + slot);
        }
    }

    @Override
    public HumanEntity getHolder() {
        return player;
    }

    @Override
    public Location getLocation() {
        return player == null ? null : player.getLocation();
    }

    @Override
    public InventoryType getType() {
        return InventoryType.PLAYER;
    }

    @Override
    public List<HumanEntity> getViewers() {
        return List.of();
    }

    /** A player inventory has no separate viewers, so closing it closes nothing. */
    @Override
    public int close() {
        return 0;
    }

    private int count(Material material) {
        int found = 0;
        for (ItemStack item : contents()) {
            if (item != null && item.getType() == material) {
                found += item.getAmount();
            }
        }
        return found;
    }

    private int effectiveMaxStackSize(ItemStack item) {
        int itemMax = item.getMaxStackSize();
        if (itemMax <= 0) {
            return getMaxStackSize();
        }
        return Math.min(getMaxStackSize(), itemMax);
    }

    private ItemStack[] copyRange(int start, int length) {
        ItemStack[] copy = new ItemStack[length];
        for (int index = 0; index < length; index++) {
            copy[index] = shown(start + index);
        }
        return copy;
    }

    private static ItemStack copyOrNull(ItemStack item) {
        if (item == null || item.getType() == Material.AIR || item.getAmount() <= 0) {
            return null;
        }
        return item.clone();
    }

    private void checkIndex(int index) {
        if (index < 0 || index >= PlayerInventorySnapshot.SIZE) {
            throw new ArrayIndexOutOfBoundsException(
                    "slot " + index + " is outside 0.." + (PlayerInventorySnapshot.SIZE - 1));
        }
    }

    private void publishSnapshot() {
        flush();
    }
}
