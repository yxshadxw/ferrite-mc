package dev.ferrite.api.scheduler;

import io.papermc.paper.threadedregions.scheduler.RegionScheduler;
import io.papermc.paper.threadedregions.scheduler.ScheduledTask;
import java.util.Objects;
import java.util.function.Consumer;
import org.bukkit.World;
import org.bukkit.plugin.Plugin;

/**
 * Folia's {@link RegionScheduler}. The tasks of plugins that say {@code folia-supported} run on the
 * thread of the region that owns the chunk, those of the others on the one thread of the plugins.
 */
public final class FerriteRegionScheduler implements RegionScheduler {

    private final FerriteScheduler scheduler;

    public FerriteRegionScheduler(FerriteScheduler scheduler) {
        this.scheduler = Objects.requireNonNull(scheduler, "scheduler");
    }

    @Override
    public void execute(Plugin plugin, World world, int chunkX, int chunkZ, Runnable run) {
        Objects.requireNonNull(run, "run");
        run(plugin, world, chunkX, chunkZ, ignored -> run.run());
    }

    @Override
    public ScheduledTask run(
            Plugin plugin, World world, int chunkX, int chunkZ, Consumer<ScheduledTask> task) {
        Place place = place(world, chunkX, chunkZ);
        return scheduler.scheduleSyncFolia(() -> place, plugin, task, 1L, 0L);
    }

    @Override
    public ScheduledTask runDelayed(
            Plugin plugin,
            World world,
            int chunkX,
            int chunkZ,
            Consumer<ScheduledTask> task,
            long delayTicks) {
        Place place = place(world, chunkX, chunkZ);
        return scheduler.scheduleSyncFolia(() -> place, plugin, task, Math.max(1L, delayTicks), 0L);
    }

    @Override
    public ScheduledTask runAtFixedRate(
            Plugin plugin,
            World world,
            int chunkX,
            int chunkZ,
            Consumer<ScheduledTask> task,
            long initialDelayTicks,
            long periodTicks) {
        Place place = place(world, chunkX, chunkZ);
        return scheduler.scheduleSyncFolia(
                () -> place, plugin, task, Math.max(1L, initialDelayTicks), Math.max(1L, periodTicks));
    }

    private static Place place(World world, int chunkX, int chunkZ) {
        return new Place(Objects.requireNonNull(world, "world"), chunkX, chunkZ);
    }
}
