package dev.ferrite.api.event;

import dev.ferrite.api.FerriteRuntime;
import dev.ferrite.api.plugin.FerritePluginLoader;
import dev.ferrite.host.EventResult;
import dev.ferrite.host.HostEvents;
import java.util.BitSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import org.bukkit.event.Cancellable;
import org.bukkit.event.Event;

/**
 * Which plugin events each event of the server stands for, and what turns the one into the other.
 *
 * <p>The server only sends what has a listener, so an event costs nothing until a plugin wants it.
 */
public final class FerriteEvents {

    /** Turns what the server sent into a plugin event, and what listeners did into the answer. */
    interface Handler {
        EventResult handle(FerriteRuntime runtime, EventData data) throws Exception;
    }

    private record Entry(Handler handler, List<Class<? extends Event>> types) {}

    private static final Map<String, Entry> ENTRIES = new LinkedHashMap<>();

    static {
        ServerEvents.register();
        PlayerEvents.register();
        BlockEvents.register();
        EntityEvents.register();
        MotionEvents.register();
        ThingEvents.register();
        LifeEvents.register();
        MenuEvents.register();
        WorldEvents.register();
    }

    private FerriteEvents() {}

    @SafeVarargs
    static void on(String name, Handler handler, Class<? extends Event>... types) {
        if (ENTRIES.put(name, new Entry(handler, List.of(types))) != null) {
            throw new IllegalStateException("two handlers for " + name);
        }
    }

    /** The answer of the plugins, or {@code null} when this table has no handler for the event. */
    public static EventResult fire(FerriteRuntime runtime, String name, Map<String, Object> payload) {
        Entry entry = ENTRIES.get(name);
        if (entry == null || entry.handler == null) {
            return null;
        }
        try {
            return entry.handler.handle(runtime, new EventData(runtime, payload));
        } catch (RuntimeException error) {
            throw error;
        } catch (Exception error) {
            throw new IllegalStateException("the event " + name + " failed", error);
        }
    }

    /** Asks the listeners and says whether one of them cancelled the event. */
    static EventResult answer(Event event) {
        event.callEvent();
        return event instanceof Cancellable cancellable && cancellable.isCancelled()
                ? EventResult.cancel()
                : EventResult.pass();
    }

    /** One bit for each name in {@link HostEvents#NAMES}: whether the server has to send it. */
    public static BitSet wanted() {
        BitSet wanted = new BitSet();
        for (int bit = 0; bit < HostEvents.NAMES.size(); bit++) {
            Entry entry = ENTRIES.get(HostEvents.NAMES.get(bit));
            if (entry == null) {
                continue;
            }
            // Without a type the event is for Ferrite itself, such as the list of players.
            boolean listened = entry.types.isEmpty();
            for (Class<? extends Event> type : entry.types) {
                listened |= FerritePluginLoader.handlerList(type).getRegisteredListeners().length > 0;
            }
            wanted.set(bit, listened);
        }
        return wanted;
    }

    /** The classes of all plugin events the server can cause. */
    public static List<Class<? extends Event>> types() {
        return ENTRIES.values().stream().flatMap(entry -> entry.types.stream()).distinct().toList();
    }
}
