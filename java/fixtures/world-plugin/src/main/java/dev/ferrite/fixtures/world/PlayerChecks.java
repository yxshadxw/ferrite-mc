package dev.ferrite.fixtures.world;

import static dev.ferrite.fixtures.world.WorldPlugin.same;
import static dev.ferrite.fixtures.world.WorldPlugin.yes;

import java.util.List;
import net.kyori.adventure.text.Component;
import org.bukkit.Bukkit;
import org.bukkit.GameMode;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.enchantments.Enchantment;
import org.bukkit.entity.Player;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.PlayerInventory;

/** The player who is online: what the server knows of them, and what it takes from plugins. */
final class PlayerChecks {

    private final WorldPlugin plugin;

    PlayerChecks(WorldPlugin plugin) {
        this.plugin = plugin;
    }

    void register() {
        plugin.check("player-read", this::read);
        plugin.check("player-write", this::write);
        plugin.check("inventory-read", this::inventoryRead);
        plugin.check("inventory-write", this::inventoryWrite);
    }

    static Player player() {
        return Bukkit.getOnlinePlayers().iterator().next();
    }

    /** After {@code tp}, {@code xp} and {@code damage} from the console. */
    private void read() {
        Player player = player();
        Location at = player.getLocation();
        yes(Math.abs(at.getX() - 8.5) < 0.1 && Math.abs(at.getZ() - 8.5) < 0.1, "at " + at);
        yes(Math.abs(at.getY() - 101) < 0.1, "at " + at);
        same(12, player.getLevel());
        same(GameMode.SURVIVAL, player.getGameMode());
        yes(player.getHealth() < 20 && player.getHealth() >= 12, "health " + player.getHealth());
        same("world", player.getWorld().getName());
    }

    private void write() {
        Player player = player();
        player.setHealth(7);
        player.setFoodLevel(11);
        player.setLevel(3);
        player.setFireTicks(0);
        same(7.0, player.getHealth());
        plugin.later(5, () -> {
            yes(player.getHealth() >= 7 && player.getHealth() < 9, "health " + player.getHealth());
            same(11, player.getFoodLevel());
            same(3, player.getLevel());
            player.sendMessage(Component.text("hello from the plugin"));
        });
    }

    /** After the console put an enchanted sword into slot 0 and bread into slot 1. */
    private void inventoryRead() {
        PlayerInventory inventory = player().getInventory();
        same(Material.DIAMOND_SWORD, inventory.getItem(0).getType());
        same(4, inventory.getItem(0).getEnchantmentLevel(Enchantment.SHARPNESS));
        same(new ItemStack(Material.BREAD, 9), inventory.getItem(1));
        same(0, inventory.getHeldItemSlot());
    }

    private void inventoryWrite() {
        PlayerInventory inventory = player().getInventory();
        inventory.getItem(1).setAmount(4);
        ItemStack named = new ItemStack(Material.EMERALD, 2);
        named.editMeta(meta -> {
            meta.displayName(Component.text("Coin"));
            meta.lore(List.of(Component.text("worth a lot")));
        });
        inventory.setItem(2, named);
        inventory.addItem(new ItemStack(Material.BREAD, 3));
        inventory.setHelmet(new ItemStack(Material.IRON_HELMET));
        plugin.later(5, () -> {
            same(new ItemStack(Material.BREAD, 7), inventory.getItem(1));
            same(named, inventory.getItem(2));
            same(Material.DIAMOND_SWORD, inventory.getItem(0).getType());
            same(4, inventory.getItem(0).getEnchantmentLevel(Enchantment.SHARPNESS));
        });
    }
}
