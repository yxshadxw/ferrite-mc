package dev.ferrite.fixtures.world;

import static dev.ferrite.fixtures.world.WorldPlugin.same;
import static dev.ferrite.fixtures.world.WorldPlugin.yes;

import io.papermc.paper.datacomponent.DataComponentTypes;
import org.bukkit.Instrument;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.Registry;
import org.bukkit.attribute.Attribute;
import org.bukkit.block.BlockType;
import org.bukkit.block.data.type.Stairs;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemRarity;
import org.bukkit.inventory.ItemType;
import org.bukkit.inventory.MenuType;
import org.bukkit.inventory.meta.SkullMeta;

/** What the API says about kinds of items and blocks. */
final class KindChecks {
    private KindChecks() {}

    static void register(WorldPlugin plugin) {
        plugin.check("items", () -> {
            same(1, Material.IRON_SWORD.getMaxStackSize());
            same(16, Material.ENDER_PEARL.getMaxStackSize());
            same((short) 250, Material.IRON_SWORD.getMaxDurability());
            yes(Material.BREAD.isEdible() && !Material.STONE.isEdible(), "edible");
            yes(Material.COAL.isFuel() && !Material.STONE.isFuel(), "fuel");
            same(1600, ItemType.COAL.getBurnDuration());
            yes(Material.WHEAT.isCompostable(), "compostable");
            same(0.65F, Material.WHEAT.getCompostChance());
            yes(Material.MUSIC_DISC_CAT.isRecord(), "record");
            same(Material.BUCKET, Material.LAVA_BUCKET.getCraftingRemainingItem());
            same(EquipmentSlot.HEAD, Material.DIAMOND_HELMET.getEquipmentSlot());
            same(1, Material.IRON_SWORD.getDefaultAttributeModifiers(EquipmentSlot.HAND)
                    .get(Attribute.ATTACK_DAMAGE)
                    .size());
            same(ItemRarity.EPIC, ItemType.DRAGON_EGG.getItemRarity());
            same("item.minecraft.bread", Material.BREAD.translationKey());
            yes(ItemType.BREAD.hasDefaultData(DataComponentTypes.FOOD), "food data");
            same(5, ItemType.BREAD.getDefaultData(DataComponentTypes.FOOD).nutrition());
            same(SkullMeta.class, ItemType.PLAYER_HEAD.getItemMetaClass());
            same(ItemType.BREAD, Material.BREAD.asItemType());
            same(3, ItemType.BREAD.createItemStack(3).getAmount());
            yes(!Material.WATER.isItem() && Registry.ITEM.stream().count() > 1000, "all items");
        });
        plugin.check("blocks", () -> {
            same(1.5F, Material.STONE.getHardness());
            same(6.0F, Material.STONE.getBlastResistance());
            same(0.98F, Material.ICE.getSlipperiness());
            yes(Material.SAND.hasGravity() && !Material.STONE.hasGravity(), "gravity");
            yes(Material.OAK_PLANKS.isBurnable() && Material.OAK_PLANKS.isFlammable(), "burns");
            yes(!Material.STONE.isBurnable() && !Material.STONE.isFlammable(), "stone burns");
            for (Material material : new Material[] {
                Material.CHEST, Material.OAK_DOOR, Material.WHITE_BED, Material.OAK_SIGN, Material.LEVER,
            }) {
                yes(material.isInteractable(), material + " cannot be used");
            }
            yes(!Material.STONE.isInteractable(), "stone can be used");
            yes(Material.STONE.isSolid() && Material.STONE.isOccluding(), "stone is not solid");
            yes(!Material.TORCH.isSolid() && !Material.TORCH.isCollidable(), "torches are solid");
            same(Instrument.BASS_DRUM, BlockType.STONE.getInstrument());
            same(80, BlockType.OAK_STAIRS.createBlockDataStates().size());
            yes(BlockType.OAK_STAIRS.createBlockData() instanceof Stairs, "stairs");
            same(BlockType.STONE, Registry.BLOCK.get(NamespacedKey.minecraft("stone")));
            yes(Material.STONE.isBlock() && !Material.APPLE.isBlock(), "all blocks");
            same("minecraft:anvil", MenuType.ANVIL.getKey().toString());
        });
    }
}
