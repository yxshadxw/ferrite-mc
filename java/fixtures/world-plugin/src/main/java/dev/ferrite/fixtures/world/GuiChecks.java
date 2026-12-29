package dev.ferrite.fixtures.world;

import static dev.ferrite.fixtures.world.WorldPlugin.same;
import static dev.ferrite.fixtures.world.WorldPlugin.yes;

import java.util.List;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.format.NamedTextColor;
import net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer;
import org.bukkit.Bukkit;
import org.bukkit.Keyed;
import org.bukkit.Material;
import org.bukkit.entity.Player;
import org.bukkit.event.EventHandler;
import org.bukkit.event.Listener;
import org.bukkit.event.inventory.ClickType;
import org.bukkit.event.inventory.CraftItemEvent;
import org.bukkit.event.inventory.InventoryClickEvent;
import org.bukkit.event.inventory.InventoryCloseEvent;
import org.bukkit.event.inventory.InventoryDragEvent;
import org.bukkit.event.inventory.InventoryOpenEvent;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.event.inventory.PrepareAnvilEvent;
import org.bukkit.event.inventory.PrepareItemCraftEvent;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.InventoryHolder;
import org.bukkit.inventory.InventoryView;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.MenuType;

/** Windows plugins open, and what players do in windows. */
final class GuiChecks implements Listener {

    /** The usual way plugins know their own windows by. */
    private record Shop(Inventory[] slot) implements InventoryHolder {
        @Override
        public Inventory getInventory() {
            return slot[0];
        }
    }

    private final WorldPlugin plugin;
    private Inventory shop;

    GuiChecks(WorldPlugin plugin) {
        this.plugin = plugin;
    }

    private static Player bot() {
        return Bukkit.getPlayerExact("Bot");
    }

    void register() {
        plugin.check("windows", () -> Bukkit.getPluginManager().registerEvents(this, plugin));
        plugin.check("shop", this::openShop);
        plugin.check("shop-later", () -> {
            // The player sees what is put in while they look.
            shop.setItem(20, named(Material.CLOCK, "Restocked"));
            shop.getItem(20).setAmount(3);
            same(List.of(bot()), shop.getViewers());
            same(shop, bot().getOpenInventory().getTopInventory());
            same(Material.APPLE, bot().getItemOnCursor().getType());
            bot().getOpenInventory().setTitle("Closing soon");
        });
        plugin.check("shop-closed", () -> {
            same(List.of(), shop.getViewers());
            same(InventoryType.CRAFTING, bot().getOpenInventory().getType());
            same(2, shop.getItem(0).getAmount());
            same(Material.EMERALD, shop.getItem(13).getType());
            shop.setItem(0, new ItemStack(Material.DIAMOND, 9));
            same(9, shop.getItem(0).getAmount());
        });
        plugin.check("workbench", () -> yes(bot().openWorkbench(null, true) != null, "no workbench"));
        plugin.check("anvil", () -> {
            InventoryView view = MenuType.ANVIL.create(bot(), Component.text("Forge"));
            bot().openInventory(view);
            view.setItem(0, new ItemStack(Material.IRON_SWORD));
        });
        plugin.check("ender", () -> {
            Inventory ender = bot().getEnderChest();
            ender.addItem(new ItemStack(Material.BLAZE_ROD, 7));
            bot().openInventory(ender);
        });
        plugin.check("ender-left", () -> {
            same(null, bot().getEnderChest().getItem(0));
            yes(bot().getInventory().contains(Material.BLAZE_ROD, 7), "the rods are gone");
        });
        plugin.check("chest", () -> {
            Inventory top = bot().getOpenInventory().getTopInventory();
            same(InventoryType.CHEST, top.getType());
            same(Bukkit.getWorlds().getFirst().getBlockAt(9, 101, 9).getLocation(), top.getLocation());
            same(new ItemStack(Material.BREAD, 2), top.getItem(4));
            same(List.of(bot()), top.getViewers());
            top.setItem(5, new ItemStack(Material.COOKIE, 8));
        });
        plugin.check("close", () -> bot().closeInventory());
    }

    private static ItemStack named(Material material, String name) {
        ItemStack item = new ItemStack(material);
        item.editMeta(meta -> {
            meta.displayName(Component.text(name, NamedTextColor.GOLD));
            meta.lore(List.of(Component.text("Lore of " + name)));
        });
        return item;
    }

    private void openShop() {
        Shop holder = new Shop(new Inventory[1]);
        shop = Bukkit.createInventory(holder, 27, Component.text("The Shop", NamedTextColor.DARK_GREEN));
        holder.slot[0] = shop;
        shop.setItem(0, new ItemStack(Material.DIAMOND, 5));
        shop.setItem(11, named(Material.BARRIER, "Not for sale"));
        InventoryView view = bot().openInventory(shop);
        same(shop, view.getTopInventory());
        same(63, view.countSlots());
        same(List.of(bot()), shop.getViewers());
    }

    private static String name(ItemStack item) {
        if (item == null || item.isEmpty()) {
            return "-";
        }
        Component custom = item.getItemMeta().customName();
        String name = custom == null
                ? item.getType().name()
                : PlainTextComponentSerializer.plainText().serialize(custom);
        return item.getAmount() + "x" + name.replace(' ', '_');
    }

    @EventHandler
    void on(InventoryOpenEvent event) {
        plugin.heard(event, event.getView().getType(), event.getView().getTitle());
        if (event.getInventory().getType() == InventoryType.HOPPER) {
            event.setCancelled(true);
        }
        if (event.getInventory().getType() == InventoryType.CHEST && event.getInventory().getLocation() != null) {
            event.titleOverride(Component.text("Bread chest"));
        }
    }

    @EventHandler
    void on(InventoryClickEvent event) {
        plugin.heard(
                event,
                event.getView().getType(),
                event.getRawSlot(),
                event.getSlot(),
                event.getSlotType(),
                event.getClick(),
                event.getAction(),
                name(event.getCurrentItem()),
                name(event.getCursor()));
        if (!(event.getInventory().getHolder() instanceof Shop) || event.getClickedInventory() != shop) {
            return;
        }
        switch (event.getRawSlot()) {
            case 11 -> event.setCancelled(true);
            case 12 -> {
                event.setCancelled(true);
                shop.setItem(13, new ItemStack(Material.EMERALD));
                event.getView().setCursor(new ItemStack(Material.APPLE));
            }
            case 26 -> {
                event.setCancelled(true);
                event.getWhoClicked().closeInventory();
            }
            default -> { }
        }
    }

    @EventHandler
    void on(CraftItemEvent event) {
        plugin.heard(event, "recipe", ((Keyed) event.getRecipe()).getKey(), name(event.getCurrentItem()));
        event.setCancelled(event.getClick() == ClickType.RIGHT);
    }

    @EventHandler
    void on(PrepareItemCraftEvent event) {
        plugin.heard(event, event.getRecipe() == null ? "-" : ((Keyed) event.getRecipe()).getKey());
        ItemStack result = event.getInventory().getResult();
        if (result != null && result.getType() == Material.STICK) {
            event.getInventory().setResult(named(Material.STICK, "Magic wand"));
        }
    }

    @EventHandler
    void on(PrepareAnvilEvent event) {
        plugin.heard(event, event.getView().getRenameText(), name(event.getResult()));
        if (event.getResult() != null) {
            event.setResult(named(Material.IRON_SWORD, "Forged " + event.getView().getRenameText()));
            event.getView().setRepairCost(1);
        }
    }

    @EventHandler
    void on(InventoryDragEvent event) {
        plugin.heard(event, event.getType(), event.getRawSlots().size(), name(event.getOldCursor()), name(event.getCursor()));
        event.setCancelled(event.getRawSlots().contains(8));
    }

    @EventHandler
    void on(InventoryCloseEvent event) {
        plugin.heard(event, event.getView().getType(), event.getReason(), name(event.getInventory().getItem(0)));
    }
}
