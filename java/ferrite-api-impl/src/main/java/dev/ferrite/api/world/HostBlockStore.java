package dev.ferrite.api.world;

import dev.ferrite.api.block.BlockStates;
import dev.ferrite.api.block.FerriteBlockData;
import dev.ferrite.host.Bootstrap;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.concurrent.ConcurrentHashMap;
import org.bukkit.Material;
import org.bukkit.block.data.BlockData;

/**
 * The blocks of a world of the server. A read answers at once, with the writes a plugin has already
 * made; the region that owns a block carries a write out on its next tick.
 */
final class HostBlockStore implements BlockStore {

    private final String world;
    private final int minY;
    private final int maxY;
    private final Map<Long, Integer> shown = new ConcurrentHashMap<>();

    HostBlockStore(String world, int minY, int maxY) {
        this.world = world;
        this.minY = minY;
        this.maxY = maxY;
    }

    private int state(int x, int y, int z) {
        if (!this.shown.isEmpty()) {
            Integer state = this.shown.get(InMemoryBlockStore.key(x, y, z));
            if (state != null) {
                return state;
            }
        }
        int state = Bootstrap.worldBlockGetFast(this.world, x, y, z, true);
        if (state < 0) {
            throw new IllegalStateException(
                    "The chunk of the block " + x + " " + y + " " + z + " in " + this.world + " did not load");
        }
        return state;
    }

    private boolean outside(int y) {
        return y < this.minY || y >= this.maxY;
    }

    @Override
    public Material getType(int x, int y, int z) {
        return outside(y) ? Material.VOID_AIR : BlockStates.material(state(x, y, z));
    }

    @Override
    public BlockData getData(int x, int y, int z) {
        return outside(y) ? FerriteBlockData.of(Material.VOID_AIR) : FerriteBlockData.of(state(x, y, z));
    }

    @Override
    public void setData(int x, int y, int z, BlockData data, boolean updates) {
        int state = FerriteBlockData.state(Objects.requireNonNull(data, "data"));
        if (state < 0) {
            throw new IllegalArgumentException(data.getMaterial() + " is not a block");
        }
        if (outside(y)) {
            return;
        }
        this.shown.remove(InMemoryBlockStore.key(x, y, z));
        if (Bootstrap.worldBlockSetFast(this.world, x, y, z, state, updates) >= 0) {
            return;
        }
        // A write needs the chunk; reading the block loads it.
        state(x, y, z);
        if (Bootstrap.worldBlockSetFast(this.world, x, y, z, state, updates) < 0) {
            throw new IllegalStateException("The server did not take the block " + x + " " + y + " " + z);
        }
    }

    @Override
    public BlockData[] readChunk(int chunkX, int chunkZ, int minY, short[] blocks) {
        int[] states = Bootstrap.worldChunkStates(this.world, chunkX, chunkZ, true);
        if (states == null || states.length != blocks.length) {
            throw new IllegalStateException(
                    "The chunk " + chunkX + " " + chunkZ + " in " + this.world + " did not load");
        }
        List<BlockData> palette = new ArrayList<>();
        Map<Integer, Short> known = new HashMap<>();
        int before = -1;
        short place = 0;
        for (int at = 0; at < states.length; at++) {
            int state = states[at];
            if (state != before) {
                before = state;
                place = known.computeIfAbsent(state, added -> {
                    palette.add(FerriteBlockData.of(added.intValue()));
                    return (short) (palette.size() - 1);
                });
            }
            blocks[at] = place;
        }
        return palette.toArray(BlockData[]::new);
    }

    @Override
    public AutoCloseable show(int x, int y, int z, BlockData data) {
        long key = InMemoryBlockStore.key(x, y, z);
        Integer state = FerriteBlockData.state(data);
        if (state < 0) {
            return () -> {};
        }
        this.shown.put(key, state);
        return () -> this.shown.remove(key, state);
    }
}
