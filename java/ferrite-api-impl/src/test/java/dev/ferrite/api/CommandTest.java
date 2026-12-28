package dev.ferrite.api;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import com.mojang.brigadier.StringReader;
import com.mojang.brigadier.exceptions.CommandSyntaxException;
import dev.ferrite.api.entity.FerritePlayer;
import dev.ferrite.api.test.TestPlugin;
import dev.ferrite.api.test.TestServer;
import io.papermc.paper.command.brigadier.CommandSourceStack;
import io.papermc.paper.command.brigadier.argument.ArgumentTypes;
import java.lang.reflect.Proxy;
import java.util.List;
import java.util.UUID;
import org.bukkit.GameMode;
import org.bukkit.event.EventHandler;
import org.bukkit.event.Listener;
import org.bukkit.event.player.PlayerCommandPreprocessEvent;
import org.bukkit.permissions.Permission;
import org.bukkit.permissions.PermissionDefault;
import org.junit.jupiter.api.Test;

class CommandTest {

    private static final String YAML = """
            commands:
              test-hello:
                description: test command
                usage: /test-hello [name]
                aliases: [th]
                permission: test.hello
            permissions:
              test.hello:
                description: test permission
                default: op
            """;

    /** A plugin's command must not let anybody look all players up with {@code @a}. */
    @Test
    void onlyThoseAllowedToMayUseSelectors() throws Exception {
        try (TestServer server = new TestServer()) {
            FerritePlayer player = server.onMain(() -> server.runtime().createPlayer(
                    "Asker", UUID.randomUUID(), false, GameMode.SURVIVAL,
                    server.runtime().world("world"), 0.5, 65, 0.5));
            server.onMain(() -> server.runtime().playerJoined(player));
            CommandSourceStack source = (CommandSourceStack) Proxy.newProxyInstance(
                    CommandSourceStack.class.getClassLoader(),
                    new Class<?>[] {CommandSourceStack.class},
                    (proxy, method, arguments) -> switch (method.getName()) {
                        case "getSender" -> player;
                        case "getLocation" -> player.getLocation();
                        default -> null;
                    });
            server.onMain(() -> {
                assertEquals(List.of(player),
                        ArgumentTypes.players().parse(new StringReader("Asker")).resolve(source));
                var all = ArgumentTypes.players().parse(new StringReader("@a"));
                CommandSyntaxException refused =
                        assertThrows(CommandSyntaxException.class, () -> all.resolve(source));
                assertEquals("Selector not allowed", refused.getRawMessage().getString());
                player.setOp(true);
                assertEquals(List.of(player), all.resolve(source));
                return null;
            });
        }
    }

    @Test
    void consoleAndPlayerDispatchFollowBukkitPermissions() throws Exception {
        try (TestServer server = new TestServer()) {
            TestPlugin plugin = server.attachPlugin("CommandPlugin", YAML);
            server.enable(plugin);
            FerritePlayer player = server.onMain(() -> server.runtime().createPlayer(
                    "CmdPlayer", UUID.randomUUID(), false, GameMode.SURVIVAL,
                    server.runtime().world("world"), 0.5, 65, 0.5));

            assertNotNull(server.runtime().server().getPluginCommand("test-hello"));
            assertNotNull(server.runtime().server().getPluginCommand("CommandPlugin:test-hello"));
            assertNotNull(server.runtime().server().getPluginCommand("th"));

            Permission hello = server.runtime().plugins().getPermission("TEST.HELLO");
            assertNotNull(hello, "plugin.yml permissions must be registered");
            assertEquals(PermissionDefault.OP, hello.getDefault());
            assertTrue(server.runtime().plugins().getDefaultPermissions(true).contains(hello));
            assertFalse(server.runtime().plugins().getDefaultPermissions(false).contains(hello));

            assertTrue(server.onMain(() -> server.runtime().commandDispatcher()
                    .dispatch(server.runtime().consoleSender(), "/test-hello Console")));
            assertEquals(List.of("test-hello|CONSOLE|Console"), plugin.commands());

            assertTrue(server.onMain(() -> server.runtime().commandDispatcher()
                    .dispatch(player, "/test-hello Denied")));
            assertTrue(player.state().messages().stream()
                    .anyMatch(message -> message.contains("do not have permission")));
            assertEquals(1, plugin.commands().size());

            player.setOp(true);
            assertTrue(server.onMain(() -> server.runtime().commandDispatcher()
                    .dispatch(player, "/th Allowed")));
            assertEquals("th|CmdPlayer|Allowed", plugin.commands().get(1));

            assertTrue(server.onMain(() -> server.runtime().commandDispatcher()
                    .dispatch(player, "/commandplugin:test-hello Prefixed")));
            assertEquals("test-hello|CmdPlayer|Prefixed", plugin.commands().get(2));
        }
    }

    @Test
    void unknownCommandsAndDisabledPluginsAreReported() throws Exception {
        try (TestServer server = new TestServer()) {
            TestPlugin plugin = server.attachPlugin("DisabledPlugin", YAML);
            server.enable(plugin);
            FerritePlayer player = server.onMain(() -> server.runtime().createPlayer(
                    "CmdPlayer2", UUID.randomUUID(), true, GameMode.SURVIVAL,
                    server.runtime().world("world"), 0.5, 65, 0.5));

            assertTrue(!server.onMain(() -> server.runtime().commandDispatcher()
                    .dispatch(player, "/definitely-not-a-command")));
            assertTrue(player.state().messages().stream()
                    .anyMatch(message -> message.contains("Unknown command")));

            server.disable(plugin);
            int before = player.state().messages().size();
            assertTrue(server.onMain(() -> server.runtime().commandDispatcher()
                    .dispatch(player, "/test-hello After")));
            assertTrue(player.state().messages().get(before).contains("is disabled"));
        }
    }

    @Test
    void preprocessEventCanCancelACommandLine() throws Exception {
        try (TestServer server = new TestServer()) {
            TestPlugin plugin = server.attachPlugin("PreprocessPlugin", YAML);
            server.enable(plugin);
            FerritePlayer player = server.onMain(() -> server.runtime().createPlayer(
                    "Preprocess", UUID.randomUUID(), true, GameMode.SURVIVAL,
                    server.runtime().world("world"), 0.5, 65, 0.5));
            Listener listener = new Listener() {
                @EventHandler
                public void preprocess(PlayerCommandPreprocessEvent event) {
                    if (event.getMessage().contains("blocked-command")) {
                        event.setCancelled(true);
                    }
                }
            };
            server.onMain(() -> plugin.getServer().getPluginManager().registerEvents(listener, plugin));

            assertTrue(server.onMain(() -> server.runtime().commandDispatcher()
                    .dispatch(player, "/blocked-command")));
            assertTrue(player.state().messages().stream()
                    .noneMatch(message -> message.contains("Unknown command")));
            assertTrue(plugin.commands().isEmpty());
        }
    }

    @Test
    void doubleSlashCommandAdventureMessageAndLocale() throws Exception {
        try (TestServer server = new TestServer()) {
            TestPlugin plugin = server.attachPlugin("DoubleSlashPlugin", YAML);
            server.enable(plugin);
            FerritePlayer player = server.onMain(() -> server.runtime().createPlayer(
                    "PosPlayer", UUID.randomUUID(), true, GameMode.SURVIVAL,
                    server.runtime().world("world"), 0.5, 65, 0.5));

            assertEquals(java.util.Locale.US, player.locale());
            assertEquals("en_us", player.getLocale());
            player.sendMessage(net.kyori.adventure.text.Component.text(
                    "First position set",
                    net.kyori.adventure.text.format.NamedTextColor.LIGHT_PURPLE));
            assertEquals(List.of("§dFirst position set"), player.state().messages());

            org.bukkit.command.Command slashCommand = new org.bukkit.command.Command("/pos1") {
                @Override
                public boolean execute(
                        org.bukkit.command.CommandSender sender,
                        String label,
                        String[] args) {
                    sender.sendMessage("ran:" + label + ":" + String.join(",", args));
                    return true;
                }
            };
            server.onMain(() -> server.runtime().server().getCommandMap()
                    .register("doubleslashplugin", slashCommand));

            assertTrue(server.onMain(() -> server.runtime().commandDispatcher()
                    .dispatch(player, "//pos1 0,65,0")));
            assertTrue(player.state().messages().contains("ran:/pos1:0,65,0"));
        }
    }
}
