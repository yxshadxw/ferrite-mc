package dev.ferrite.fixtures.world;

import com.destroystokyo.paper.event.server.AsyncTabCompleteEvent;
import java.util.List;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer;
import org.bukkit.Bukkit;
import org.bukkit.event.EventHandler;
import org.bukkit.event.Listener;
import org.bukkit.event.player.AsyncPlayerPreLoginEvent;
import org.bukkit.event.player.PlayerChangedWorldEvent;
import org.bukkit.event.player.PlayerCommandSendEvent;
import org.bukkit.event.player.PlayerJoinEvent;
import org.bukkit.event.player.PlayerKickEvent;
import org.bukkit.event.player.PlayerLoginEvent;
import org.bukkit.event.player.PlayerQuitEvent;
import org.bukkit.event.player.PlayerRegisterChannelEvent;
import org.bukkit.event.server.TabCompleteEvent;
import org.bukkit.event.weather.WeatherChangeEvent;

/** Decides who comes in, what everyone reads about it and what players can complete. */
final class SessionChecks implements Listener {

    private final WorldPlugin plugin;

    SessionChecks(WorldPlugin plugin) {
        this.plugin = plugin;
    }

    void register() {
        plugin.check("sessions", () -> Bukkit.getPluginManager().registerEvents(this, plugin));
        plugin.check("kick", () -> Bukkit.getPlayerExact("Guest").kick(Component.text("Out with you")));
        plugin.check("dry", () -> WorldPlugin.yes(!Bukkit.getWorlds().getFirst().hasStorm(), "it rains"));
        plugin.getCommand("check").setTabCompleter((sender, command, label, arguments) ->
                List.of("one-" + sender.getName(), "two-" + arguments.length));
    }

    private static String plain(Component text) {
        return text == null ? "-" : PlainTextComponentSerializer.plainText().serialize(text);
    }

    @EventHandler
    void on(AsyncPlayerPreLoginEvent event) throws InterruptedException {
        plugin.heard(event, event.getName(), event.getAddress().getHostAddress(), Bukkit.isPrimaryThread());
        if (event.getName().equals("Stranger")) {
            // As if it were looked up somewhere.
            Thread.sleep(300);
            event.disallow(AsyncPlayerPreLoginEvent.Result.KICK_OTHER, Component.text("Nobody knows you"));
        }
    }

    @EventHandler
    void on(PlayerLoginEvent event) {
        plugin.heard(event, event.getPlayer().getName(), event.getResult());
        switch (event.getPlayer().getName()) {
            case "Late" -> event.disallow(PlayerLoginEvent.Result.KICK_OTHER, Component.text("Too late"));
            case "Guest" -> event.allow();
            default -> { }
        }
    }

    @EventHandler
    void on(PlayerJoinEvent event) {
        plugin.heard(event, event.getPlayer().getName(), event.getPlayer().getVirtualHost().getHostString());
        event.joinMessage(Component.text("Look, " + event.getPlayer().getName()));
    }

    @EventHandler
    void on(PlayerQuitEvent event) {
        plugin.heard(event, event.getPlayer().getName(), event.getReason());
        event.quitMessage(Component.text("Gone is " + event.getPlayer().getName()));
    }

    @EventHandler
    void on(PlayerKickEvent event) {
        plugin.heard(event, event.getPlayer().getName(), plain(event.reason()), event.getCause());
        if (plain(event.reason()).equals("Not really")) {
            event.setCancelled(true);
        }
        event.reason(Component.text("Changed: " + plain(event.reason())));
    }

    @EventHandler
    void on(PlayerChangedWorldEvent event) {
        plugin.heard(event, event.getFrom().getName(), event.getPlayer().getWorld().getName());
    }

    @EventHandler
    void on(PlayerCommandSendEvent event) {
        plugin.heard(event, event.getPlayer().getName(), event.getCommands().contains("check"));
        event.getCommands().remove("check");
    }

    @EventHandler
    void on(AsyncTabCompleteEvent event) {
        plugin.heard(event, event.getBuffer(), Bukkit.isPrimaryThread());
        if (event.getBuffer().endsWith("fast")) {
            event.setCompletions(List.of("faster"));
            event.setHandled(true);
        }
    }

    @EventHandler
    void on(TabCompleteEvent event) {
        plugin.heard(event, event.getBuffer(), event.getCompletions());
        if (event.getBuffer().endsWith("none")) {
            event.setCancelled(true);
        }
    }

    @EventHandler
    void on(PlayerRegisterChannelEvent event) {
        plugin.heard(event, event.getChannel(), event.getPlayer().getListeningPluginChannels().size());
    }

    @EventHandler
    void on(WeatherChangeEvent event) {
        plugin.heard(event, event.getWorld().getName(), event.toWeatherState());
        event.setCancelled(event.toWeatherState());
    }
}
