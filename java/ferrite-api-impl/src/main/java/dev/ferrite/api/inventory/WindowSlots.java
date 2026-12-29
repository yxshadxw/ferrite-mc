package dev.ferrite.api.inventory;

import com.google.gson.JsonObject;
import org.bukkit.Location;

/** The slots of a window that only the player who looks into it has. */
final class WindowSlots implements Slots {

    private final Windows windows;
    private long token;
    /** The window when it was last seen; it stays that way once it is closed. */
    private JsonObject last;

    WindowSlots(Windows windows, long token) {
        this.windows = windows;
        this.token = token;
    }

    void token(long token) {
        this.token = token;
        this.last = null;
    }

    void last(JsonObject window) {
        this.last = window;
    }

    JsonObject window() {
        windows.look();
        JsonObject now = windows.shown(token);
        if (now != null) {
            last = now;
        } else if (token == 0) {
            last = null;
        }
        return last;
    }

    void cost(int levels) {
        JsonObject change = new JsonObject();
        change.addProperty("cost", levels);
        windows.change(token, change);
    }

    @Override
    public boolean remote() {
        return windows.hosted();
    }

    @Override
    public JsonObject read() {
        JsonObject window = window();
        if (window == null) {
            return token == 0 ? new JsonObject() : null;
        }
        return window.get("items") instanceof JsonObject items ? items : new JsonObject();
    }

    @Override
    public long write(JsonObject slots) {
        JsonObject change = new JsonObject();
        change.add("slots", slots);
        return windows.change(token, change);
    }

    @Override
    public long applied() {
        return windows.applied();
    }

    @Override
    public Location location() {
        JsonObject window = window();
        return window == null ? null : windows.location(window);
    }

    @Override
    public boolean equals(Object other) {
        return other instanceof WindowSlots slots && slots.windows == windows && slots.token == token;
    }

    @Override
    public int hashCode() {
        return Long.hashCode(token);
    }
}
