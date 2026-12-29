package dev.ferrite.api.world;

import dev.ferrite.api.block.FerriteBlockData;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import org.bukkit.Material;
import org.bukkit.block.data.BlockData;

/** Where a world of the API reads and writes its blocks. */
public interface BlockStore {

    Material getType(int x, int y, int z);

    BlockData getData(int x, int y, int z);

    /** Changes a block; {@code updates} says whether the blocks around it react. */
    void setData(int x, int y, int z, BlockData data, boolean updates);

    default void setType(int x, int y, int z, Material material) {
        setData(x, y, z, FerriteBlockData.of(material), true);
    }

    /**
     * Reads a chunk from {@code minY} up, by y, then z, then x. Every number written to
     * {@code blocks} is a place in the returned list.
     */
    default BlockData[] readChunk(int chunkX, int chunkZ, int minY, short[] blocks) {
        List<BlockData> palette = new ArrayList<>();
        Map<BlockData, Integer> known = new HashMap<>();
        for (int at = 0; at < blocks.length; at++) {
            BlockData data = getData(chunkX * 16 + (at & 15), minY + (at >> 8), chunkZ * 16 + (at >> 4 & 15));
            blocks[at] = known.computeIfAbsent(data, added -> {
                        palette.add(added);
                        return palette.size() - 1;
                    })
                    .shortValue();
        }
        return palette.toArray(BlockData[]::new);
    }

    /**
     * Shows a block as something else until the returned handle is closed or a plugin changes it.
     * Events use it for blocks that are about to change.
     */
    AutoCloseable show(int x, int y, int z, BlockData data);
}
