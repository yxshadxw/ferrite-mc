package dev.ferrite.api.event;

import static dev.ferrite.api.event.FerriteEvents.on;

import com.destroystokyo.paper.event.server.AsyncTabCompleteEvent;
import com.destroystokyo.paper.event.server.AsyncTabCompleteEvent.Completion;
import com.google.gson.Gson;
import dev.ferrite.api.FerriteRuntime;
import dev.ferrite.api.entity.FerritePlayer;
import dev.ferrite.host.Bootstrap;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.logging.Level;
import org.bukkit.command.Command;
import org.bukkit.event.player.PlayerCommandSendEvent;
import org.bukkit.event.server.TabCompleteEvent;

/** The commands players see, and what they may put behind them. */
final class CommandEvents {
    private CommandEvents() {}

    private static final Gson JSON = new Gson();

    static void register() {
        // Commands of plugins depend on permissions only the plugins know, so these two come
        // whether or not a plugin listens.
        on("player_commands", (runtime, data) -> {
            FerritePlayer player = data.player();
            return (player == null ? new Answer() : hide(runtime, player, data.list("commands"))).done();
        });
        on("tab_complete", (runtime, data) -> {
            FerritePlayer player = data.player();
            if (player != null) {
                complete(runtime, player, data);
            }
            return new Answer().done();
        });
    }

    private static Answer hide(FerriteRuntime runtime, FerritePlayer player, List<?> commands) {
        Set<String> all = new LinkedHashSet<>();
        commands.forEach(name -> all.add(String.valueOf(name)));
        Set<String> shown = new LinkedHashSet<>(all);
        shown.removeIf(name -> {
            Command command = runtime.commandDispatcher().commandMap().getCommand(name);
            return command != null && !command.testPermissionSilent(player);
        });
        new PlayerCommandSendEvent(player, shown).callEvent();
        all.removeAll(shown);
        return all.isEmpty() ? new Answer() : new Answer().say("hidden", List.copyOf(all));
    }

    private static void complete(FerriteRuntime runtime, FerritePlayer player, EventData data) {
        if (AsyncTabCompleteEvent.getHandlerList().getRegisteredListeners().length == 0) {
            finish(runtime, player, data);
            return;
        }
        Thread.ofPlatform().daemon().name("Tab Complete").start(() -> {
            AsyncTabCompleteEvent event =
                    new AsyncTabCompleteEvent(player, data.text("command"), true, null);
            event.callEvent();
            if (event.isCancelled()) {
                suggest(player, data, List.of());
            } else if (event.isHandled()) {
                suggest(player, data, event.completions());
            } else {
                runtime.runOnMainThread(() -> finish(runtime, player, data));
            }
        });
    }

    private static void finish(FerriteRuntime runtime, FerritePlayer player, EventData data) {
        String typed = data.text("command");
        List<String> found = new ArrayList<>(completions(runtime, player, typed, data.list("names")));
        TabCompleteEvent event = new TabCompleteEvent(player, typed, found, true, player.getLocation());
        event.callEvent();
        suggest(player, data, event.isCancelled()
                ? List.of()
                : event.getCompletions().stream().map(Completion::completion).toList());
    }

    /** What the command of a plugin suggests, or the names the server found. */
    private static List<String> completions(
            FerriteRuntime runtime, FerritePlayer player, String typed, List<?> names) {
        String[] words = (typed.startsWith("/") ? typed.substring(1) : typed).split(" ", -1);
        String label = words[0].toLowerCase(Locale.ROOT);
        Command command = words.length < 2 ? null : runtime.commandDispatcher().commandMap().getCommand(label);
        if (command == null) {
            return names.stream().map(String::valueOf).toList();
        }
        if (!command.testPermissionSilent(player)) {
            return List.of();
        }
        try {
            String[] arguments = Arrays.copyOfRange(words, 1, words.length);
            List<String> found = command.tabComplete(player, label, arguments, player.getLocation());
            return found == null ? List.of() : found;
        } catch (RuntimeException error) {
            runtime.logger().log(Level.SEVERE, "Could not complete '" + typed + "'", error);
            return List.of();
        }
    }

    private static void suggest(FerritePlayer player, EventData data, List<Completion> completions) {
        List<Map<String, Object>> suggestions = new ArrayList<>();
        for (Completion completion : completions) {
            Map<String, Object> suggestion = new LinkedHashMap<>();
            suggestion.put("text", completion.suggestion());
            if (completion.tooltip() != null) {
                suggestion.put("tooltip", Answer.json(completion.tooltip()));
            }
            suggestions.add(suggestion);
        }
        Bootstrap.hostCall("player.suggestions", JSON.toJson(Map.of(
                "uuid", player.getUniqueId().toString(),
                "id", data.whole("id"),
                "start", data.whole("start"),
                "length", data.whole("length"),
                "suggestions", suggestions)));
    }
}
