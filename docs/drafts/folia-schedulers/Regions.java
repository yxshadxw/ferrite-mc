package dev.ferrite.api.scheduler;

import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import dev.ferrite.host.Bootstrap;
import org.bukkit.World;

/** The regions of the server, each of which ticks on a thread of its own. */
public interface Regions {

    /**
     * Has the region that owns a chunk run {@link FerriteScheduler#runPosted}; {@code false} when
     * the server has no regions.
     */
    boolean post(int task, World world, int chunkX, int chunkZ);

    /** Whether the region of this thread owns all these chunks. */
    boolean owns(World world, int minX, int minZ, int maxX, int maxZ);

    /** Has the thread of the plugins run what waits for it now, not with the next tick. */
    void wake();

    /** Those of the server around this JVM. */
    Regions HOSTED = new Regions() {
        @Override
        public boolean post(int task, World world, int chunkX, int chunkZ) {
            JsonObject request = new JsonObject();
            request.addProperty("id", task);
            request.addProperty("world", world.getKey().asString());
            request.addProperty("x", chunkX);
            request.addProperty("z", chunkZ);
            return ask("region.run", request);
        }

        @Override
        public boolean owns(World world, int minX, int minZ, int maxX, int maxZ) {
            JsonObject request = new JsonObject();
            request.addProperty("world", world.getKey().asString());
            request.addProperty("min_x", minX);
            request.addProperty("min_z", minZ);
            request.addProperty("max_x", maxX);
            request.addProperty("max_z", maxZ);
            return ask("region.owns", request);
        }

        @Override
        public void wake() {
            ask("region.wake", new JsonObject());
        }

        private boolean ask(String op, JsonObject request) {
            JsonObject answer = JsonParser.parseString(Bootstrap.hostCall(op, request.toString()))
                    .getAsJsonObject();
            return answer.has("result") && answer.get("result").getAsBoolean();
        }
    };
}
