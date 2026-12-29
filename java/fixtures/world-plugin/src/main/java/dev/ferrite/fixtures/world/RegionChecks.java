package dev.ferrite.fixtures.world;

import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.CyclicBarrier;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicReference;
import org.bukkit.Bukkit;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.entity.ArmorStand;
import org.bukkit.entity.Item;
import org.bukkit.event.EventHandler;
import org.bukkit.event.Listener;
import org.bukkit.event.entity.ItemSpawnEvent;
import org.bukkit.inventory.ItemStack;

/** Works on the threads of the regions, at the spawn and at a chunk far from it. */
final class RegionChecks implements Listener {

    /**
     * The chunk of the other region; the test keeps it loaded. A region reaches some sections of 16
     * chunks past what it holds.
     */
    private static final int FAR = 128;

    private final WorldPlugin plugin;
    private final AtomicReference<Throwable> wrong = new AtomicReference<>();
    private final AtomicInteger done = new AtomicInteger();

    /** How often each of the endless tasks ran. */
    private final Map<String, AtomicInteger> turns = new ConcurrentHashMap<>();
    private final AtomicInteger changes = new AtomicInteger();
    private volatile boolean together;

    RegionChecks(WorldPlugin plugin) {
        this.plugin = plugin;
    }

    void register() {
        plugin.check("regions_apart", this::apart);
        plugin.check("regions_entity", this::entity);
        plugin.check("regions_none", this::none);
        plugin.check("regions_rate", this::rate);
        plugin.check("regions_busy", this::busy);
        plugin.check("regions_turns", () -> {
            Map<String, Integer> before = counts();
            plugin.later(60, () -> {
                settled(done.get());
                Map<String, Integer> after = counts();
                before.forEach((name, count) -> WorldPlugin.yes(
                        after.get(name) > count, name + " stands still at " + count));
                plugin.getLogger().info("regions changed " + changes.get() + " times");
            });
        });
        plugin.check("regions_rest", () -> {
            Bukkit.getScheduler().cancelTasks(plugin);
            ItemSpawnEvent.getHandlerList().unregister((Listener) this);
        });
    }

    private Map<String, Integer> counts() {
        Map<String, Integer> now = new ConcurrentHashMap<>();
        turns.forEach((name, count) -> now.put(name, count.get()));
        return now;
    }

    private static World world() {
        return Bukkit.getWorlds().getFirst();
    }

    private static Location at(int chunkX, double y) {
        return new Location(world(), chunkX * 16 + 8.5, y, 8.5);
    }

    /** Keeps what goes wrong on another thread for the check to say. */
    private void attempt(WorldPlugin.Check work) {
        try {
            work.run();
            done.incrementAndGet();
        } catch (Throwable error) {
            wrong.compareAndSet(null, error);
        }
    }

    private void settled(int expected) throws Exception {
        if (wrong.get() != null) {
            throw new AssertionError("in a region: " + wrong.get(), wrong.get());
        }
        WorldPlugin.same(expected, done.get());
    }

    private void start() {
        wrong.set(null);
        done.set(0);
    }

    private static void here(int chunkX) {
        WorldPlugin.yes(Bukkit.isPrimaryThread(), "the thread may use the API");
        WorldPlugin.yes(!Bukkit.isGlobalTickThread(), "it is the thread of a region");
        WorldPlugin.yes(Bukkit.isOwnedByCurrentRegion(world(), chunkX, 0), "it owns its chunk");
    }

    /** Both tasks wait for each other, so they only end when they run at the same time. */
    private void apart() {
        start();
        CyclicBarrier both = new CyclicBarrier(2);
        for (int chunkX : new int[] {0, FAR}) {
            Bukkit.getRegionScheduler().run(plugin, world(), chunkX, 0, task -> attempt(() -> {
                here(chunkX);
                WorldPlugin.yes(
                        !Bukkit.isOwnedByCurrentRegion(world(), FAR - chunkX, 0), "it owns all chunks");
                WorldPlugin.yes(
                        !Bukkit.isOwnedByCurrentRegion(world(), 0, 0, FAR, 0), "it owns those between");
                Block block = world().getBlockAt(at(chunkX, 140));
                block.setType(Material.GOLD_BLOCK);
                WorldPlugin.same(Material.GOLD_BLOCK, block.getType());
                both.await(10, TimeUnit.SECONDS);
            }));
        }
        WorldPlugin.yes(Bukkit.isGlobalTickThread(), "commands run on the thread of the plugins");
        WorldPlugin.yes(Bukkit.isOwnedByCurrentRegion(world(), FAR, 0), "which may use all chunks");
        plugin.later(30, () -> settled(2));
    }

    private void entity() {
        start();
        ArmorStand stand = world().spawn(at(0, 141), ArmorStand.class, made -> made.setGravity(false));
        plugin.later(5, () -> {
            stand.getScheduler().run(plugin, task -> attempt(() -> {
                here(0);
                WorldPlugin.yes(Bukkit.isOwnedByCurrentRegion(stand), "it owns the entity");
                stand.teleport(at(FAR, 141));
            }), null);
            plugin.later(10, () -> {
                settled(1);
                stand.getScheduler().run(plugin, task -> attempt(() -> here(FAR)), null);
                plugin.later(5, () -> {
                    settled(2);
                    AtomicInteger ran = new AtomicInteger();
                    stand.getScheduler().runDelayed(
                            plugin,
                            task -> ran.incrementAndGet(),
                            () -> attempt(() -> WorldPlugin.yes(!stand.isValid(), "it is gone")),
                            5);
                    stand.remove();
                    plugin.later(15, () -> {
                        settled(3);
                        WorldPlugin.same(0, ran.get());
                    });
                });
            });
        });
    }

    /** Where nothing is loaded there is no region, and the task still runs. */
    private void none() {
        start();
        Bukkit.getRegionScheduler().run(plugin, world(), 9000, 9000, task -> attempt(() ->
                WorldPlugin.yes(Bukkit.isGlobalTickThread(), "the thread of the plugins runs it")));
        plugin.later(10, () -> settled(1));
    }

    /** A task of every tick keeps up with the ticks. */
    private void rate() {
        start();
        var task = Bukkit.getRegionScheduler().runAtFixedRate(
                plugin, world(), FAR, 0, ignored -> attempt(() -> here(FAR)), 1, 1);
        plugin.later(60, () -> {
            task.cancel();
            int ran = done.get();
            WorldPlugin.yes(ran > 30 && ran <= 61, "it ran " + ran + " times in 60 ticks");
            settled(ran);
        });
    }

    /** Everything that waits for something else, all the time and on every thread. */
    private void busy() {
        start();
        turns.clear();
        changes.set(0);
        Bukkit.getPluginManager().registerEvents(this, plugin);
        ArmorStand stand = world().spawn(at(0, 141), ArmorStand.class, made -> made.setGravity(false));
        for (int chunkX : new int[] {0, FAR}) {
            forever("region " + chunkX, count -> Bukkit.getRegionScheduler().runAtFixedRate(
                    plugin, world(), chunkX, 0, task -> attempt(() -> {
                        work(chunkX, count);
                        if (chunkX == 0) {
                            boolean now = Bukkit.isOwnedByCurrentRegion(world(), FAR, 0);
                            if (now != together) {
                                together = now;
                                changes.incrementAndGet();
                            }
                        }
                        // Waits for the thread of the plugins.
                        if (count.get() % 5 == 0) {
                            Bukkit.dispatchCommand(Bukkit.getConsoleSender(), "worldfixture:check nothing");
                        }
                    }), 1, 1));
        }
        forever("entity", count -> stand.getScheduler().runAtFixedRate(plugin, task -> attempt(() -> {
            count.incrementAndGet();
            stand.teleport(at(count.get() % 2 == 0 ? 0 : FAR, 141));
        }), () -> wrong.compareAndSet(null, new AssertionError("the entity is gone")), 1, 7));
        forever("plugins", count -> Bukkit.getGlobalRegionScheduler().runAtFixedRate(
                plugin, task -> attempt(() -> {
                    work(0, count);
                    work(FAR, count);
                }), 1, 2));
        forever("async", count -> Bukkit.getAsyncScheduler().runAtFixedRate(
                plugin, task -> attempt(() -> {
                    count.incrementAndGet();
                    world().getBlockAt(at(FAR, 142)).getType();
                    Bukkit.getScheduler().callSyncMethod(plugin, () -> 1).get(20, TimeUnit.SECONDS);
                }), 50, 50, TimeUnit.MILLISECONDS));
    }

    private void forever(String name, java.util.function.Consumer<AtomicInteger> start) {
        AtomicInteger count = new AtomicInteger();
        turns.put(name, count);
        start.accept(count);
    }

    private void work(int chunkX, AtomicInteger count) {
        int turn = count.incrementAndGet();
        Block block = world().getBlockAt(at(chunkX, 142));
        block.setType(turn % 2 == 0 ? Material.STONE : Material.DIRT);
        block.getState();
        if (turn % 10 == 0) {
            Item item = world().dropItem(at(chunkX, 150), new ItemStack(Material.STICK));
            item.remove();
        }
    }

    @EventHandler
    void on(ItemSpawnEvent event) {
        event.getEntity().getItemStack();
        event.getLocation().getBlock().getType();
    }
}
