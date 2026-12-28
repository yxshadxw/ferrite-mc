package dev.ferrite.api.event;

import static dev.ferrite.api.event.FerriteEvents.on;

import com.destroystokyo.paper.profile.ProfileProperty;
import com.google.gson.Gson;
import dev.ferrite.api.FerriteRuntime;
import dev.ferrite.api.entity.FerritePlayer;
import dev.ferrite.api.entity.FerritePlayerProfile;
import dev.ferrite.api.inventory.FerriteHostInventoryBridge;
import dev.ferrite.host.Bootstrap;
import dev.ferrite.host.EventResult;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.util.ArrayList;
import java.util.Collection;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.UUID;
import java.util.logging.Level;
import net.kyori.adventure.text.Component;
import org.bukkit.Location;
import org.bukkit.event.player.AsyncPlayerPreLoginEvent;
import org.bukkit.event.player.PlayerChangedMainHandEvent;
import org.bukkit.event.player.PlayerChangedWorldEvent;
import org.bukkit.event.player.PlayerKickEvent;
import org.bukkit.event.player.PlayerLocaleChangeEvent;
import org.bukkit.event.player.PlayerLoginEvent;
import org.bukkit.event.player.PlayerPreLoginEvent;
import org.bukkit.event.player.PlayerRegisterChannelEvent;
import org.bukkit.event.player.PlayerUnregisterChannelEvent;
import org.bukkit.inventory.MainHand;
import org.spigotmc.event.player.PlayerSpawnLocationEvent;

/** Players who want to come in, come in, are thrown out, leave and go to other worlds. */
public final class SessionEvents {
    private SessionEvents() {}

    private static final Gson JSON = new Gson();

    static void register() {
        // The runtime follows who is online whether or not a plugin listens.
        on("player_join", (runtime, data) -> {
            FerritePlayer player = arriving(runtime, data);
            FerriteHostInventoryBridge.attach(player);
            Component usual = Answer.component(data.text("message"));
            spawn(player);
            Component message = runtime.joins(player, usual);
            return new Answer().message("message", usual, message).done();
        });
        on("player_quit", (runtime, data) -> {
            Component usual = Answer.component(data.text("message"));
            Component message = runtime.quits(data.id("player_uuid"), usual);
            return new Answer().message("message", usual, message).done();
        });

        // Plugins may look players up in a database first. The server waits for the answer
        // without holding up anyone else.
        on("player_login", (runtime, data) -> {
            Thread.ofPlatform()
                    .daemon()
                    .name("User Authenticator")
                    .start(() -> decide(runtime, data));
            return EventResult.pass();
        }, AsyncPlayerPreLoginEvent.class, PlayerPreLoginEvent.class, PlayerLoginEvent.class);

        PlayerEvents.of("player_kick", (player, data) -> kick(
                player,
                Answer.component(data.text("reason")),
                data.constant("cause", PlayerKickEvent.Cause.class, PlayerKickEvent.Cause.UNKNOWN)),
                PlayerKickEvent.class);

        PlayerEvents.plain("player_changed_world", (player, data) ->
                new PlayerChangedWorldEvent(player, data.world("from")), PlayerChangedWorldEvent.class);

        on("player_settings", (runtime, data) -> {
            FerritePlayer player = data.player();
            EventData client = data.inner("client");
            if (player != null && client != null) {
                changed(player, client);
            }
            return EventResult.pass();
        });

        // Plugins ask the player for these whether or not they listen.
        on("player_channels", (runtime, data) -> {
            FerritePlayer player = data.player();
            if (player == null) {
                return EventResult.pass();
            }
            boolean listens = data.flag("listens");
            for (Object name : data.list("channels")) {
                String channel = String.valueOf(name);
                if (listens ? player.state().channels().add(channel) : player.state().channels().remove(channel)) {
                    (listens
                            ? new PlayerRegisterChannelEvent(player, channel)
                            : new PlayerUnregisterChannelEvent(player, channel)).callEvent();
                }
            }
            return EventResult.pass();
        });
    }

    /** Asks whether a player may be thrown out, and remembers what everyone reads then. */
    public static Answer kick(FerritePlayer player, Component reason, PlayerKickEvent.Cause cause) {
        Component usual = Component.translatable(
                "multiplayer.player.left",
                net.kyori.adventure.text.format.NamedTextColor.YELLOW,
                Component.text(player.getName()));
        PlayerKickEvent event = new PlayerKickEvent(player, reason, usual, cause);
        Answer answer = Answer.to(event);
        if (!answer.cancelled() && !usual.equals(event.leaveMessage())) {
            player.state().setLeaveMessage(event.leaveMessage());
        }
        return answer.message("reason", reason, event.reason());
    }

    /** The player the event is about, who may have been made for an earlier event. */
    private static FerritePlayer arriving(FerriteRuntime runtime, EventData data) {
        FerritePlayer player = runtime.arriving(data.id("player_uuid"), data.text("player_name"));
        if (data.has("properties")) {
            FerritePlayerProfile profile = player.state().playerProfile();
            profile.clearProperties();
            profile.setProperties(properties(data.inners("properties")));
        }
        EventData client = data.inner("client");
        if (client == null) {
            return player;
        }
        InetAddress address = address(client);
        player.state().setAddress(new InetSocketAddress(address, 0));
        if (client.has("host")) {
            player.state().setVirtualHost(
                    InetSocketAddress.createUnresolved(client.text("host"), client.whole("port")));
        }
        options(player, client);
        return player;
    }

    /** What the client of the player is set to. */
    private static void options(FerritePlayer player, EventData client) {
        if (client.has("locale")) {
            player.state().setLocale(client.text("locale"));
            player.state().setViewDistance(client.whole("view_distance"));
            player.state().setMainHand(hand(client));
            player.state().skinParts().setRaw(client.whole("skin_parts"));
        }
    }

    private static MainHand hand(EventData client) {
        return client.flag("left_handed") ? MainHand.LEFT : MainHand.RIGHT;
    }

    /** The player changed the settings of the client while online. */
    private static void changed(FerritePlayer player, EventData client) {
        MainHand hand = hand(client);
        if (hand != player.getMainHand()) {
            new PlayerChangedMainHandEvent(player, hand).callEvent();
        }
        String locale = client.text("locale");
        if (locale != null && !locale.equals(player.getLocale())) {
            new PlayerLocaleChangeEvent(player, locale).callEvent();
        }
        options(player, client);
    }

    /** Where a player comes in, which plugins may change before anyone sees them. */
    @SuppressWarnings("deprecation")
    private static void spawn(FerritePlayer player) {
        Location usual = player.getLocation();
        PlayerSpawnLocationEvent event = new PlayerSpawnLocationEvent(player, usual.clone());
        event.callEvent();
        if (!usual.equals(event.getSpawnLocation())) {
            player.teleport(event.getSpawnLocation());
        }
    }

    private static InetAddress address(EventData client) {
        String address = client == null ? null : client.text("address");
        return address == null ? InetAddress.getLoopbackAddress() : InetAddress.ofLiteral(address);
    }

    private static List<ProfileProperty> properties(List<EventData> described) {
        List<ProfileProperty> properties = new ArrayList<>();
        for (EventData property : described) {
            properties.add(new ProfileProperty(
                    property.text("name"), property.text("value"), property.text("signature")));
        }
        return properties;
    }

    /** Asks the plugins about a login and tells the server what they said. */
    private static void decide(FerriteRuntime runtime, EventData data) {
        Map<String, Object> answer = new LinkedHashMap<>();
        // Unless the plugins say something else, the server's own decision stands.
        answer.put("refused", data.has("refused"));
        try {
            if (early(data, answer)) {
                runtime.callOnMainThread(() -> {
                    login(runtime, data, answer);
                    return null;
                });
            }
        } catch (RuntimeException error) {
            runtime.logger().log(Level.SEVERE, "The login of " + data.text("player_name") + " failed", error);
        } finally {
            answer.put("login", data.text("login"));
            Bootstrap.hostCall("login.decided", JSON.toJson(answer));
        }
    }

    /** Whether the player may go on after {@code AsyncPlayerPreLoginEvent}. */
    private static boolean early(EventData data, Map<String, Object> answer) {
        String name = data.text("player_name");
        UUID id = data.id("player_uuid");
        EventData client = data.inner("client");
        InetAddress address = address(client);
        List<ProfileProperty> before = properties(data.inners("properties"));
        FerritePlayerProfile profile = new FerritePlayerProfile(id, name);
        profile.setProperties(before);
        AsyncPlayerPreLoginEvent event = new AsyncPlayerPreLoginEvent(
                name, address, new InetSocketAddress(address, 0), id, false, profile,
                client == null ? null : client.text("host"), null);
        event.callEvent();
        if (event.getLoginResult() != AsyncPlayerPreLoginEvent.Result.ALLOWED) {
            refuse(answer, event.kickMessage());
            return false;
        }
        Collection<ProfileProperty> now = event.getPlayerProfile().getProperties();
        if (!List.copyOf(now).equals(before)) {
            List<Map<String, Object>> changed = new ArrayList<>();
            for (ProfileProperty property : now) {
                Map<String, Object> described = new LinkedHashMap<>();
                described.put("name", property.getName());
                described.put("value", property.getValue());
                described.put("signature", property.getSignature());
                changed.add(described);
            }
            answer.put("properties", changed);
        }
        return true;
    }

    @SuppressWarnings({"deprecation", "removal"})
    private static void login(FerriteRuntime runtime, EventData data, Map<String, Object> answer) {
        FerritePlayer player = arriving(runtime, data);
        InetAddress address = player.getAddress().getAddress();
        PlayerPreLoginEvent early =
                new PlayerPreLoginEvent(player.getName(), address, player.getUniqueId());
        early.callEvent();
        if (early.getResult() != PlayerPreLoginEvent.Result.ALLOWED) {
            refuse(answer, early.kickMessage());
            return;
        }
        InetSocketAddress host = player.getVirtualHost();
        Component usual = data.has("message") ? Answer.component(data.text("message")) : Component.empty();
        PlayerLoginEvent event = new PlayerLoginEvent(
                player,
                host == null ? "" : host.getHostString() + ":" + host.getPort(),
                address,
                data.constant("refused", PlayerLoginEvent.Result.class, PlayerLoginEvent.Result.ALLOWED),
                usual,
                address);
        event.callEvent();
        boolean refused = event.getResult() != PlayerLoginEvent.Result.ALLOWED;
        answer.put("refused", refused);
        if (refused && !event.kickMessage().equals(usual)) {
            refuse(answer, event.kickMessage());
        }
        if (refused) {
            runtime.forgetArrival(player.getUniqueId());
        }
    }

    private static void refuse(Map<String, Object> answer, Component message) {
        answer.put("refused", true);
        answer.put("message", Answer.json(message));
    }
}
