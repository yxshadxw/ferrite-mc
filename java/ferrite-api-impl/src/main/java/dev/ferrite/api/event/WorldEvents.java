package dev.ferrite.api.event;

import static dev.ferrite.api.event.FerriteEvents.on;

import org.bukkit.event.weather.ThunderChangeEvent;
import org.bukkit.event.weather.WeatherChangeEvent;
import org.bukkit.event.world.ChunkLoadEvent;
import org.bukkit.event.world.ChunkUnloadEvent;
import org.bukkit.event.world.EntitiesLoadEvent;
import org.bukkit.event.world.EntitiesUnloadEvent;
import org.bukkit.event.world.WorldLoadEvent;

/** Events about worlds and their chunks. */
final class WorldEvents {
    private WorldEvents() {}

    static void register() {
        on("chunk_loaded", (runtime, data) -> Answer.to(new ChunkLoadEvent(
                        data.world().getChunkAt(data.whole("x"), data.whole("z"), false), data.flag("new")))
                .done(), ChunkLoadEvent.class);
        on("chunk_unloaded", (runtime, data) -> Answer.to(new ChunkUnloadEvent(
                        data.world().getChunkAt(data.whole("x"), data.whole("z"), false), true))
                .cancelled(false)
                .done(), ChunkUnloadEvent.class);
        on("entities_loaded", (runtime, data) -> Answer.to(new EntitiesLoadEvent(
                        data.world().getChunkAt(data.whole("x"), data.whole("z"), false), data.allDescribed("entities")))
                .done(), EntitiesLoadEvent.class);
        on("entities_unloaded", (runtime, data) -> Answer.to(new EntitiesUnloadEvent(
                        data.world().getChunkAt(data.whole("x"), data.whole("z"), false), data.allDescribed("entities")))
                .done(), EntitiesUnloadEvent.class);
        on("world_loaded", (runtime, data) ->
                Answer.to(new WorldLoadEvent(data.world())).done(), WorldLoadEvent.class);
        on("weather_changing", (runtime, data) -> Answer.to(data.flag("thunder")
                        ? new ThunderChangeEvent(data.world(), data.flag("to_weather_state"))
                        : new WeatherChangeEvent(data.world(), data.flag("to_weather_state")))
                .done(), WeatherChangeEvent.class, ThunderChangeEvent.class);
    }
}
