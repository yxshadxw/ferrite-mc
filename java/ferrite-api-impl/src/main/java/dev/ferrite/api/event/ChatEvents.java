package dev.ferrite.api.event;

import static dev.ferrite.api.event.FerriteEvents.on;

import dev.ferrite.api.FerriteRuntime;
import dev.ferrite.api.entity.FerritePlayer;
import io.papermc.paper.chat.ChatRenderer;
import io.papermc.paper.event.player.AsyncChatEvent;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import net.kyori.adventure.audience.Audience;
import net.kyori.adventure.chat.SignedMessage;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer;
import org.bukkit.entity.Player;
import org.bukkit.event.player.AsyncPlayerChatEvent;
import org.bukkit.event.player.PlayerCommandPreprocessEvent;

/** What players write. */
final class ChatEvents {
    private ChatEvents() {}

    private static final String PLAIN_FORMAT = "<%1$s> %2$s";

    static void register() {
        on("player_chat", (runtime, data) -> {
            FerritePlayer player = data.player();
            return (player == null ? new Answer() : chat(runtime, player, data.text("message"))).done();
        }, AsyncPlayerChatEvent.class, AsyncChatEvent.class);

        PlayerEvents.of("player_command", (player, data) -> {
            String message = data.text("message");
            PlayerCommandPreprocessEvent event = new PlayerCommandPreprocessEvent(player, message);
            return Answer.to(event).value("message", message, event.getMessage());
        }, PlayerCommandPreprocessEvent.class);
    }

    private static Answer chat(FerriteRuntime runtime, FerritePlayer player, String text) {
        Set<Player> everyone = new LinkedHashSet<>(runtime.onlinePlayers());
        AsyncPlayerChatEvent old =
                new AsyncPlayerChatEvent(false, player, text, new LinkedHashSet<>(everyone));
        old.callEvent();

        LegacyComponentSerializer legacy = LegacyComponentSerializer.legacySection();
        Component written = old.getMessage().equals(text)
                ? Component.text(text)
                : legacy.deserialize(old.getMessage());
        ChatRenderer usual = ChatRenderer.defaultRenderer();
        ChatRenderer renderer = PLAIN_FORMAT.equals(old.getFormat())
                ? usual
                : ChatRenderer.viewerUnaware((source, name, message) -> legacy.deserialize(String.format(
                        old.getFormat(), legacy.serialize(name), legacy.serialize(message))));
        Set<Audience> viewers = new LinkedHashSet<>(old.getRecipients());
        viewers.add(runtime.consoleSender());
        AsyncChatEvent event = new AsyncChatEvent(
                false, player, viewers, renderer, written, Component.text(text), SignedMessage.system(text, null));
        event.setCancelled(old.isCancelled());
        Answer answer = Answer.to(event);
        if (answer.cancelled()) {
            return answer;
        }

        String plain = PlainTextComponentSerializer.plainText().serialize(event.message());
        answer.value("message", text, plain);
        List<Player> readers = new ArrayList<>();
        event.viewers().forEach(viewer -> {
            if (viewer instanceof Player reader) {
                readers.add(reader);
            }
        });
        boolean everyoneReads = new HashSet<>(readers).equals(everyone);
        if (event.renderer() == usual && event.message().equals(Component.text(plain)) && everyoneReads) {
            return answer;
        }

        if (event.renderer() instanceof ChatRenderer.ViewerUnaware) {
            answer.say("line", Answer.json(line(event, runtime.consoleSender())));
            return everyoneReads
                    ? answer
                    : answer.say("readers", readers.stream()
                            .map(reader -> reader.getUniqueId().toString())
                            .toList());
        }
        // Everyone may read something else, so the server only gets the line for the log.
        Map<Player, Component> lines = new LinkedHashMap<>();
        readers.forEach(reader -> lines.put(reader, line(event, reader)));
        lines.forEach(Player::sendMessage);
        return answer.say("line", Answer.json(line(event, runtime.consoleSender())))
                .say("readers", List.of());
    }

    private static Component line(AsyncChatEvent event, Audience viewer) {
        Player player = event.getPlayer();
        return event.renderer().render(player, player.displayName(), event.message(), viewer);
    }
}
