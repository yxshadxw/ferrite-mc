package dev.ferrite.fixtures.world;

import static dev.ferrite.fixtures.world.WorldPlugin.same;
import static dev.ferrite.fixtures.world.WorldPlugin.yes;

import java.util.List;
import java.util.UUID;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.format.NamedTextColor;
import org.bukkit.Bukkit;
import org.bukkit.DyeColor;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.block.Banner;
import org.bukkit.block.Block;
import org.bukkit.block.BlockState;
import org.bukkit.block.Chest;
import org.bukkit.block.CreatureSpawner;
import org.bukkit.block.DoubleChest;
import org.bukkit.block.Furnace;
import org.bukkit.block.Jukebox;
import org.bukkit.block.Lectern;
import org.bukkit.block.ShulkerBox;
import org.bukkit.block.Sign;
import org.bukkit.block.Skull;
import org.bukkit.block.TileState;
import org.bukkit.block.banner.Pattern;
import org.bukkit.block.banner.PatternType;
import org.bukkit.block.sign.Side;
import org.bukkit.entity.EntityType;
import org.bukkit.inventory.DoubleChestInventory;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.meta.BlockStateMeta;
import org.bukkit.persistence.PersistentDataType;

/** What is in chests, on signs and in other blocks with data. All at y 90 of the chunk 0 0. */
final class TileChecks {
    private TileChecks() {}

    static void register(WorldPlugin plugin) {
        NamespacedKey owner = new NamespacedKey(plugin, "owner");
        plugin.check("tile-chest", () -> {
            Block block = placed(1, Material.CHEST);
            Chest chest = (Chest) block.getState();
            yes(!(chest instanceof Furnace) && chest instanceof TileState, "the interfaces");
            // The inventory is the block's; the snapshot is only for update().
            chest.getInventory().setItem(4, new ItemStack(Material.DIAMOND, 5));
            same(null, chest.getSnapshotInventory().getItem(4));
            same(5, ((Chest) block.getState()).getInventory().getItem(4).getAmount());
            same(5, ((Chest) block.getState()).getSnapshotInventory().getItem(4).getAmount());
            same(block, ((Chest) chest.getInventory().getHolder()).getBlock());
            same(1, chest.getInventory().addItem(new ItemStack(Material.DIAMOND, 64 * 27)).size());
            chest.getInventory().clear();
            yes(chest.getInventory().isEmpty(), "still full");

            Chest changed = (Chest) block.getState();
            changed.getSnapshotInventory().setItem(0, new ItemStack(Material.APPLE, 3));
            changed.customName(Component.text("Loot"));
            changed.getPersistentDataContainer().set(owner, PersistentDataType.STRING, "me");
            yes(chest.getInventory().isEmpty(), "changed before update");
            yes(changed.update(), "update");
            Chest after = (Chest) block.getState();
            same(3, after.getInventory().getItem(0).getAmount());
            same(Component.text("Loot"), after.customName());
            same("me", after.getPersistentDataContainer().get(owner, PersistentDataType.STRING));
            same(after, block.getState());
            yes(!after.equals(chest), "states with other data are the same");

            block.setType(Material.STONE);
            yes(!(block.getState() instanceof Chest), "a stone chest");
            yes(!after.update(), "updated another block");
            yes(after.update(true), "force");
            same("me", ((Chest) block.getState()).getPersistentDataContainer().get(owner, PersistentDataType.STRING));
            same(3, ((Chest) block.getState()).getInventory().getItem(0).getAmount());
        });
        plugin.check("tile-double", () -> {
            Block left = placed(3, Material.AIR);
            left.setBlockData(Bukkit.createBlockData("chest[facing=north,type=left]"));
            Block right = left.getRelative(1, 0, 0);
            right.setBlockData(Bukkit.createBlockData("chest[facing=north,type=right]"));
            Inventory both = ((Chest) left.getState()).getInventory();
            same(54, both.getSize());
            yes(both instanceof DoubleChestInventory && both.getHolder() instanceof DoubleChest, "double");
            both.setItem(0, new ItemStack(Material.STONE));
            both.setItem(27, new ItemStack(Material.DIRT));
            same(Material.STONE, ((Chest) right.getState()).getBlockInventory().getItem(0).getType());
            same(Material.DIRT, ((Chest) left.getState()).getBlockInventory().getItem(0).getType());
            same(both, ((Chest) right.getState()).getInventory());
        });
        plugin.check("tile-furnace", () -> {
            Block block = placed(6, Material.FURNACE);
            Furnace furnace = (Furnace) block.getState();
            furnace.setBurnTime((short) 300);
            furnace.setCookTime((short) 20);
            furnace.setCookTimeTotal(400);
            furnace.update();
            furnace.getInventory().setSmelting(new ItemStack(Material.RAW_IRON, 2));
            Furnace after = (Furnace) block.getState();
            same((short) 300, after.getBurnTime());
            same(400, after.getCookTimeTotal());
            same(2, after.getInventory().getSmelting().getAmount());
            same("minecraft:furnace[facing=north,lit=true]", block.getBlockData().getAsString());
            same(block, after.getInventory().getHolder().getBlock());
        });
        plugin.check("tile-sign", () -> {
            Block block = placed(7, Material.OAK_SIGN);
            Sign sign = (Sign) block.getState();
            sign.setLine(0, "\u00a7cShop");
            sign.getSide(Side.FRONT).line(1, Component.text("5 coins", NamedTextColor.GOLD));
            sign.getSide(Side.BACK).setGlowingText(true);
            sign.getSide(Side.BACK).setColor(DyeColor.LIME);
            sign.setWaxed(true);
            sign.update();
            Sign after = (Sign) block.getState();
            same("\u00a7cShop", after.getLine(0));
            same("\u00a765 coins", after.getLines()[1]);
            same("", after.getLine(2));
            same(4, after.lines().size());
            yes(after.getSide(Side.BACK).isGlowingText() && !after.getSide(Side.FRONT).isGlowingText(), "glow");
            same(DyeColor.LIME, after.getSide(Side.BACK).getColor());
            yes(after.isWaxed(), "wax");
        });
        plugin.check("tile-others", () -> {
            Block head = placed(8, Material.PLAYER_HEAD);
            Skull skull = (Skull) head.getState();
            skull.setOwningPlayer(Bukkit.getOfflinePlayer(new UUID(1, 2)));
            skull.update();
            same(new UUID(1, 2), ((Skull) head.getState()).getOwningPlayer().getUniqueId());

            Block cage = placed(9, Material.SPAWNER);
            CreatureSpawner spawner = (CreatureSpawner) cage.getState();
            spawner.setSpawnedType(EntityType.CAVE_SPIDER);
            spawner.setMaxSpawnDelay(500);
            spawner.setRequiredPlayerRange(3);
            spawner.update();
            CreatureSpawner after = (CreatureSpawner) cage.getState();
            same(EntityType.CAVE_SPIDER, after.getSpawnedType());
            same(500, after.getMaxSpawnDelay());
            same(200, after.getMinSpawnDelay());

            Block flag = placed(10, Material.WHITE_BANNER);
            Banner banner = (Banner) flag.getState();
            banner.addPattern(new Pattern(DyeColor.RED, PatternType.CROSS));
            banner.setBaseColor(DyeColor.BLUE);
            banner.update(true);
            same(Material.BLUE_BANNER, flag.getType());
            same(List.of(new Pattern(DyeColor.RED, PatternType.CROSS)), ((Banner) flag.getState()).getPatterns());

            Block music = placed(11, Material.JUKEBOX);
            Jukebox jukebox = (Jukebox) music.getState();
            jukebox.getInventory().setRecord(new ItemStack(Material.MUSIC_DISC_CAT));
            same(Material.MUSIC_DISC_CAT, ((Jukebox) music.getState()).getPlaying());

            Block stand = placed(12, Material.LECTERN);
            Lectern lectern = (Lectern) stand.getState();
            lectern.getSnapshotInventory().setItem(0, new ItemStack(Material.WRITABLE_BOOK));
            lectern.update();
            same(Material.WRITABLE_BOOK, ((Lectern) stand.getState()).getInventory().getItem(0).getType());
            for (Material material : Material.values()) {
                if (material.isBlock() && !material.isLegacy()) {
                    material.createBlockData().createBlockState();
                }
            }
        });
        plugin.check("tile-item", () -> {
            ItemStack box = new ItemStack(Material.RED_SHULKER_BOX);
            BlockStateMeta meta = (BlockStateMeta) box.getItemMeta();
            yes(!meta.hasBlockState(), "filled from the start");
            ShulkerBox state = (ShulkerBox) meta.getBlockState();
            state.getInventory().setItem(3, new ItemStack(Material.EMERALD, 7));
            state.getPersistentDataContainer().set(owner, PersistentDataType.STRING, "box");
            meta.setBlockState(state);
            box.setItemMeta(meta);
            ItemStack read = ItemStack.deserializeBytes(box.serializeAsBytes());
            same(box, read);
            BlockStateMeta again = (BlockStateMeta) read.getItemMeta();
            yes(again.hasBlockState(), "empty");
            ShulkerBox filled = (ShulkerBox) again.getBlockState();
            same(7, filled.getInventory().getItem(3).getAmount());
            same("box", filled.getPersistentDataContainer().get(owner, PersistentDataType.STRING));
            same(DyeColor.RED, filled.getColor());
            yes(!filled.isPlaced(), "placed");

            Block block = placed(13, Material.RED_SHULKER_BOX);
            BlockState there = filled.copy(block.getLocation());
            there.update(true);
            same(7, ((ShulkerBox) block.getState()).getInventory().getItem(3).getAmount());
        });
    }

    private static Block placed(int x, Material material) {
        Block block = Bukkit.getWorlds().getFirst().getBlockAt(x, 90, 1);
        block.setType(Material.AIR);
        block.setType(material);
        return block;
    }
}
