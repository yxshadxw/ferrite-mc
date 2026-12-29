package dev.ferrite.api.world;

import dev.ferrite.api.block.FerriteBlockData;
import java.util.Map;
import java.util.Objects;
import java.util.concurrent.ConcurrentHashMap;
import org.bukkit.Material;
import org.bukkit.block.data.BlockData;

/** Blocks without a server, for tests of the API. */
public final class InMemoryBlockStore implements BlockStore {

    private final Map<Long, Object> blocks = new ConcurrentHashMap<>();
    private final Material defaultBlock;

    public InMemoryBlockStore(Material defaultBlock) {
        this.defaultBlock = Objects.requireNonNull(defaultBlock, "defaultBlock");
    }

    @Override
    public Material getType(int x, int y, int z) {
        Object block = this.blocks.getOrDefault(key(x, y, z), this.defaultBlock);
        return block instanceof BlockData data ? data.getMaterial() : (Material) block;
    }

    @Override
    public BlockData getData(int x, int y, int z) {
        Object block = this.blocks.getOrDefault(key(x, y, z), this.defaultBlock);
        return block instanceof BlockData data ? data.clone() : FerriteBlockData.of((Material) block);
    }

    @Override
    public void setType(int x, int y, int z, Material material) {
        Objects.requireNonNull(material, "material");
        if (material == this.defaultBlock) {
            this.blocks.remove(key(x, y, z));
        } else {
            this.blocks.put(key(x, y, z), material);
        }
    }

    @Override
    public void setData(int x, int y, int z, BlockData data, boolean updates) {
        this.blocks.put(key(x, y, z), data.clone());
    }

    @Override
    public AutoCloseable show(int x, int y, int z, BlockData data) {
        setData(x, y, z, data, false);
        return () -> {};
    }

    static long key(int x, int y, int z) {
        return ((long) (x & 0x3FFFFFF) << 38) | ((long) (z & 0x3FFFFFF) << 12) | (y & 0xFFF);
    }
}
