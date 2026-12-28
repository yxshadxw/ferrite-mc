package dev.ferrite.api.item;

import io.papermc.paper.datacomponent.item.BlockItemDataProperties;
import java.util.Map;
import java.util.StringJoiner;
import org.bukkit.Bukkit;
import org.bukkit.block.BlockType;
import org.bukkit.block.data.BlockData;

/** The block state properties an item gives the block it places. */
public record FerriteBlockItemData(Map<String, Object> saved) implements BlockItemDataProperties {

    static Object properties(BlockItemDataProperties properties) {
        return properties instanceof FerriteBlockItemData own ? own.saved : Map.of();
    }

    @Override
    public BlockData createBlockData(BlockType type) {
        return applyTo(type.createBlockData());
    }

    @Override
    public BlockData applyTo(BlockData data) {
        String known = data.getAsString();
        StringJoiner given = new StringJoiner(",", data.getMaterial().getKey() + "[", "]");
        given.setEmptyValue(data.getMaterial().getKey().toString());
        this.saved.forEach((name, value) -> {
            if (known.contains("[" + name + "=") || known.contains("," + name + "=")) {
                given.add(name + "=" + value);
            }
        });
        return data.merge(Bukkit.createBlockData(given.toString()));
    }
}
