package dev.ferrite.api.item;

import dev.ferrite.api.block.ItemTiles;
import org.bukkit.Material;
import org.bukkit.block.BlockState;
import org.bukkit.inventory.meta.BlockStateMeta;

/** The meta of an item that places a block with data. */
final class PlacedMeta extends FerriteItemMeta implements BlockStateMeta {

    private final Material material;

    PlacedMeta(Material material) {
        this.material = material;
    }

    @Override
    protected FerriteItemMeta fresh() {
        return new PlacedMeta(material);
    }

    @Override
    public PlacedMeta clone() {
        return (PlacedMeta) super.clone();
    }

    @Override
    public boolean hasBlockState() {
        return ItemTiles.filled(this);
    }

    @Override
    public void clearBlockState() {
        ItemTiles.clear(this);
    }

    @Override
    public BlockState getBlockState() {
        return ItemTiles.read(material, this);
    }

    @Override
    public void setBlockState(BlockState state) {
        ItemTiles.write(material, this, state);
    }
}
