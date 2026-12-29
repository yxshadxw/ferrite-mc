package dev.ferrite.api.inventory;

import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import dev.ferrite.api.FerriteRuntime;
import dev.ferrite.api.internal.Unsupported;
import org.bukkit.NamespacedKey;
import org.bukkit.block.BrewingStand;
import org.bukkit.block.DoubleChest;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.inventory.AnvilInventory;
import org.bukkit.inventory.BeaconInventory;
import org.bukkit.inventory.BrewerInventory;
import org.bukkit.inventory.CartographyInventory;
import org.bukkit.inventory.CrafterInventory;
import org.bukkit.inventory.CraftingInventory;
import org.bukkit.inventory.DoubleChestInventory;
import org.bukkit.inventory.EnchantingInventory;
import org.bukkit.inventory.FurnaceInventory;
import org.bukkit.inventory.GrindstoneInventory;
import org.bukkit.inventory.InventoryHolder;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.LoomInventory;
import org.bukkit.inventory.Merchant;
import org.bukkit.inventory.MerchantInventory;
import org.bukkit.inventory.MerchantRecipe;
import org.bukkit.inventory.Recipe;
import org.bukkit.inventory.ShapelessRecipe;
import org.bukkit.inventory.SmithingInventory;
import org.bukkit.inventory.StonecutterInventory;

/** The inventories Bukkit has an interface of their own for. */
final class Stations {
    private Stations() {}

    /** What the server says about the window over an inventory, or {@code null} without one. */
    private static JsonElement seen(FerriteInventory inventory, String name) {
        JsonObject window = inventory.source() instanceof WindowSlots slots ? slots.window() : null;
        JsonElement value = window == null ? null : window.get(name);
        return value == null || value.isJsonNull() ? null : value;
    }

    /** Slot 0 is the result, the grid follows. */
    static final class Crafting extends FerriteInventory implements CraftingInventory {
        Crafting(FerriteRuntime runtime, InventoryType type, int size, Slots source) {
            super(runtime, type, size, source);
        }

        @Override
        public ItemStack getResult() {
            return getItem(0);
        }

        @Override
        public void setResult(ItemStack result) {
            setItem(0, result);
        }

        @Override
        public ItemStack[] getMatrix() {
            ItemStack[] matrix = new ItemStack[getSize() - 1];
            for (int cell = 0; cell < matrix.length; cell++) {
                matrix[cell] = getItem(cell + 1);
            }
            return matrix;
        }

        @Override
        public void setMatrix(ItemStack[] matrix) {
            if (matrix.length > getSize() - 1) {
                throw new IllegalArgumentException("the grid has " + (getSize() - 1) + " slots, got " + matrix.length);
            }
            for (int cell = 0; cell < getSize() - 1; cell++) {
                setItem(cell + 1, cell < matrix.length ? matrix[cell] : null);
            }
        }

        @Override
        public Recipe getRecipe() {
            JsonElement id = seen(this, "recipe");
            NamespacedKey key = id == null ? null : NamespacedKey.fromString(id.getAsString());
            if (key == null) {
                return null;
            }
            Recipe known = runtime().server().getRecipe(key);
            ItemStack result = getResult();
            if (known != null || result == null) {
                return known;
            }
            ShapelessRecipe made = new ShapelessRecipe(key, result.clone());
            for (ItemStack item : getMatrix()) {
                if (item != null) {
                    made.addIngredient(item.getType());
                }
            }
            return made;
        }
    }

    static final class Furnace extends FerriteInventory implements FurnaceInventory {
        Furnace(FerriteRuntime runtime, InventoryType type, int size, Slots source) {
            super(runtime, type, size, source);
        }

        @Override
        public ItemStack getSmelting() {
            return getItem(0);
        }

        @Override
        public void setSmelting(ItemStack item) {
            setItem(0, item);
        }

        @Override
        public ItemStack getFuel() {
            return getItem(1);
        }

        @Override
        public void setFuel(ItemStack item) {
            setItem(1, item);
        }

        @Override
        public ItemStack getResult() {
            return getItem(2);
        }

        @Override
        public void setResult(ItemStack item) {
            setItem(2, item);
        }

        @Override
        public boolean isFuel(ItemStack item) {
            return item != null && item.getType().isFuel();
        }

        @Override
        public boolean canSmelt(ItemStack item) {
            throw Unsupported.exception("FurnaceInventory#canSmelt");
        }

        @Override
        public org.bukkit.block.Furnace getHolder() {
            return super.getHolder() instanceof org.bukkit.block.Furnace furnace ? furnace : null;
        }
    }

    static final class Brewer extends FerriteInventory implements BrewerInventory {
        Brewer(FerriteRuntime runtime, InventoryType type, int size, Slots source) {
            super(runtime, type, size, source);
        }

        @Override
        public ItemStack getIngredient() {
            return getItem(3);
        }

        @Override
        public void setIngredient(ItemStack item) {
            setItem(3, item);
        }

        @Override
        public ItemStack getFuel() {
            return getItem(4);
        }

        @Override
        public void setFuel(ItemStack item) {
            setItem(4, item);
        }

        @Override
        public BrewingStand getHolder() {
            return super.getHolder() instanceof BrewingStand stand ? stand : null;
        }
    }

    @SuppressWarnings("removal")
    static final class Anvil extends FerriteInventory implements AnvilInventory {
        private int repairItems;
        private int most = 40;

        Anvil(FerriteRuntime runtime, InventoryType type, int size, Slots source) {
            super(runtime, type, size, source);
        }

        @Override
        public String getRenameText() {
            JsonElement name = seen(this, "name");
            return name == null || name.getAsString().isEmpty() ? null : name.getAsString();
        }

        @Override
        public int getRepairCost() {
            JsonElement cost = seen(this, "cost");
            return cost == null ? 0 : cost.getAsInt();
        }

        @Override
        public void setRepairCost(int levels) {
            if (source() instanceof WindowSlots slots) {
                slots.cost(levels);
            }
        }

        @Override
        public int getRepairCostAmount() {
            return repairItems;
        }

        @Override
        public void setRepairCostAmount(int amount) {
            repairItems = amount;
        }

        @Override
        public int getMaximumRepairCost() {
            return most;
        }

        @Override
        public void setMaximumRepairCost(int levels) {
            if (levels < 0) {
                throw new IllegalArgumentException("Maximum repair cost must be positive");
            }
            most = levels;
        }
    }

    static final class Enchanting extends FerriteInventory implements EnchantingInventory {
        Enchanting(FerriteRuntime runtime, InventoryType type, int size, Slots source) {
            super(runtime, type, size, source);
        }

        @Override
        public ItemStack getItem() {
            return getItem(0);
        }

        @Override
        public void setItem(ItemStack item) {
            setItem(0, item);
        }

        @Override
        public ItemStack getSecondary() {
            return getItem(1);
        }

        @Override
        public void setSecondary(ItemStack item) {
            setItem(1, item);
        }
    }

    static final class Smithing extends FerriteInventory implements SmithingInventory {
        Smithing(FerriteRuntime runtime, InventoryType type, int size, Slots source) {
            super(runtime, type, size, source);
        }

        @Override
        public ItemStack getResult() {
            return getItem(3);
        }

        @Override
        public void setResult(ItemStack item) {
            setItem(3, item);
        }

        @Override
        public Recipe getRecipe() {
            return null;
        }
    }

    static final class Grindstone extends FerriteInventory implements GrindstoneInventory {
        Grindstone(FerriteRuntime runtime, InventoryType type, int size, Slots source) {
            super(runtime, type, size, source);
        }
    }

    static final class Stonecutter extends FerriteInventory implements StonecutterInventory {
        Stonecutter(FerriteRuntime runtime, InventoryType type, int size, Slots source) {
            super(runtime, type, size, source);
        }
    }

    static final class Cartography extends FerriteInventory implements CartographyInventory {
        Cartography(FerriteRuntime runtime, InventoryType type, int size, Slots source) {
            super(runtime, type, size, source);
        }
    }

    static final class Loom extends FerriteInventory implements LoomInventory {
        Loom(FerriteRuntime runtime, InventoryType type, int size, Slots source) {
            super(runtime, type, size, source);
        }
    }

    static final class Crafter extends FerriteInventory implements CrafterInventory {
        Crafter(FerriteRuntime runtime, InventoryType type, int size, Slots source) {
            super(runtime, type, size, source);
        }
    }

    static final class Beacon extends FerriteInventory implements BeaconInventory {
        Beacon(FerriteRuntime runtime, InventoryType type, int size, Slots source) {
            super(runtime, type, size, source);
        }

        @Override
        public ItemStack getItem() {
            return getItem(0);
        }

        @Override
        public void setItem(ItemStack item) {
            setItem(0, item);
        }
    }

    static final class Trading extends FerriteInventory implements MerchantInventory {
        Trading(FerriteRuntime runtime, InventoryType type, int size, Slots source) {
            super(runtime, type, size, source);
        }

        @Override
        public int getSelectedRecipeIndex() {
            return 0;
        }

        @Override
        public MerchantRecipe getSelectedRecipe() {
            return null;
        }

        @Override
        public Merchant getMerchant() {
            return getHolder() instanceof Merchant merchant ? merchant : null;
        }
    }

    static final class Jukebox extends FerriteInventory implements org.bukkit.inventory.JukeboxInventory {
        Jukebox(FerriteRuntime runtime, InventoryType type, int size, Slots source) {
            super(runtime, type, size, source);
        }

        @Override
        public ItemStack getRecord() {
            return getItem(0);
        }

        @Override
        public void setRecord(ItemStack item) {
            setItem(0, item);
        }

        @Override
        public org.bukkit.block.Jukebox getHolder() {
            return super.getHolder() instanceof org.bukkit.block.Jukebox block ? block : null;
        }
    }

    static final class Pot extends FerriteInventory implements org.bukkit.inventory.DecoratedPotInventory {
        Pot(FerriteRuntime runtime, InventoryType type, int size, Slots source) {
            super(runtime, type, size, source);
        }

        @Override
        public ItemStack getItem() {
            return getItem(0);
        }

        @Override
        public void setItem(ItemStack item) {
            setItem(0, item);
        }

        @Override
        public org.bukkit.block.DecoratedPot getHolder() {
            return super.getHolder() instanceof org.bukkit.block.DecoratedPot block ? block : null;
        }
    }

    static final class Bookshelf extends FerriteInventory implements org.bukkit.inventory.ChiseledBookshelfInventory {
        Bookshelf(FerriteRuntime runtime, InventoryType type, int size, Slots source) {
            super(runtime, type, size, source);
        }

        @Override
        public org.bukkit.block.ChiseledBookshelf getHolder() {
            return super.getHolder() instanceof org.bukkit.block.ChiseledBookshelf block ? block : null;
        }
    }

    static final class Shelf extends FerriteInventory implements org.bukkit.inventory.ShelfInventory {
        Shelf(FerriteRuntime runtime, InventoryType type, int size, Slots source) {
            super(runtime, type, size, source);
        }

        @Override
        public org.bukkit.block.Shelf getHolder() {
            return super.getHolder() instanceof org.bukkit.block.Shelf block ? block : null;
        }
    }

    static final class Lectern extends FerriteInventory implements org.bukkit.inventory.LecternInventory {
        Lectern(FerriteRuntime runtime, InventoryType type, int size, Slots source) {
            super(runtime, type, size, source);
        }

        @Override
        public org.bukkit.block.Lectern getHolder() {
            return super.getHolder() instanceof org.bukkit.block.Lectern block ? block : null;
        }
    }

    /** Both halves of a double chest; the left one has the upper rows. */
    static final class Double extends FerriteInventory implements DoubleChestInventory {
        private final FerriteInventory left;
        private final FerriteInventory right;

        Double(FerriteRuntime runtime, BlockSlots source, FerriteInventory left, FerriteInventory right) {
            super(runtime, InventoryType.CHEST, left.getSize() + right.getSize(), source);
            this.left = left;
            this.right = right;
        }

        @Override
        public FerriteInventory getLeftSide() {
            return left;
        }

        @Override
        public FerriteInventory getRightSide() {
            return right;
        }

        @Override
        public DoubleChest getHolder() {
            return new DoubleChest(this);
        }

        @Override
        public InventoryHolder getHolder(boolean useSnapshot) {
            return getHolder();
        }
    }
}
