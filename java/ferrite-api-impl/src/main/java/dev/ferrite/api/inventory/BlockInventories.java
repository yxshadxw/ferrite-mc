package dev.ferrite.api.inventory;

import dev.ferrite.api.world.FerriteWorld;
import java.util.List;
import java.util.function.Supplier;
import org.bukkit.Bukkit;
import org.bukkit.Material;
import org.bukkit.block.Block;
import org.bukkit.block.BlockFace;
import org.bukkit.block.data.type.Chest;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.InventoryHolder;

/** The inventories of blocks. */
public final class BlockInventories {
    private BlockInventories() {}

    /**
     * The items of a block in the world, or {@code null} for a block without any. With
     * {@code both}, a half of a double chest has the slots of the whole chest.
     */
    public static Inventory at(Block block, boolean both) {
        List<List<Integer>> parts = List.of(place(block));
        if (both && block.getBlockData() instanceof Chest chest && chest.getType() != Chest.Type.SINGLE) {
            boolean left = chest.getType() == Chest.Type.LEFT;
            BlockFace towards = left ? right(chest.getFacing()) : right(chest.getFacing()).getOppositeFace();
            Block other = block.getRelative(towards);
            if (other.getType() == block.getType()
                    && other.getBlockData() instanceof Chest half
                    && half.getFacing() == chest.getFacing()
                    && half.getType() == (left ? Chest.Type.RIGHT : Chest.Type.LEFT)) {
                // The half that is called right has the first rows.
                parts = left ? List.of(place(other), place(block)) : List.of(place(block), place(other));
            }
        }
        return BlockSlots.inventory((FerriteWorld) block.getWorld(), parts, null);
    }

    private static List<Integer> place(Block block) {
        return List.of(block.getX(), block.getY(), block.getZ());
    }

    /** What is on the right of somebody who looks in this direction. */
    private static BlockFace right(BlockFace face) {
        return switch (face) {
            case NORTH -> BlockFace.EAST;
            case EAST -> BlockFace.SOUTH;
            case SOUTH -> BlockFace.WEST;
            default -> BlockFace.NORTH;
        };
    }

    /** Slots for the items of such a block that stand in no world; {@code null} for blocks without. */
    public static Inventory unplaced(Material block, Supplier<InventoryHolder> holder) {
        InventoryType type = BlockSlots.type(block.getKey().toString());
        int size = switch (type) {
            case FURNACE, BLAST_FURNACE, SMOKER, SHELF -> 3;
            case BREWING, HOPPER -> 5;
            case DISPENSER, DROPPER, CRAFTER -> 9;
            case JUKEBOX, DECORATED_POT, LECTERN -> 1;
            case CHISELED_BOOKSHELF -> 6;
            default -> 27;
        };
        return FerriteInventory.of(
                        ((dev.ferrite.api.server.FerriteServer) Bukkit.getServer()).runtime(), type, size, Slots.HERE)
                .holder(holder);
    }

    /** A state as the holder of its inventory. */
    public static InventoryHolder holder(Object state) {
        return state instanceof InventoryHolder holder ? holder : null;
    }
}
