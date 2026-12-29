package dev.ferrite.api.inventory;

import com.google.gson.JsonObject;
import dev.ferrite.api.entity.FerriteEntity;
import java.util.UUID;

/** The slots of a player's ender chest. */
record EnderSlots(Windows windows, UUID player) implements Slots {

    @Override
    public boolean remote() {
        return windows.hosted();
    }

    @Override
    public JsonObject read() {
        windows.look();
        JsonObject request = new JsonObject();
        request.addProperty("uuid", player.toString());
        return FerriteEntity.ask("player.ender", request) instanceof JsonObject slots ? slots : null;
    }

    @Override
    public long write(JsonObject slots) {
        JsonObject ender = new JsonObject();
        ender.add("slots", slots);
        return windows.tell("ender", ender);
    }

    @Override
    public long applied() {
        return windows.applied();
    }
}
