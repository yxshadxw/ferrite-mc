package dev.ferrite.api.event;

import static dev.ferrite.api.event.FerriteEvents.on;

import dev.ferrite.host.EventResult;
import io.papermc.paper.threadedregions.RegionizedServerInitEvent;
import org.bukkit.event.server.ServerLoadEvent;

/** Events of the server as a whole. */
final class ServerEvents {
    private ServerEvents() {}

    static void register() {
        on("server_loaded", (runtime, data) -> {
            new RegionizedServerInitEvent().callEvent();
            new ServerLoadEvent(ServerLoadEvent.LoadType.STARTUP).callEvent();
            return EventResult.pass();
        }, ServerLoadEvent.class, RegionizedServerInitEvent.class);
    }
}
