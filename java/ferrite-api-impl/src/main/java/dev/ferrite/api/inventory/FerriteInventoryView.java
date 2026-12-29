package dev.ferrite.api.inventory;

import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import dev.ferrite.api.entity.FerritePlayer;
import java.util.Objects;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.gson.GsonComponentSerializer;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.inventory.AnvilInventory;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.InventoryView;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.MenuType;
import org.bukkit.inventory.PlayerInventory;
import org.bukkit.inventory.view.AnvilView;

/** What a player sees in a window: slots of a block, a station or a plugin over their own. */
public class FerriteInventoryView implements InventoryView {

    private static final int MAIN = 27;
    private static final int STORAGE = 36;
    private static final int OFF_HAND = 40;

    private final FerritePlayer player;
    private final Inventory top;
    private final Component originalTitle;
    private Component title;
    private long token;
    /** How many slots the window has above those of the player. */
    private int slots;

    private FerriteInventoryView(FerritePlayer player, Inventory top, Component title) {
        this.player = player;
        this.top = Objects.requireNonNull(top, "topInventory");
        this.originalTitle = title == null ? top.getType().defaultTitle() : title;
        this.title = this.originalTitle;
        this.slots = top.getSize();
    }

    static FerriteInventoryView of(FerritePlayer player, Inventory top, Component title) {
        return top instanceof AnvilInventory anvil
                ? new Anvil(player, anvil, title)
                : new FerriteInventoryView(player, top, title);
    }

    /** The number of the window: 0 for the player's own inventory, negative when a plugin opened it. */
    long token() {
        return token;
    }

    void token(long token) {
        this.token = token;
    }

    void slots(int slots) {
        this.slots = slots;
    }

    void rename(Component title) {
        this.title = title;
    }

    /** Whether this is the player's own inventory, which has their armor and off hand as well. */
    private boolean own() {
        return token == 0 && top.getType() == InventoryType.CRAFTING;
    }

    @Override
    public Inventory getTopInventory() {
        return top;
    }

    @Override
    public PlayerInventory getBottomInventory() {
        return player.getInventory();
    }

    @Override
    public FerritePlayer getPlayer() {
        return player;
    }

    @Override
    public InventoryType getType() {
        return top.getType();
    }

    @Override
    public Component title() {
        return title;
    }

    @Override
    public String getTitle() {
        return LegacyComponentSerializer.legacySection().serialize(title);
    }

    @Override
    public String getOriginalTitle() {
        return LegacyComponentSerializer.legacySection().serialize(originalTitle);
    }

    @Override
    public void setTitle(String title) {
        Objects.requireNonNull(title, "Title cannot be null");
        this.title = LegacyComponentSerializer.legacySection().deserialize(title);
        JsonObject change = new JsonObject();
        change.addProperty("title", GsonComponentSerializer.gson().serialize(this.title));
        change(change);
    }

    private boolean change(JsonObject change) {
        Windows windows = player.windows();
        if (!windows.isOpen(this)) {
            return false;
        }
        if (windows.hosted()) {
            windows.change(token, change);
        }
        return true;
    }

    @Override
    public ItemStack getItem(int rawSlot) {
        Inventory inventory = getInventory(rawSlot);
        int slot = convertSlot(rawSlot);
        return inventory == null || slot >= inventory.getSize() ? null : inventory.getItem(slot);
    }

    @Override
    public void setItem(int rawSlot, ItemStack item) {
        if (rawSlot == OUTSIDE) {
            if (item != null && !item.isEmpty()) {
                player.getWorld().dropItemNaturally(player.getLocation(), item);
            }
            return;
        }
        Inventory inventory = getInventory(rawSlot);
        int slot = convertSlot(rawSlot);
        if (inventory != null && slot < inventory.getSize()) {
            inventory.setItem(slot, item);
        }
    }

    @Override
    public void setCursor(ItemStack item) {
        player.windows().cursor(item);
    }

    @Override
    public ItemStack getCursor() {
        ItemStack cursor = player.windows().cursor();
        return cursor == null ? ItemStack.empty() : cursor;
    }

    @Override
    public Inventory getInventory(int rawSlot) {
        // -1 is the border of the window.
        if (rawSlot == OUTSIDE || rawSlot == -1) {
            return null;
        }
        if (rawSlot < 0 || rawSlot >= countSlots()) {
            throw new IllegalArgumentException("Slot " + rawSlot + " is outside the " + countSlots() + " of the window");
        }
        return rawSlot < slots ? top : getBottomInventory();
    }

    @Override
    public int convertSlot(int rawSlot) {
        int slot = rawSlot - slots;
        if (slot < 0) {
            return rawSlot;
        }
        if (own()) {
            // The armor from the head down, then the storage and the off hand.
            if (slot < 4) {
                return STORAGE + 3 - slot;
            }
            slot -= 4;
        }
        if (slot >= STORAGE) {
            return OFF_HAND;
        }
        return slot < MAIN ? slot + 9 : slot - MAIN;
    }

    @Override
    public InventoryType.SlotType getSlotType(int rawSlot) {
        if (rawSlot < 0) {
            return InventoryType.SlotType.OUTSIDE;
        }
        if (rawSlot >= slots) {
            int slot = convertSlot(rawSlot);
            if (slot < 9 || slot == OFF_HAND) {
                return InventoryType.SlotType.QUICKBAR;
            }
            return slot < STORAGE ? InventoryType.SlotType.CONTAINER : InventoryType.SlotType.ARMOR;
        }
        boolean last = rawSlot == slots - 1;
        return switch (top.getType()) {
            case FURNACE, BLAST_FURNACE, SMOKER -> last
                    ? InventoryType.SlotType.RESULT
                    : rawSlot == 1 ? InventoryType.SlotType.FUEL : InventoryType.SlotType.CRAFTING;
            case BREWING -> last ? InventoryType.SlotType.FUEL : InventoryType.SlotType.CRAFTING;
            case WORKBENCH, CRAFTING -> rawSlot == 0
                    ? InventoryType.SlotType.RESULT
                    : InventoryType.SlotType.CRAFTING;
            case ANVIL, SMITHING, SMITHING_NEW, CARTOGRAPHY, GRINDSTONE, STONECUTTER, LOOM, MERCHANT -> last
                    ? InventoryType.SlotType.RESULT
                    : InventoryType.SlotType.CRAFTING;
            case ENCHANTING, BEACON -> InventoryType.SlotType.CRAFTING;
            default -> InventoryType.SlotType.CONTAINER;
        };
    }

    @Override
    public void open() {
        player.openInventory(this);
    }

    @Override
    public void close() {
        if (player.windows().isOpen(this)) {
            player.closeInventory();
        }
    }

    @Override
    public int countSlots() {
        return slots + STORAGE + (own() ? 5 : 0);
    }

    @Override
    public boolean setProperty(Property property, int value) {
        if (property.getType() != getType()) {
            return false;
        }
        JsonArray set = new JsonArray();
        set.add(property.getId());
        set.add(value);
        JsonObject change = new JsonObject();
        change.add("property", set);
        return change(change);
    }

    @Override
    public MenuType getMenuType() {
        return switch (getType()) {
            case CHEST, ENDER_CHEST, BARREL -> switch (slots / 9) {
                case 1 -> MenuType.GENERIC_9X1;
                case 2 -> MenuType.GENERIC_9X2;
                case 3 -> MenuType.GENERIC_9X3;
                case 4 -> MenuType.GENERIC_9X4;
                case 5 -> MenuType.GENERIC_9X5;
                default -> MenuType.GENERIC_9X6;
            };
            case CRAFTING -> throw new UnsupportedOperationException("the inventory of a player has no menu type");
            default -> getType().getMenuType();
        };
    }

    private static final class Anvil extends FerriteInventoryView implements AnvilView {
        private final AnvilInventory anvil;
        private boolean unlimited;

        Anvil(FerritePlayer player, AnvilInventory anvil, Component title) {
            super(player, anvil, title);
            this.anvil = anvil;
        }

        @Override
        public AnvilInventory getTopInventory() {
            return anvil;
        }

        @Override
        public String getRenameText() {
            return ((Stations.Anvil) anvil).getRenameText();
        }

        @Override
        public int getRepairItemCountCost() {
            return ((Stations.Anvil) anvil).getRepairCostAmount();
        }

        @Override
        public int getRepairCost() {
            return ((Stations.Anvil) anvil).getRepairCost();
        }

        @Override
        public int getMaximumRepairCost() {
            return ((Stations.Anvil) anvil).getMaximumRepairCost();
        }

        @Override
        public void setRepairItemCountCost(int amount) {
            ((Stations.Anvil) anvil).setRepairCostAmount(amount);
        }

        @Override
        public void setRepairCost(int levels) {
            ((Stations.Anvil) anvil).setRepairCost(levels);
        }

        @Override
        public void setMaximumRepairCost(int levels) {
            ((Stations.Anvil) anvil).setMaximumRepairCost(levels);
        }

        @Override
        public boolean bypassesEnchantmentLevelRestriction() {
            return unlimited;
        }

        @Override
        public void bypassEnchantmentLevelRestriction(boolean bypass) {
            unlimited = bypass;
        }
    }
}
