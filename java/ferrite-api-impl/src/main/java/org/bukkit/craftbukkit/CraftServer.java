package org.bukkit.craftbukkit;

import dev.ferrite.api.FerriteRuntime;
import dev.ferrite.api.server.FerriteServer;

/**
 * The server under the class name plugins look at to tell which kind of server they run on. Nothing
 * else of CraftBukkit is here.
 */
public final class CraftServer extends FerriteServer {

    public CraftServer(FerriteRuntime runtime) {
        super(runtime);
    }

    // Looked up by reflection as a method of this very class.
    @Override
    public org.bukkit.command.CommandMap getCommandMap() {
        return super.getCommandMap();
    }
}
