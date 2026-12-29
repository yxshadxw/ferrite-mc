package dev.ferrite.api.inventory;

import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import dev.ferrite.api.entity.FerriteEntity;
import java.lang.ref.Cleaner;
import java.util.concurrent.atomic.AtomicLong;

/** The slots of an inventory a plugin made, once players look into it. */
record MadeSlots(long id, AtomicLong revision) implements Slots {

    private static final AtomicLong IDS = new AtomicLong();
    private static final Cleaner DROPPED = Cleaner.create();

    /** Hands what is in {@code inventory} to the server, which keeps it as long as the inventory is used. */
    static MadeSlots of(FerriteInventory inventory) {
        long id = IDS.incrementAndGet();
        JsonObject request = new JsonObject();
        request.addProperty("id", id);
        request.addProperty("size", inventory.getSize());
        request.add("slots", inventory.filled());
        FerriteEntity.ask("menu.make", request);
        MadeSlots slots = new MadeSlots(id, new AtomicLong(-1));
        inventory.moveTo(slots);
        DROPPED.register(inventory, () -> forget(id));
        return slots;
    }

    private static void forget(long id) {
        try {
            JsonObject request = new JsonObject();
            request.addProperty("id", id);
            FerriteEntity.ask("menu.forget", request);
        } catch (RuntimeException | LinkageError stopped) {
            // The server is gone, and with it the inventory.
        }
    }

    @Override
    public boolean remote() {
        return true;
    }

    @Override
    public JsonObject read() {
        JsonObject request = new JsonObject();
        request.addProperty("id", id);
        request.addProperty("revision", revision.get());
        JsonElement answer = FerriteEntity.ask("menu.items", request);
        if (!(answer instanceof JsonObject items)) {
            return null;
        }
        revision.set(items.get("revision").getAsLong());
        return items.getAsJsonObject("slots");
    }

    @Override
    public long write(JsonObject slots) {
        JsonObject request = new JsonObject();
        request.addProperty("id", id);
        request.add("slots", slots);
        FerriteEntity.ask("menu.change", request);
        return 0;
    }
}
