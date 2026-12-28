package dev.ferrite.api.inventory;

import com.google.gson.JsonObject;
import org.bukkit.Location;

/** Where the items of an inventory are. */
public interface Slots {

    /** Only in the inventory itself: nobody else has it open yet, or there is no server. */
    Slots HERE = new Slots() {
        @Override
        public boolean remote() {
            return false;
        }

        @Override
        public JsonObject read() {
            return null;
        }

        @Override
        public long write(JsonObject slots) {
            return 0;
        }
    };

    /** Whether the server has the items. */
    boolean remote();

    /** The filled slots by their numbers, or {@code null} when nothing changed since the last time. */
    JsonObject read();

    /**
     * Sends {@code was} and {@code now} of the slots plugins changed. What is read counts again for
     * them once {@link #applied} has reached the number this returns.
     */
    long write(JsonObject slots);

    /** The last change that what was read knows of. */
    default long applied() {
        return 0;
    }

    default Location location() {
        return null;
    }
}
