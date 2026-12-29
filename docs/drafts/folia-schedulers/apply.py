import re,shutil,pathlib
J='java/ferrite-api-impl/src/main/java/dev/ferrite/api/'
H='java/ferrite-host/src/main/java/dev/ferrite/host/'
G='crates/ferrite-server/src/game/'
P='crates/ferrite-server/src/plugin_host/'
def ed(path,*pairs):
    s=open(path).read()
    for a,b in pairs:
        assert s.count(a)==1,(path,s.count(a),a[:90])
        s=s.replace(a,b)
    open(path,'w').write(s)
shutil.copy('docs/drafts/folia-schedulers/plugin_regions.rs',G); shutil.copy('docs/drafts/folia-schedulers/regions.rs',P)
shutil.copy('docs/drafts/folia-schedulers/Regions.java',J+'scheduler/'); shutil.copy('docs/drafts/folia-schedulers/Place.java',J+'scheduler/')
# --- region crate
ed('crates/ferrite-region/src/lib.rs',("""impl<D: RegionData, G: Send + 'static> Handle<D, G> {
""","""impl<D: RegionData, G: Send + 'static> Handle<D, G> {
    /// The region that owns `chunk` now.
    pub fn owner(&self, chunk: ChunkPos) -> Option<RegionId> {
        self.shared.state.lock().topology.owner(chunk)
    }
    /// Whether `region` owns every chunk from `from` to `to`, both included.
    pub fn owns(&self, region: RegionId, from: ChunkPos, to: ChunkPos) -> bool {
        let s = self.shared.state.lock();
        let (from, to) = (s.topology.section_of(from), s.topology.section_of(to));
        (from.0..=to.0).all(|x| {
            (from.1..=to.1).all(|z| {
                let section = s.topology.sections.get(&SectionPos(x, z));
                section.is_some_and(|(_, owner)| *owner == region)
            })
        })
    }
"""))
# --- game loop
s=open(G+'mod.rs').read()
a=s.index("                         // Paper's / Folia's region scheduler: run each due task")
b=s.index("                         // Paper's entity scheduler: the only entities plugins hold are players")
s=s[:a]+"                         plugin_regions::run_due(&worlds, plugins);\n"+s[b:]
s=s.replace("pub(crate) mod plugin_recipes;\n","pub(crate) mod plugin_recipes;\npub(crate) mod plugin_regions;\n",1)
open(G+'mod.rs','w').write(s)
ed(G+'plugin_types.rs',("""    fn run_region_task(&self, _task: RegionTask) -> Result<(), Error> {
        Ok(())
    }
""","""    fn run_region_task(&self, _task: RegionTask) -> Result<(), Error> {
        Ok(())
    }
    /// A region-scheduler task whose chunk no region owns; must not wait for the task.
    fn region_task_without_region(&self, _task: RegionTask) {}
"""))
ed(P+'composite.rs',("""    fn take_entity_tasks(&self) -> Vec<EntityTask> {
        self.layers""","""    fn region_task_without_region(&self, task: RegionTask) {
        for layer in &self.layers {
            layer.region_task_without_region(task.clone());
        }
    }

    fn take_entity_tasks(&self) -> Vec<EntityTask> {
        self.layers"""))
ed(P+'profiler.rs',("""    fn take_entity_tasks(&self) -> Vec<EntityTask> {
        self.inner""","""    fn region_task_without_region(&self, task: RegionTask) {
        self.inner.region_task_without_region(task);
    }

    fn take_entity_tasks(&self) -> Vec<EntityTask> {
        self.inner"""))
ed(P+'mod.rs',("mod recipes;\n","mod recipes;\nmod regions;\n"))
ed(P+'ops.rs',("""        "player.recipes" | "player.recipes_change" => {""","""        op if op.starts_with("region.") => super::regions::call(op, request),
        "player.recipes" | "player.recipes_change" => {"""))
ed(P+'hooks.rs',("""    fn tick(&self) -> Result<(), Error> {
        let events""","""    fn take_region_tasks(&self) -> Vec<RegionTask> {
        super::regions::take()
    }

    fn run_region_task(&self, task: RegionTask) -> Result<(), Error> {
        self.host
            .run_region_task(task.id)
            .map_err(|error| Error::InvalidEvent(error.to_string()))
    }

    fn region_task_without_region(&self, task: RegionTask) {
        self.host.run_task_without_region(task.id);
    }

    fn tick(&self) -> Result<(), Error> {
        let events"""),("PluginMessage,\n    ServerHooks,","PluginMessage,\n    RegionTask, ServerHooks,"))
ed('crates/ferrite-plugin-host/src/host.rs',("""    /// Installs the server-owned world/region state adapter.
""","""    /// Runs a task that plugins gave a region, on the calling thread: the one of that region.
    pub fn run_region_task(&self, task: i64) -> Result<()> {
        match self.inner.jvm {
            Some(jvm) if self.is_running() => protocol::call_java_task(jvm, task, true),
            _ => Ok(()),
        }
    }

    /// Has the thread of the plugins run a task for a region that is not there. Does not wait.
    pub fn run_task_without_region(&self, task: i64) {
        self.post(move |jvm| protocol::call_java_task(jvm, task, false));
    }

    /// Has the thread of the plugins do what other threads wait for, before the next tick.
    /// Does not wait.
    pub fn wake(&self) {
        self.post(|jvm| {
            jvm.call_static::<()>("dev/ferrite/host/Bootstrap", "runWaiting", "()V", &[])
                .map_err(|error| HostError::Jvm(error.to_string()))
        });
    }

    fn post(&self, work: impl FnOnce(Jvm) -> Result<()> + Send + 'static) {
        let (Some(jvm), Some(thread)) = (self.inner.jvm, &self.inner.host_thread) else {
            return;
        };
        thread.post(Box::new(move || {
            if let Err(error) = work(jvm) {
                tracing::warn!(%error, "work of the plugins failed");
            }
        }));
    }

    /// Installs the server-owned world/region state adapter.
"""),("""    fn shutdown(&self) {
        self.jobs
""","""    /// Queues a job without waiting for it; a stopped thread drops it.
    fn post(&self, job: Job) {
        let jobs = self.jobs.lock();
        if let Some(sender) = &*jobs.unwrap_or_else(|poisoned| poisoned.into_inner()) {
            let _ = sender.send(job);
        }
    }

    fn shutdown(&self) {
        self.jobs
"""))
ed('crates/ferrite-plugin-host/src/protocol.rs',("""/// Calls `class.method(long) -> String`.
""","""/// Runs a task that plugins gave a region.
pub(crate) fn call_java_task(jvm: Jvm, task: i64, owned: bool) -> Result<()> {
    jvm.with_env(|env| {
        let arguments = [JValue::Long(task), JValue::Bool(owned.into())];
        let class = "dev/ferrite/host/Bootstrap";
        env.call_static_method(class, "runRegionTask", "(JZ)V", &arguments)?;
        Ok(())
    })
    .map_err(jvm_error)
}

/// Calls `class.method(long) -> String`.
"""))
# --- java host
ed(H+'Bootstrap.java',("""    /** Calls any operation of the server; the answer""","""    /** Runs a task a plugin gave a region: on the thread of the region if it is {@code owned}. */
    public static void runRegionTask(long task, boolean owned) {
        HostRuntime.withApi(api -> api.runRegionTask(task, owned));
    }

    /** Runs what other threads wait for on the thread of the plugins. */
    public static void runWaiting() {
        HostRuntime.withApi(HostApi::runWaiting);
    }

    /** Calls any operation of the server; the answer"""))
ed(H+'HostApi.java',("""    /** Runs a plugin command. Returning""","""    /**
     * Runs a task that was given to a region. {@code owned} says that this is the thread of the
     * region; it may then run at the same time as anything else.
     */
    default void runRegionTask(long task, boolean owned) {
    }

    /** Runs what other threads sent to the thread of the plugins, which is this one. */
    default void runWaiting() {
    }

    /** Runs a plugin command. Returning"""))
ed(H+'HostRuntime.java',("""    String runTask(long handle) {""","""    /** Hands the API work that no answer is expected of; nothing happens once the host stopped. */
    static void withApi(java.util.function.Consumer<HostApi> work) {
        HostRuntime runtime = instance;
        if (runtime == null) {
            return;
        }
        try {
            work.accept(runtime.api);
        } catch (Throwable error) {
            logSafely(4, "server", "work of the plugins failed\\n" + stackTrace(error));
        }
    }

    String runTask(long handle) {"""))
# --- runtime
ed(J+'FerriteRuntime.java',
("import dev.ferrite.api.scheduler.FerriteScheduler;\n","import dev.ferrite.api.scheduler.FerriteScheduler;\nimport dev.ferrite.api.scheduler.Regions;\n"),
("    private volatile int moment;\n","    private volatile int moment;\n    private final java.util.concurrent.atomic.AtomicInteger moments =\n            new java.util.concurrent.atomic.AtomicInteger();\n"),
("    private final List<Mirror> mirrors = new ArrayList<>();\n","    private final List<Mirror> mirrors = new java.util.concurrent.CopyOnWriteArrayList<>();\n    /** Set on the threads of regions while they run a task of a plugin. */\n    private final ThreadLocal<InRegion> region = new ThreadLocal<>();\n    private volatile Regions regions = Regions.HOSTED;\n"),
("    private final Map<UUID, FerritePlayer> players = new LinkedHashMap<>();\n","    /** In the order they came; replaced as a whole on the thread of the plugins. */\n    private volatile Map<UUID, FerritePlayer> players = Map.of();\n"),
("    public boolean isPrimaryThread() {\n        return mainThread.isPrimaryThread();\n    }\n","""    /**
     * Whether this thread may use everything of the API: the one thread of the plugins, or that of
     * a region which runs a task for a plugin.
     */
    public boolean isPrimaryThread() {
        return mainThread.isPrimaryThread() || inRegion();
    }

    /** Whether this is the thread of a region that runs a task for a plugin. */
    public boolean inRegion() {
        return region.get() != null;
    }

    public Regions regions() {
        return regions;
    }

    public void setRegions(Regions value) {
        regions = Objects.requireNonNull(value, "value");
    }

    /** What a region has read and changed during one task, apart from all other threads. */
    private static final class InRegion {
        private final int moment;
        private final Map<Flushed, Boolean> touched = new java.util.IdentityHashMap<>();

        private InRegion(int moment) {
            this.moment = moment;
        }
    }

    /** Runs a task of a plugin on the thread of a region. */
    public void runInRegion(Runnable task) {
        region.set(new InRegion(moments.incrementAndGet()));
        try {
            task.run();
            flush();
        } finally {
            region.remove();
        }
    }

    /**
     * Runs something on the one thread of the plugins, from the thread of a region too. The region
     * waits for it, which is safe because the thread of the plugins never waits for a region.
     */
    public <T> T callOnPluginThread(Callable<T> action) {
        Objects.requireNonNull(action, "action");
        if (mainThread.isPrimaryThread()) {
            return callUnchecked(action);
        }
        flush();
        Future<T> future = mainThread.submit(() -> {
            nextMoment();
            try {
                return action.call();
            } finally {
                flush();
            }
        });
        regions.wake();
        return await(future);
    }
"""),
("""        Future<T> future = mainThread.submit(action);
        try {
            return future.get();
""","""        return await(mainThread.submit(action));
    }

    private static <T> T await(Future<T> future) {
        try {
            return future.get();
"""),
("""        mirrors.removeIf(mirror -> !mirror.tick());
""","""        if (!mirrors.isEmpty()) {
            mirrors.removeIf(mirror -> !mirror.tick());
        }
"""),
("""    public int moment() {
        return moment;
    }
""","""    public int moment() {
        InRegion here = region.get();
        return here == null ? moment : here.moment;
    }
"""),
("        moment++;\n","        moment = moments.incrementAndGet();\n"),
("        touched.put(inventory, true);\n","""        InRegion here = region.get();
        (here == null ? touched : here.touched).put(inventory, true);
"""),
("""        if (touched.isEmpty()) {
            return;
        }
        List<Flushed> changed;
""","""        InRegion here = region.get();
        if (here != null) {
            List<Flushed> changed = List.copyOf(here.touched.keySet());
            here.touched.clear();
            changed.forEach(Flushed::flush);
            return;
        }
        if (touched.isEmpty()) {
            return;
        }
        List<Flushed> changed;
"""),
("""        if (players.putIfAbsent(player.getUniqueId(), player) != null) {
            throw new IllegalStateException("Player " + player.getName() + " is already online");
        }
""","""        if (players.containsKey(player.getUniqueId())) {
            throw new IllegalStateException("Player " + player.getName() + " is already online");
        }
        changePlayers(online -> online.put(player.getUniqueId(), player));
"""),
("        players.remove(uniqueId);\n","        changePlayers(online -> online.remove(uniqueId));\n"),
("""    /** The player of this id, who is made now""","""    private void changePlayers(java.util.function.Consumer<Map<UUID, FerritePlayer>> change) {
        Map<UUID, FerritePlayer> online = new LinkedHashMap<>(players);
        change.accept(online);
        players = online;
    }

    /** The player of this id, who is made now"""))
ed(J+'FerriteHostApi.java',("""    /** What players send, which the runtime follows itself. */
""","""    @Override
    public void runRegionTask(long task, boolean owned) {
        FerriteRuntime activeRuntime = runtime;
        if (activeRuntime == null) {
            return;
        }
        if (owned) {
            activeRuntime.scheduler().runPosted((int) task);
            return;
        }
        activeRuntime.nextMoment();
        try {
            activeRuntime.scheduler().runWithoutRegion((int) task);
        } finally {
            activeRuntime.flush();
        }
    }

    @Override
    public void runWaiting() {
        FerriteRuntime activeRuntime = runtime;
        if (activeRuntime != null) {
            activeRuntime.mainThread().runWaiting();
        }
    }

    /** What players send, which the runtime follows itself. */
"""),("    private FerriteRuntime runtime;\n","    private volatile FerriteRuntime runtime;\n"),
("""            JavaPlugin bukkitPlugin = preparation.create(classLoader, spec.main());
""","""            JavaPlugin bukkitPlugin = preparation.create(classLoader, spec.main());
            if (spec.foliaSupported()) {
                activeRuntime.plugins().supportsRegions(bukkitPlugin);
            }
"""))
ed(J+'plugin/FerritePluginManager.java',("""    private final Map<String, JavaPlugin> plugins = new LinkedHashMap<>();
""","""    private final Map<String, JavaPlugin> plugins = new LinkedHashMap<>();
    /** The plugins that say {@code folia-supported}. */
    private final Set<Plugin> regional = java.util.Collections.newSetFromMap(
            java.util.Collections.synchronizedMap(new java.util.WeakHashMap<>()));
"""),("""    /** The object plugins get from the server. */
""","""    /** Notes that a plugin may run on the threads of regions, at the same time as itself. */
    public void supportsRegions(Plugin plugin) {
        regional.add(plugin);
    }

    public boolean isRegional(Plugin plugin) {
        return regional.contains(plugin);
    }

    /** The object plugins get from the server. */
"""),("""        for (RegisteredListener listener : event.getHandlers().getRegisteredListeners()) {
            try {""","""        RegisteredListener[] listeners = event.getHandlers().getRegisteredListeners();
        if (!runtime.inRegion()) {
            callListeners(event, listeners, 0, listeners.length);
            return;
        }
        // Plugins that know nothing of regions count on their one thread.
        int from = 0;
        while (from < listeners.length) {
            boolean here = isRegional(listeners[from].getPlugin());
            int to = from + 1;
            while (to < listeners.length && isRegional(listeners[to].getPlugin()) == here) {
                to++;
            }
            if (here) {
                callListeners(event, listeners, from, to);
            } else {
                int first = from;
                int end = to;
                runtime.callOnPluginThread(() -> {
                    callListeners(event, listeners, first, end);
                    return null;
                });
            }
            from = to;
        }
    }

    private void callListeners(Event event, RegisteredListener[] listeners, int from, int to) {
        for (int at = from; at < to; at++) {
            RegisteredListener listener = listeners[at];
            try {"""),
("""        Objects.requireNonNull(plugin, "plugin");
        if (!(plugin instanceof JavaPlugin javaPlugin)) {
            throw""","""        Objects.requireNonNull(plugin, "plugin");
        if (runtime.inRegion()) {
            runtime.callOnPluginThread(() -> {
                enablePlugin(plugin);
                return null;
            });
            return;
        }
        if (!(plugin instanceof JavaPlugin javaPlugin)) {
            throw"""),
("""        Objects.requireNonNull(plugin, "plugin");
        if (!(plugin instanceof JavaPlugin javaPlugin) || !javaPlugin.isEnabled()) {
            return;
        }
""","""        Objects.requireNonNull(plugin, "plugin");
        if (!(plugin instanceof JavaPlugin javaPlugin) || !javaPlugin.isEnabled()) {
            return;
        }
        if (runtime.inRegion()) {
            runtime.callOnPluginThread(() -> {
                disablePlugin(plugin);
                return null;
            });
            return;
        }
"""))
s=open(J+'plugin/FerritePluginManager.java').read()
ed(H+'HostRuntime.java',("    private static HostRuntime instance;","    private static volatile HostRuntime instance;"))
s,n=re.subn(r"public void syncEventMaskToHost\(\)","public synchronized void syncEventMaskToHost()",s); assert n==1
open(J+'plugin/FerritePluginManager.java','w').write(s)
ed(J+'command/FerriteCommandDispatcher.java',("""        runtime.requirePrimaryThread("Bukkit command dispatch");
""","""        runtime.requirePrimaryThread("Bukkit command dispatch");
        if (runtime.inRegion()) {
            return runtime.callOnPluginThread(() -> dispatch(sender, line, askServer));
        }
"""))
# --- inventories: never hold one while another is written
ed(J+'inventory/FerriteInventory.java',("""    private synchronized ItemStack[] contents() {
        if (reading || !source.remote() || readAt == runtime.moment()) {
            return slots;
        }
        reading = true;
        try {
            // Another object for the same slots may have changes of this call.
            flush();
            runtime.flush();
            readAt = runtime.moment();
""","""    private ItemStack[] contents() {
        if (upToDate()) {
            return slots;
        }
        // Another object for the same slots may have changes of this call. This one is not locked
        // meanwhile: the thread of another region may be writing the two the other way round.
        flush();
        runtime.flush();
        return read();
    }

    private synchronized boolean upToDate() {
        return reading || !source.remote() || readAt == runtime.moment();
    }

    private synchronized ItemStack[] read() {
        if (upToDate()) {
            return slots;
        }
        reading = true;
        try {
            readAt = runtime.moment();
"""))
# --- server
s=open(J+'server/FerriteServer.java').read()
a=s.index("    @Override\n    public boolean isOwnedByCurrentRegion(World world, io.papermc.paper.math.Position position) {")
b=s.index("    @Override\n    public Iterable<? extends net.kyori.adventure.audience.Audience> audiences()")
s=s[:a]+'''    /** The thread of the plugins may use every chunk: what it changes goes to the owning region. */
    private boolean owned(World world, int minX, int minZ, int maxX, int maxZ) {
        Objects.requireNonNull(world, "world");
        return runtime.mainThread().isPrimaryThread()
                || runtime.inRegion() && runtime.regions().owns(world, minX, minZ, maxX, maxZ);
    }

    @Override
    public boolean isOwnedByCurrentRegion(World world, io.papermc.paper.math.Position position) {
        return isOwnedByCurrentRegion(world, position, 0);
    }

    @Override
    public boolean isOwnedByCurrentRegion(
            World world, io.papermc.paper.math.Position position, int squareRadiusChunks) {
        Objects.requireNonNull(position, "position");
        return isOwnedByCurrentRegion(
                world, position.blockX() >> 4, position.blockZ() >> 4, squareRadiusChunks);
    }

    @Override
    public boolean isOwnedByCurrentRegion(org.bukkit.Location location) {
        return isOwnedByCurrentRegion(location, 0);
    }

    @Override
    public boolean isOwnedByCurrentRegion(org.bukkit.Location location, int squareRadiusChunks) {
        Objects.requireNonNull(location, "location");
        return isOwnedByCurrentRegion(
                location.getWorld(),
                location.getBlockX() >> 4,
                location.getBlockZ() >> 4,
                squareRadiusChunks);
    }

    @Override
    public boolean isOwnedByCurrentRegion(World world, int chunkX, int chunkZ) {
        return owned(world, chunkX, chunkZ, chunkX, chunkZ);
    }

    @Override
    public boolean isOwnedByCurrentRegion(World world, int chunkX, int chunkZ, int squareRadiusChunks) {
        if (squareRadiusChunks < 0) {
            throw new IllegalArgumentException("The radius must not be negative");
        }
        return owned(
                world,
                chunkX - squareRadiusChunks,
                chunkZ - squareRadiusChunks,
                chunkX + squareRadiusChunks,
                chunkZ + squareRadiusChunks);
    }

    @Override
    public boolean isOwnedByCurrentRegion(
            World world, int minChunkX, int minChunkZ, int maxChunkX, int maxChunkZ) {
        return owned(world, minChunkX, minChunkZ, maxChunkX, maxChunkZ);
    }

    @Override
    public boolean isOwnedByCurrentRegion(org.bukkit.entity.Entity entity) {
        Objects.requireNonNull(entity, "entity");
        return isOwnedByCurrentRegion(entity.getLocation());
    }

    @Override
    public boolean isGlobalTickThread() {
        return runtime.mainThread().isPrimaryThread();
    }

'''+s[b:]
open(J+'server/FerriteServer.java','w').write(s)
# --- schedulers
s=open(J+'scheduler/FerriteRegionScheduler.java').read()
s=s.replace("""        Objects.requireNonNull(world, "world");
        return scheduler.scheduleSyncFolia(
                plugin, task,""","""        Place place = place(world, chunkX, chunkZ);
        return scheduler.scheduleSyncFolia(
                () -> place, plugin, task,""")
s=s.replace("""        Objects.requireNonNull(world, "world");
        return scheduler.scheduleSyncFolia(plugin""","""        Place place = place(world, chunkX, chunkZ);
        return scheduler.scheduleSyncFolia(() -> place, plugin""")
assert s.count("() -> place")==3
s=s.rstrip()[:-1]+"""
    private static Place place(World world, int chunkX, int chunkZ) {
        return new Place(Objects.requireNonNull(world, "world"), chunkX, chunkZ);
    }
}
"""
s=re.sub(r"/\*\*\n \* Paper/Folia \{@link RegionScheduler\}.*?\*/","""/**
 * Folia's {@link RegionScheduler}. The tasks of plugins that say {@code folia-supported} run on the
 * thread of the region that owns the chunk, those of the others on the one thread of the plugins.
 */""",s,flags=re.S)
open(J+'scheduler/FerriteRegionScheduler.java','w').write(s)
ed(J+'scheduler/FerriteEntityScheduler.java',("""        return scheduler.scheduleSyncFolia(
                plugin,""","""        return scheduler.scheduleSyncFolia(
                () -> Place.of(entity),
                plugin,"""),
("/** Paper/Folia {@link EntityScheduler} scoped to one live entity and its retired callback. */","""/**
 * Folia's {@link EntityScheduler} of one entity. The tasks of plugins that say {@code
 * folia-supported} run on the thread of the region that has the entity when they are due.
 */"""))
s=open(J+'scheduler/FerriteGlobalRegionScheduler.java').read()
s=s.replace("scheduler.scheduleSyncFolia(plugin","scheduler.scheduleSyncFolia(null, plugin").replace("scheduler.scheduleSyncFolia(\n                plugin","scheduler.scheduleSyncFolia(\n                null, plugin")
open(J+'scheduler/FerriteGlobalRegionScheduler.java','w').write(s)
# task
ed(J+'scheduler/FerriteTask.java',("    private volatile long dueTick;\n","""    private volatile long dueTick;
    /** Where the task runs, or {@code null} for the thread of the plugins. */
    private volatile Supplier<Place> where;
    /** The chunk whose region was asked to run it and has not yet. */
    private final AtomicReference<Place> posted = new AtomicReference<>();
    private volatile long postedTick;
    private final AtomicBoolean handedOver = new AtomicBoolean();
"""),("import java.util.concurrent.atomic.AtomicBoolean;\n","import java.util.concurrent.atomic.AtomicBoolean;\nimport java.util.concurrent.atomic.AtomicReference;\nimport java.util.function.Supplier;\n"),
("    private Runnable runnable;\n","    private volatile Runnable runnable;\n"),
("""    boolean repeating() {""","""    Supplier<Place> where() {
        return where;
    }

    void setWhere(Supplier<Place> value) {
        this.where = value;
    }

    void post(Place place, long tick) {
        this.postedTick = tick;
        this.posted.set(place);
    }

    long postedTick() {
        return postedTick;
    }

    /** The chunk it was posted to, for the first who asks: that one runs it. */
    Place claim() {
        return this.posted.getAndSet(null);
    }

    /** Whether no other thread of the pool is about to run it. */
    boolean handOver() {
        return this.handedOver.compareAndSet(false, true);
    }

    void handedBack() {
        this.handedOver.set(false);
    }

    boolean repeating() {"""))
# scheduler
s=open(J+'scheduler/FerriteScheduler.java').read()
def r(a,b,c=1):
    global s
    assert s.count(a)==c,(s.count(a),a[:80]); s=s.replace(a,b)
r("import java.util.PriorityQueue;\n","")
r("import java.util.concurrent.Executors;\nimport java.util.concurrent.ScheduledExecutorService;\n","import java.util.concurrent.ExecutorService;\nimport java.util.concurrent.Executors;\nimport java.util.concurrent.PriorityBlockingQueue;\nimport java.util.concurrent.RejectedExecutionException;\nimport java.util.concurrent.ScheduledThreadPoolExecutor;\n")
r("import java.util.function.Consumer;\n","import java.util.function.Consumer;\nimport java.util.function.Supplier;\n")
r("""    private final PriorityQueue<FerriteTask> syncQueue = new PriorityQueue<>(
            Comparator""","""    /** Any thread may add to it; only the tick takes from it. */
    private final PriorityBlockingQueue<FerriteTask> syncQueue = new PriorityBlockingQueue<>(
            11,
            Comparator""")
a=s.index("    private final ScheduledExecutorService asyncExecutor"); b=s.index("    private long currentTick;")
s=s[:a]+"""    /** Tasks may wait for as long as they like, so each gets a thread. */
    private final ExecutorService asyncExecutor = Executors.newCachedThreadPool(
            runnable -> daemon(runnable, "Ferrite-Async-" + asyncWorkerId.getAndIncrement()));
    private final ScheduledThreadPoolExecutor asyncTimer = new ScheduledThreadPoolExecutor(
            1, runnable -> daemon(runnable, "Ferrite-Async-Timer"));
    /** What the regions were asked to run. */
    private final Map<Integer, FerriteTask> posted = new ConcurrentHashMap<>();

    /** After this many ticks the region is not going to run a task, such as when it was unloaded. */
    private static final int LOST = 100;

    private volatile long currentTick;
"""+s[b+len("    private long currentTick;\n"):]
r("""        this.runtime = runtime;
    }
""","""        this.runtime = runtime;
        this.asyncTimer.setRemoveOnCancelPolicy(true);
    }

    private static Thread daemon(Runnable runnable, String name) {
        Thread thread = new Thread(runnable, name);
        thread.setDaemon(true);
        return thread;
    }
""")
r("""        currentTick++;
        int guard = 0;
""","""        currentTick = currentTick + 1;
        if (currentTick % 20 == 0 && !posted.isEmpty()) {
            for (FerriteTask task : posted.values()) {
                if (task.postedTick() + LOST <= currentTick) {
                    runWithoutRegion(task.getTaskId());
                }
            }
        }
        int guard = 0;
""")
r("""            next.runSync();
            if (next.repeating() && !next.isCancelled() && next.getOwner().isEnabled()) {
                next.reschedule(currentTick + next.period());
                syncQueue.add(next);
            } else {
                finish(next);
            }
""","""            if (!post(next)) {
                run(next);
            }
""")
r("""    public void shutdown() {
""","""    private void run(FerriteTask task) {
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
""")
r("        asyncExecutor.shutdownNow();\n","        asyncTimer.shutdownNow();\n        asyncExecutor.shutdownNow();\n")
r("""    void taskCancelled(FerriteTask task) {
        tasks.remove(task.getTaskId());
""","""    void taskCancelled(FerriteTask task) {
        tasks.remove(task.getTaskId());
        posted.remove(task.getTaskId());
""")
# generic bodies for consumers
a=s.index("    private FerriteTask scheduleSync("); b=s.index("    private void runAsync(FerriteTask task) {")
s=s[:a]+'''    private FerriteTask scheduleSync(Plugin plugin, Runnable runnable, long delay, long period) {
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
                create(plugin, false, period), task -> runnable, delay * 50L, TimeUnit.MILLISECONDS);
    }

    private FerriteTask scheduleAsync(
            Plugin plugin, Consumer<? super BukkitTask> consumer, long delay, long period) {
        Objects.requireNonNull(consumer, "consumer");
        return startAsync(
                create(plugin, false, period),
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
            long period = unit == TimeUnit.MILLISECONDS && task.period() > 0 ? task.period() : task.period();
            task.setFuture(asyncTimer.scheduleAtFixedRate(hand, first, period, unit));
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
                task.handedBack();
                runAsync(task);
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

'''+s[b:]
r("import java.util.function.Supplier;\n","import java.util.function.Function;\nimport java.util.function.Supplier;\n")
# handed back only once done, so runs never overlap
r("""                task.handedBack();
                runAsync(task);
""","""                try {
                    runAsync(task);
                } finally {
                    task.handedBack();
                }
""")
r("            long period = unit == TimeUnit.MILLISECONDS && task.period() > 0 ? task.period() : task.period();\n            task.setFuture(asyncTimer.scheduleAtFixedRate(hand, first, period, unit));","            task.setFuture(asyncTimer.scheduleAtFixedRate(hand, first, task.period(), unit));")
# bukkit async periods are ticks
r("create(plugin, false, period), task -> runnable, delay * 50L","create(plugin, false, period * 50L), task -> runnable, delay * 50L")
r("""                create(plugin, false, period),
                task -> ()""","""                create(plugin, false, period * 50L),
                task -> ()""")
# consumers are the bodies of their tasks
s=re.sub(r'        Objects\.requireNonNull\(consumer, "consumer"\);\n        consumer\.accept\((\w+)\(plugin, \(\) -> \{\n        \}(, delay)?(, period)?\)\);',
  lambda m: "        %s(plugin, consumer, %s, %s);"%("scheduleAsync" if "Async" in m[1] else "scheduleSync","delay" if m[2] else "0","period" if m[3] else "0"),s)
assert s.count("consumer.accept(run")==0
r("""            if (runtime.isPrimaryThread()) {
                command.run();""","""            if (runtime.mainThread().isPrimaryThread()) {
                command.run();""")
open(J+'scheduler/FerriteScheduler.java','w').write(s)
