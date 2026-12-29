package dev.ferrite.api;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import dev.ferrite.api.entity.FerritePlayer;
import dev.ferrite.api.scheduler.Regions;
import dev.ferrite.api.test.TestPlugin;
import dev.ferrite.api.test.TestServer;
import dev.ferrite.api.world.FerriteWorld;
import java.util.List;
import java.util.UUID;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.concurrent.CyclicBarrier;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import org.bukkit.GameMode;
import org.bukkit.World;
import org.bukkit.event.Event;
import org.bukkit.event.EventPriority;
import org.bukkit.event.HandlerList;
import org.bukkit.event.Listener;
import org.junit.jupiter.api.Test;

/** Tasks and events on the threads of regions, with threads that stand in for those. */
class RegionThreadsTest {

    /** Two regions, on either side of x = 0. */
    private static final class TwoRegions implements Regions, AutoCloseable {
        private final TestServer server;
        private final ExecutorService west = Executors.newSingleThreadExecutor(run -> new Thread(run, "west"));
        private final ExecutorService east = Executors.newSingleThreadExecutor(run -> new Thread(run, "east"));
        private final List<Integer> posts = new CopyOnWriteArrayList<>();
        private volatile boolean lose;

        TwoRegions(TestServer server) {
            this.server = server;
            server.runtime().setRegions(this);
        }

        @Override
        public boolean post(int task, World world, int chunkX, int chunkZ) {
            posts.add(chunkX);
            if (!lose) {
                (chunkX < 0 ? west : east).execute(() -> server.runtime().scheduler().runPosted(task));
            }
            return true;
        }

        @Override
        public boolean owns(World world, int minX, int minZ, int maxX, int maxZ) {
            boolean here = Thread.currentThread().getName().equals("west");
            return here ? maxX < 0 : minX >= 0;
        }

        @Override
        public void wake() {
        }

        /** Waits for what the regions were given. */
        void rest() throws Exception {
            west.submit(() -> {}).get(10, TimeUnit.SECONDS);
            east.submit(() -> {}).get(10, TimeUnit.SECONDS);
        }

        @Override
        public void close() {
            west.shutdownNow();
            east.shutdownNow();
        }
    }

    public static final class Said extends Event {
        private static final HandlerList HANDLERS = new HandlerList();

        @Override
        public HandlerList getHandlers() {
            return HANDLERS;
        }

        public static HandlerList getHandlerList() {
            return HANDLERS;
        }
    }

    private static TestPlugin plugin(TestServer server, String name, boolean regional) throws Exception {
        TestPlugin plugin = server.attachPlugin(name);
        if (regional) {
            server.runtime().plugins().supportsRegions(plugin);
        }
        server.enable(plugin);
        return plugin;
    }

    private static String thread() {
        return Thread.currentThread().getName().replaceAll("Test-Main.*", "main");
    }

    @Test
    void onlyPluginsThatSupportRegionsRunOnThem() throws Exception {
        try (TestServer server = new TestServer(); TwoRegions regions = new TwoRegions(server)) {
            TestPlugin regional = plugin(server, "Regional", true);
            TestPlugin old = plugin(server, "Old", false);
            World world = server.runtime().world("world");
            List<String> ran = new CopyOnWriteArrayList<>();
            CyclicBarrier both = new CyclicBarrier(2);
            for (int x : new int[] {-3, 3}) {
                regional.getServer().getRegionScheduler().run(regional, world, x, 0, task -> {
                    try {
                        both.await(10, TimeUnit.SECONDS);
                    } catch (Exception error) {
                        throw new IllegalStateException(error);
                    }
                    assertTrue(regional.getServer().isPrimaryThread());
                    assertFalse(regional.getServer().isGlobalTickThread());
                    assertTrue(regional.getServer().isOwnedByCurrentRegion(world, x, 0));
                    assertFalse(regional.getServer().isOwnedByCurrentRegion(world, x, 0, 5));
                    ran.add(thread());
                });
            }
            server.tick(1);
            regions.rest();
            assertEquals(List.of("east", "west"), ran.stream().sorted().toList());

            ran.clear();
            old.getServer().getRegionScheduler().run(old, world, 3, 0, task -> ran.add(thread()));
            regional.getServer().getGlobalRegionScheduler().run(regional, task -> ran.add(thread()));
            server.tick(1);
            assertEquals(List.of("main", "main"), ran);
        }
    }

    @Test
    void listenersOfOldPluginsHearOfRegionsOnTheirOwnThread() throws Exception {
        try (TestServer server = new TestServer(); TwoRegions regions = new TwoRegions(server)) {
            TestPlugin regional = plugin(server, "Regional", true);
            TestPlugin old = plugin(server, "Old", false);
            List<String> heard = new CopyOnWriteArrayList<>();
            var priorities = List.of(EventPriority.LOW, EventPriority.NORMAL, EventPriority.HIGH);
            var owners = List.of(regional, old, regional);
            for (int at = 0; at < 3; at++) {
                TestPlugin owner = owners.get(at);
                server.runtime().plugins().registerEvent(
                        Said.class, new Listener() {}, priorities.get(at),
                        (listener, event) -> heard.add(owner.getName() + " " + thread()), owner);
            }
            regional.getServer().getRegionScheduler().run(
                    regional, server.runtime().world("world"), 1, 0, task -> new Said().callEvent());
            server.tick(1);
            regions.rest();
            assertEquals(List.of("Regional east", "Old main", "Regional east"), heard);
        }
    }

    @Test
    void aTaskFollowsItsEntityToTheOtherRegion() throws Exception {
        try (TestServer server = new TestServer(); TwoRegions regions = new TwoRegions(server)) {
            TestPlugin plugin = plugin(server, "Regional", true);
            FerriteWorld world = server.runtime().world("world");
            FerritePlayer player = server.onMain(() -> server.runtime().playerJoined(server.runtime()
                    .createPlayer("Walker", UUID.randomUUID(), false, GameMode.SURVIVAL, world, 40, 65, 0)));
            List<String> ran = new CopyOnWriteArrayList<>();
            assertNotNull(player.getScheduler().run(plugin, task -> ran.add(thread()), null));
            CyclicBarrier gate = new CyclicBarrier(2);
            regions.east.execute(() -> {
                try {
                    gate.await(10, TimeUnit.SECONDS);
                } catch (Exception error) {
                    throw new IllegalStateException(error);
                }
            });
            server.tick(1);
            server.onMain(() -> player.state().setPosition(-40, 65, 0, 0, 0));
            gate.await(10, TimeUnit.SECONDS);
            regions.rest();
            assertEquals(List.of(), ran);
            server.tick(1);
            regions.rest();
            assertEquals(List.of("west"), ran);
            assertEquals(List.of(2, -3), regions.posts);
        }
    }

    @Test
    void whatNoRegionRunsIsRunByThePlugins() throws Exception {
        try (TestServer server = new TestServer(); TwoRegions regions = new TwoRegions(server)) {
            TestPlugin plugin = plugin(server, "Regional", true);
            World world = server.runtime().world("world");
            List<String> ran = new CopyOnWriteArrayList<>();
            regions.lose = true;
            plugin.getServer().getRegionScheduler().run(plugin, world, 1, 0, task -> ran.add(thread()));
            server.tick(20);
            assertEquals(List.of(), ran);
            server.tick(120);
            assertEquals(List.of("main"), ran);
        }
    }

    @Test
    void aRepeatingTaskRunsOncePerPeriodAndStopsWithItsPlugin() throws Exception {
        try (TestServer server = new TestServer(); TwoRegions regions = new TwoRegions(server)) {
            TestPlugin plugin = plugin(server, "Regional", true);
            World world = server.runtime().world("world");
            AtomicInteger ran = new AtomicInteger();
            plugin.getServer().getRegionScheduler().runAtFixedRate(
                    plugin, world, 1, 0, task -> ran.incrementAndGet(), 1, 2);
            for (int tick = 0; tick < 9; tick++) {
                server.tick(1);
                regions.rest();
            }
            assertEquals(5, ran.get());
            server.disable(plugin);
            server.tick(4);
            regions.rest();
            assertEquals(5, ran.get());
            assertEquals(0, server.runtime().scheduler().taskCount());
        }
    }

    @Test
    void aDelayedTaskIsGivenToItsRegionWhenDueAndCanStillBeCancelled() throws Exception {
        try (TestServer server = new TestServer(); TwoRegions regions = new TwoRegions(server)) {
            TestPlugin plugin = plugin(server, "Regional", true);
            World world = server.runtime().world("world");
            List<String> ran = new CopyOnWriteArrayList<>();
            var scheduler = plugin.getServer().getRegionScheduler();
            scheduler.runDelayed(plugin, world, -1, 0, task -> ran.add(thread()), 3);
            server.tick(2);
            assertEquals(List.of(), regions.posts);
            server.tick(1);
            regions.rest();
            assertEquals(List.of("west"), ran);

            // The region has the task but is busy with something else.
            CyclicBarrier gate = new CyclicBarrier(2);
            regions.west.execute(() -> {
                try {
                    gate.await(10, TimeUnit.SECONDS);
                } catch (Exception error) {
                    throw new IllegalStateException(error);
                }
            });
            var late = scheduler.run(plugin, world, -1, 0, task -> ran.add("cancelled"));
            server.tick(1);
            assertEquals(2, regions.posts.size());
            assertEquals(
                    io.papermc.paper.threadedregions.scheduler.ScheduledTask.CancelledState.CANCELLED_BY_CALLER,
                    late.cancel());
            gate.await(10, TimeUnit.SECONDS);
            regions.rest();
            assertEquals(List.of("west"), ran);
            assertEquals(0, server.runtime().scheduler().taskCount());
        }
    }

    @Test
    void consumersAreTheBodiesOfBukkitTasks() throws Exception {
        try (TestServer server = new TestServer()) {
            TestPlugin plugin = plugin(server, "Old", false);
            AtomicInteger ran = new AtomicInteger();
            plugin.getServer().getScheduler().runTaskTimer(plugin, task -> {
                if (ran.incrementAndGet() == 3) {
                    task.cancel();
                }
            }, 1, 1);
            assertEquals(0, ran.get());
            server.tick(6);
            assertEquals(3, ran.get());
        }
    }

    @Test
    void asyncTasksThatWaitDoNotHoldUpOthers() throws Exception {
        try (TestServer server = new TestServer()) {
            TestPlugin plugin = plugin(server, "Old", false);
            CyclicBarrier all = new CyclicBarrier(6);
            for (int task = 0; task < 5; task++) {
                plugin.getServer().getScheduler().runTaskAsynchronously(plugin, () -> {
                    try {
                        all.await(10, TimeUnit.SECONDS);
                    } catch (Exception error) {
                        throw new IllegalStateException(error);
                    }
                });
            }
            all.await(10, TimeUnit.SECONDS);
        }
    }
}
