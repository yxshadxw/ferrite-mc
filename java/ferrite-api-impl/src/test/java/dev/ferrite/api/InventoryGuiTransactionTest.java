package dev.ferrite.api;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertSame;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import dev.ferrite.api.entity.FerritePlayer;
import dev.ferrite.api.test.TestPluginFactory;
import dev.ferrite.api.test.TestServer;
import dev.ferrite.api.world.FerriteWorld;
import java.io.StringReader;
import java.util.ArrayList;
import java.util.List;
import java.util.UUID;
import net.kyori.adventure.text.Component;
import org.bukkit.GameMode;
import org.bukkit.Material;
import org.bukkit.event.EventHandler;
import org.bukkit.event.Listener;
import org.bukkit.event.inventory.InventoryCloseEvent;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.InventoryView;
import org.bukkit.inventory.ItemStack;
import org.bukkit.plugin.PluginDescriptionFile;
import org.junit.jupiter.api.Test;

class InventoryGuiTransactionTest {

    @Test
    void createInventorySupportsContainerTypesAndRefusesUnsupportedOrInvalidSizes() {
        try (TestServer testServer = new TestServer()) {
            var server = testServer.runtime().server();
            assertEquals(27, server.createInventory(null, 27, Component.text("Menu")).getSize());
            assertEquals(InventoryType.BARREL, server.createInventory(null, InventoryType.BARREL).getType());
            assertEquals(3, server.createInventory(null, InventoryType.FURNACE).getSize());
            assertEquals(3, server.createInventory(null, InventoryType.BLAST_FURNACE).getSize());
            assertEquals(3, server.createInventory(null, InventoryType.SMOKER).getSize());
            assertEquals(10, server.createInventory(null, InventoryType.WORKBENCH).getSize());
            assertEquals(3, server.createInventory(null, InventoryType.ANVIL).getSize());
            assertEquals(2, server.createInventory(null, InventoryType.ENCHANTING).getSize());
            assertEquals(3, server.createInventory(null, InventoryType.MERCHANT).getSize());

            assertThrows(IllegalArgumentException.class, () -> server.createInventory(null, 10));
            assertThrows(IllegalArgumentException.class, () -> server.createInventory(null, 63));
            assertThrows(
                    UnsupportedOperationException.class,
                    () -> server.createInventory(null, InventoryType.PLAYER));
        }
    }

    @Test
    void windowsShowTheirSlotsAndSayWhyTheyClose() throws Exception {
        try (TestServer testServer = new TestServer()) {
            FerriteRuntime runtime = testServer.runtime();
            var loaded = TestPluginFactory.createWithLoader();
            var description = new PluginDescriptionFile(new StringReader("""
                    name: GuiTestPlugin
                    version: 1.0.0
                    main: dev.ferrite.api.test.LoadedTestPlugin
                    """));
            org.bukkit.plugin.java.JavaPlugin plugin = testServer.onMain(() -> {
                var attached = runtime.attachPlugin(
                        loaded.plugin(),
                        description,
                        testServer.tempDir().resolve("gui-plugin").toFile(),
                        testServer.tempDir().resolve("gui-plugin.jar").toFile(),
                        loaded.classLoader());
                runtime.plugins().enablePlugin(attached);
                return attached;
            });
            List<InventoryCloseEvent.Reason> closeReasons = new ArrayList<>();

            runtime.plugins().registerEvents(new Listener() {
                @EventHandler
                public void onClose(InventoryCloseEvent event) {
                    closeReasons.add(event.getReason());
                }
            }, plugin);

            testServer.onMain(() -> {
                FerriteWorld world = runtime.world("world");
                FerritePlayer player = runtime.playerJoined(runtime.createPlayer(
                        "GuiPlayer", UUID.randomUUID(), false, GameMode.SURVIVAL, world, 0.5, 65, 0.5));
                player.getInventory().setItem(0, new ItemStack(Material.IRON_INGOT, 4));
                player.getInventory().setItemInOffHand(new ItemStack(Material.SHIELD, 1));

                Inventory menu = runtime.server().createInventory(null, 9, Component.text("Shop"));
                menu.setItem(0, new ItemStack(Material.DIAMOND, 2));
                InventoryView view = player.openInventory(menu);
                assertEquals(List.of(player), menu.getViewers());
                assertSame(view, player.getOpenInventory());
                assertSame(menu, view.getTopInventory());
                assertEquals("Shop", view.getTitle());

                // The window's slots: the menu, the player's three rows, the hotbar.
                assertEquals(9 + 36, view.countSlots());
                assertEquals(3, view.convertSlot(3));
                assertEquals(9, view.convertSlot(9));
                assertEquals(0, view.convertSlot(36));
                assertSame(menu, view.getInventory(8));
                assertEquals(player.getInventory(), view.getInventory(9));
                assertNull(view.getInventory(InventoryView.OUTSIDE));
                assertEquals(InventoryType.SlotType.CONTAINER, view.getSlotType(0));
                assertEquals(InventoryType.SlotType.QUICKBAR, view.getSlotType(36));
                assertEquals(new ItemStack(Material.IRON_INGOT, 4), view.getItem(36));
                view.setItem(1, new ItemStack(Material.GOLD_INGOT, 3));
                assertEquals(3, menu.getItem(1).getAmount());

                // The stack a plugin reads is the one in the menu.
                menu.getItem(0).setAmount(7);
                assertEquals(7, view.getItem(0).getAmount());
                view.setCursor(new ItemStack(Material.APPLE));
                assertEquals(Material.APPLE, player.getItemOnCursor().getType());
                view.setCursor(null);

                // Reopening fires OPEN_NEW for the previous view, quit fires DISCONNECT.
                Inventory second = runtime.server().createInventory(null, InventoryType.BARREL);
                player.openInventory(second);
                assertTrue(menu.getViewers().isEmpty());
                assertEquals(1, second.getViewers().size());
                runtime.playerQuit(player.getUniqueId());
                assertTrue(second.getViewers().isEmpty());
                assertEquals(
                        List.of(InventoryCloseEvent.Reason.OPEN_NEW, InventoryCloseEvent.Reason.DISCONNECT),
                        closeReasons);
                return null;
            });
        }
    }
}
