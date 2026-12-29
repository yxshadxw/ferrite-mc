package dev.ferrite.api.scheduler;

import dev.ferrite.api.FerriteRuntime;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.Executor;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.PriorityBlockingQueue;
import java.util.concurrent.RejectedExecutionException;
import java.util.concurrent.ScheduledThreadPoolExecutor;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.function.Consumer;
import java.util.function.Function;
import java.util.function.Supplier;
import org.bukkit.plugin.Plugin;
import org.bukkit.scheduler.BukkitRunnable;
import org.bukkit.scheduler.BukkitTask;
import org.bukkit.scheduler.BukkitWorker;

/**
 * A Bukkit scheduler driven by the host's tick loop.
 *
 * <p>Synchronous tasks run only inside {@link #tick()}, which requires the server main
 * thread. Async tasks run on a separate daemon pool and never touch the main-thread queue.
 * Plugin disable cancels that plugin's tasks; a cancelled task never runs again.
 */
public final class FerriteScheduler extends UnsupportedBukkitSchedulerBase {

    private final FerriteRuntime runtime;
    private final AtomicInteger nextTaskId = new AtomicInteger(1);
    private final Map<Integer, FerriteTask> tasks = new ConcurrentHashMap<>();
    /** Any thread may add to it; only the tick takes from it. */
    private final PriorityBlockingQueue<FerriteTask> syncQueue = new PriorityBlockingQueue<>(
            11,
            Comparator.comparingLong(FerriteTask::dueTick).thenComparingInt(FerriteTask::getTaskId));
    private final AtomicInteger asyncWorkerId = new AtomicInteger(1);
    /** Tasks may wait for as long as they like, so each gets a thread. */
    private final ExecutorService asyncExecutor = Executors.newCachedThreadPool(
            runnable -> daemon(runnable, "Ferrite-Async-" + asyncWorkerId.getAndIncrement()));
    private final ScheduledThreadPoolExecutor asyncTimer = new ScheduledThreadPoolExecutor(
            1, runnable -> daemon(runnable, "Ferrite-Async-Timer"));
    /** What the regions were asked to run. */
    private final Map<Integer, FerriteTask> posted = new ConcurrentHashMap<>();

    /** After this many ticks the region is not going to run a task, such as when it was unloaded. */
    private static final int LOST = 100;

    private volatile long currentTick;

    public FerriteScheduler(FerriteRuntime runtime) {
        this.runtime = runtime;
        this.asyncTimer.setRemoveOnCancelPolicy(true);
    }

    private static Thread daemon(Runnable runnable, String name) {
        Thread thread = new Thread(runnable, name);
        thread.setDaemon(true);
        return thread;
    }

    public long currentTick() {
        return currentTick;
    }

    public int taskCount() {
        return tasks.size();
    }

    /** Run one server tick of synchronous tasks. Host-only, main thread only. */
    public void tick() {
        runtime.requirePrimaryThread("BukkitScheduler#tick");
        currentTick = currentTick + 1;
        if (currentTick % 20 == 0 && !posted.isEmpty()) {
            for (FerriteTask task : posted.values()) {
                if (task.postedTick() + LOST <= currentTick) {
                    runWithoutRegion(task.getTaskId());
                }
            }
        }
        int guard = 0;
        while (true) {
            FerriteTask next = syncQueue.peek();
            if (next == null || next.dueTick() > currentTick) {
                break;
            }
            syncQueue.poll();
            if (!tasks.containsKey(next.getTaskId())) {
                continue;
            }
            if (next.isCancelled() || !next.getOwner().isEnabled()) {
                finish(next);
                continue;
            }
            if (!post(next)) {
                run(next);
            }
            if (++guard > 1_000_000) {
                throw new IllegalStateException(
                        "Scheduler tick did not settle; a task keeps scheduling itself");
            }
        }
    }

    private void run(FerriteTask task) {
        task.runSync();
        if (task.repeating() && !task.isCancelled() && task.getOwner().isEnabled()) {
            // A region runs it a little later than it was due, which must not add up.
            task.reschedule(Math.max(task.dueTick() + task.period(), currentTick + 1));
            syncQueue.add(task);
        } else {
            finish(task);
        }
    }

    /** Has a region run a due task; {@code false} if it is for the thread of the plugins. */
    private boolean post(FerriteTask task) {
        if (task.where() == null || !runtime.plugins().isRegional(task.getOwner())) {
            return false;
        }
        Place place = task.where().get();
        if (place == null) {
            return false;
        }
        task.post(place, currentTick);
        posted.put(task.getTaskId(), task);
        if (runtime.regions().post(task.getTaskId(), place.world(), place.chunkX(), place.chunkZ())) {
            return true;
        }
        posted.remove(task.getTaskId());
        return task.claim() == null;
    }

    /** Runs a task on the region it was given to, whose thread this is. */
    public void runPosted(int id) {
        FerriteTask task = posted.remove(id);
        Place asked = task == null ? null : task.claim();
        if (asked == null) {
            return;
        }
        if (task.isCancelled() || !task.getOwner().isEnabled()) {
            finish(task);
            return;
        }
        runtime.runInRegion(() -> {
            Place now = task.where().get();
            if (now != null && !now.equals(asked)
                    && !runtime.regions().owns(
                            now.world(), now.chunkX(), now.chunkZ(), now.chunkX(), now.chunkZ())) {
                // The entity went to another region meanwhile, which gets the task next.
                syncQueue.add(task);
                return;
            }
            run(task);
        });
    }

    /** Runs a task on the thread of the plugins because there is no region for it. */
    public void runWithoutRegion(int id) {
        FerriteTask task = posted.remove(id);
        if (task == null || task.claim() == null) {
            return;
        }
        if (task.isCancelled() || !task.getOwner().isEnabled()) {
            finish(task);
            return;
        }
        run(task);
    }

    public void shutdown() {
        for (FerriteTask task : new ArrayList<>(tasks.values())) {
            finish(task);
        }
        asyncTimer.shutdownNow();
        asyncExecutor.shutdownNow();
    }

    void taskCancelled(FerriteTask task) {
        tasks.remove(task.getTaskId());
        posted.remove(task.getTaskId());
    }

    private void finish(FerriteTask task) {
        tasks.remove(task.getTaskId());
        task.cancel();
    }

    private FerriteTask scheduleSync(Plugin plugin, Runnable runnable, long delay, long period) {
        Objects.requireNonNull(runnable, "runnable");
        return start(create(plugin, true, period), task -> runnable, delay);
    }

    private FerriteTask scheduleSync(
            Plugin plugin, Consumer<? super BukkitTask> consumer, long delay, long period) {
        Objects.requireNonNull(consumer, "consumer");
        return start(create(plugin, true, period), task -> () -> consumer.accept(task), delay);
    }

    private FerriteTask scheduleAsync(Plugin plugin, Runnable runnable, long delay, long period) {
        Objects.requireNonNull(runnable, "runnable");
        return startAsync(
                create(plugin, false, period * 50L), task -> runnable, delay * 50L, TimeUnit.MILLISECONDS);
    }

    private FerriteTask scheduleAsync(
            Plugin plugin, Consumer<? super BukkitTask> consumer, long delay, long period) {
        Objects.requireNonNull(consumer, "consumer");
        return startAsync(
                create(plugin, false, period * 50L),
                task -> () -> consumer.accept(task),
                delay * 50L,
                TimeUnit.MILLISECONDS);
    }

    private FerriteTask create(Plugin plugin, boolean sync, long period) {
        Objects.requireNonNull(plugin, "plugin");
        return new FerriteTask(
                this, nextTaskId.getAndIncrement(), plugin, () -> {}, sync, period > 0, Math.max(0, period), 0);
    }

    private FerriteTask start(FerriteTask task, Function<FerriteTask, Runnable> body, long delay) {
        task.bindRunnable(body.apply(task));
        task.reschedule(currentTick + Math.max(1, delay));
        tasks.put(task.getTaskId(), task);
        syncQueue.add(task);
        return task;
    }

    private FerriteTask startAsync(
            FerriteTask task, Function<FerriteTask, Runnable> body, long delay, TimeUnit unit) {
        task.bindRunnable(body.apply(task));
        tasks.put(task.getTaskId(), task);
        Runnable hand = () -> handOver(task);
        long first = Math.max(0, delay);
        if (task.repeating()) {
            task.setFuture(asyncTimer.scheduleAtFixedRate(hand, first, task.period(), unit));
        } else if (first == 0) {
            hand.run();
        } else {
            task.setFuture(asyncTimer.schedule(hand, first, unit));
        }
        return task;
    }

    /** Gives an async task a thread, unless it still runs from the time before. */
    private void handOver(FerriteTask task) {
        if (!task.handOver()) {
            return;
        }
        try {
            asyncExecutor.execute(() -> {
                try {
                    runAsync(task);
                } finally {
                    task.handedBack();
                }
            });
        } catch (RejectedExecutionException stopped) {
            finish(task);
        }
    }

    /** {@code where} is the place whose region runs the task, {@code null} for no region. */
    FerriteScheduledTask scheduleSyncFolia(
            Supplier<Place> where,
            Plugin plugin,
            Consumer<io.papermc.paper.threadedregions.scheduler.ScheduledTask> consumer,
            long delayTicks,
            long periodTicks) {
        Objects.requireNonNull(consumer, "task");
        FerriteTask task = create(plugin, true, periodTicks);
        task.setWhere(where);
        FerriteScheduledTask scheduled = new FerriteScheduledTask(task);
        start(task, ignored -> () -> consumer.accept(scheduled), delayTicks);
        return scheduled;
    }

    FerriteScheduledTask scheduleAsyncFolia(
            Plugin plugin,
            Consumer<io.papermc.paper.threadedregions.scheduler.ScheduledTask> consumer,
            long delay,
            long period,
            TimeUnit unit) {
        Objects.requireNonNull(consumer, "task");
        Objects.requireNonNull(unit, "unit");
        FerriteTask task = create(plugin, false, period);
        FerriteScheduledTask scheduled = new FerriteScheduledTask(task);
        startAsync(task, ignored -> () -> consumer.accept(scheduled), delay, unit);
        return scheduled;
    }

    private void runAsync(FerriteTask task) {
        if (task.isCancelled() || !task.getOwner().isEnabled()) {
            finish(task);
            return;
        }
        task.runAsync();
        if (!task.repeating()) {
            finish(task);
        }
    }

    @Override
    public int scheduleSyncDelayedTask(Plugin plugin, Runnable task, long delay) {
        return scheduleSync(plugin, task, delay, 0).getTaskId();
    }

    @Override
    public int scheduleSyncDelayedTask(Plugin plugin, BukkitRunnable task, long delay) {
        return scheduleSyncDelayedTask(plugin, (Runnable) task, delay);
    }

    @Override
    public int scheduleSyncDelayedTask(Plugin plugin, Runnable task) {
        return scheduleSyncDelayedTask(plugin, task, 0);
    }

    @Override
    public int scheduleSyncDelayedTask(Plugin plugin, BukkitRunnable task) {
        return scheduleSyncDelayedTask(plugin, (Runnable) task, 0);
    }

    @Override
    public int scheduleSyncRepeatingTask(Plugin plugin, Runnable task, long delay, long period) {
        return scheduleSync(plugin, task, delay, period).getTaskId();
    }

    @Override
    public int scheduleSyncRepeatingTask(Plugin plugin, BukkitRunnable task, long delay, long period) {
        return scheduleSyncRepeatingTask(plugin, (Runnable) task, delay, period);
    }

    @Override
    public int scheduleAsyncDelayedTask(Plugin plugin, Runnable task, long delay) {
        return scheduleAsync(plugin, task, delay, 0).getTaskId();
    }

    @Override
    public int scheduleAsyncDelayedTask(Plugin plugin, Runnable task) {
        return scheduleAsyncDelayedTask(plugin, task, 0);
    }

    @Override
    public int scheduleAsyncRepeatingTask(Plugin plugin, Runnable task, long delay, long period) {
        return scheduleAsync(plugin, task, delay, period).getTaskId();
    }

    @Override
    public <T> java.util.concurrent.Future<T> callSyncMethod(Plugin plugin, java.util.concurrent.Callable<T> task) {
        Objects.requireNonNull(task, "task");
        CompletableFuture<T> future = new CompletableFuture<>();
        scheduleSync(plugin, () -> {
            try {
                future.complete(task.call());
            } catch (Throwable throwable) {
                future.completeExceptionally(throwable);
            }
        }, 0, 0);
        return future;
    }

    @Override
    public void cancelTask(int taskId) {
        FerriteTask task = tasks.remove(taskId);
        if (task != null) {
            task.cancel();
        }
    }

    @Override
    public void cancelTasks(Plugin plugin) {
        for (FerriteTask task : new ArrayList<>(tasks.values())) {
            if (task.getOwner() == plugin) {
                finish(task);
            }
        }
    }

    @Override
    public boolean isCurrentlyRunning(int taskId) {
        FerriteTask task = tasks.get(taskId);
        return task != null && task.running();
    }

    @Override
    public boolean isQueued(int taskId) {
        FerriteTask task = tasks.get(taskId);
        return task != null && !task.isCancelled() && !task.running();
    }

    @Override
    public List<BukkitWorker> getActiveWorkers() {
        return List.of();
    }

    @Override
    public List<BukkitTask> getPendingTasks() {
        return List.copyOf(tasks.values());
    }

    @Override
    public BukkitTask runTask(Plugin plugin, Runnable task) {
        return scheduleSync(plugin, task, 0, 0);
    }

    @Override
    public void runTask(Plugin plugin, Consumer<? super BukkitTask> consumer) {
        scheduleSync(plugin, consumer, 0, 0);
    }

    @Override
    public BukkitTask runTask(Plugin plugin, BukkitRunnable task) {
        return runTask(plugin, (Runnable) task);
    }

    @Override
    public BukkitTask runTaskAsynchronously(Plugin plugin, Runnable task) {
        return scheduleAsync(plugin, task, 0, 0);
    }

    @Override
    public void runTaskAsynchronously(Plugin plugin, Consumer<? super BukkitTask> consumer) {
        scheduleAsync(plugin, consumer, 0, 0);
    }

    @Override
    public BukkitTask runTaskAsynchronously(Plugin plugin, BukkitRunnable task) {
        return runTaskAsynchronously(plugin, (Runnable) task);
    }

    @Override
    public BukkitTask runTaskLater(Plugin plugin, Runnable task, long delay) {
        return scheduleSync(plugin, task, delay, 0);
    }

    @Override
    public void runTaskLater(Plugin plugin, Consumer<? super BukkitTask> consumer, long delay) {
        scheduleSync(plugin, consumer, delay, 0);
    }

    @Override
    public BukkitTask runTaskLater(Plugin plugin, BukkitRunnable task, long delay) {
        return runTaskLater(plugin, (Runnable) task, delay);
    }

    @Override
    public BukkitTask runTaskLaterAsynchronously(Plugin plugin, Runnable task, long delay) {
        return scheduleAsync(plugin, task, delay, 0);
    }

    @Override
    public void runTaskLaterAsynchronously(
            Plugin plugin, Consumer<? super BukkitTask> consumer, long delay) {
        scheduleAsync(plugin, consumer, delay, 0);
    }

    @Override
    public BukkitTask runTaskLaterAsynchronously(Plugin plugin, BukkitRunnable task, long delay) {
        return runTaskLaterAsynchronously(plugin, (Runnable) task, delay);
    }

    @Override
    public BukkitTask runTaskTimer(Plugin plugin, Runnable task, long delay, long period) {
        return scheduleSync(plugin, task, delay, period);
    }

    @Override
    public void runTaskTimer(
            Plugin plugin, Consumer<? super BukkitTask> consumer, long delay, long period) {
        scheduleSync(plugin, consumer, delay, period);
    }

    @Override
    public BukkitTask runTaskTimer(Plugin plugin, BukkitRunnable task, long delay, long period) {
        return runTaskTimer(plugin, (Runnable) task, delay, period);
    }

    @Override
    public BukkitTask runTaskTimerAsynchronously(
            Plugin plugin, Runnable task, long delay, long period) {
        return scheduleAsync(plugin, task, delay, period);
    }

    @Override
    public void runTaskTimerAsynchronously(
            Plugin plugin, Consumer<? super BukkitTask> consumer, long delay, long period) {
        scheduleAsync(plugin, consumer, delay, period);
    }

    @Override
    public BukkitTask runTaskTimerAsynchronously(
            Plugin plugin, BukkitRunnable task, long delay, long period) {
        return runTaskTimerAsynchronously(plugin, (Runnable) task, delay, period);
    }

    @Override
    public Executor getMainThreadExecutor(Plugin plugin) {
        Objects.requireNonNull(plugin, "plugin");
        return command -> {
            if (runtime.mainThread().isPrimaryThread()) {
                command.run();
            } else {
                runtime.mainThread().execute(command);
            }
        };
    }
}
