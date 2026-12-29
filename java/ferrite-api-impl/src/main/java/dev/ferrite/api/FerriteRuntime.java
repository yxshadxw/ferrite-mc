package dev.ferrite.api;

import dev.ferrite.api.command.FerriteCommandDispatcher;
import dev.ferrite.api.command.FerriteConsoleSender;
import dev.ferrite.api.command.FerriteHelpMap;
import dev.ferrite.api.entity.FerritePlayer;
import dev.ferrite.api.inventory.Flushed;
import dev.ferrite.api.inventory.Mirror;
import dev.ferrite.api.entity.PlayerState;
import dev.ferrite.api.internal.FerriteContext;
import dev.ferrite.api.internal.FerriteMainThread;
import dev.ferrite.api.internal.QueuedMainThread;
import dev.ferrite.api.permission.DefaultPermissionResolver;
import dev.ferrite.api.permission.PermissionResolver;
import dev.ferrite.api.plugin.FerriteMessenger;
import dev.ferrite.api.plugin.FerritePluginLoader;
import dev.ferrite.api.plugin.FerriteServicePluginLoader;
import dev.ferrite.api.plugin.FerritePluginManager;
import dev.ferrite.api.scheduler.FerriteAsyncScheduler;
import dev.ferrite.api.scheduler.FerriteGlobalRegionScheduler;
import dev.ferrite.api.scheduler.FerriteRegionScheduler;
import dev.ferrite.api.scheduler.FerriteScheduler;
import dev.ferrite.api.scheduler.Regions;
import dev.ferrite.api.scoreboard.FerriteScoreboardManager;
import dev.ferrite.api.server.FerriteServer;
import dev.ferrite.api.world.FerriteWorld;
import dev.ferrite.api.world.WorldSpec;
import java.io.File;
import java.io.IOException;
import java.io.UncheckedIOException;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.Collection;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Objects;
import java.util.UUID;
import java.util.concurrent.Callable;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.Future;
import java.util.logging.Logger;
import net.kyori.adventure.text.Component;
import org.bukkit.GameMode;
import org.bukkit.World;
import org.bukkit.event.player.PlayerJoinEvent;
import org.bukkit.event.player.PlayerQuitEvent;
import org.bukkit.plugin.PluginDescriptionFile;
import org.bukkit.plugin.java.JavaPlugin;

/**
 * Java-side state of one Ferrite server: worlds, players, plugin manager, scheduler and
 * the Bukkit server object.
 *
 * <p>This is the in-process integration point for the host. It deliberately does not name
 * any Rust RPC op: Lane 1 freezes {@code docs/plugin-b-host-contract.md}, and the host
 * adapts its ops to these methods (world/block/player snapshots, event injection,
 * command dispatch, tick). Before that contract exists the facade is exercised by
 * in-memory tests and the typical fixture jar.
 */
public final class FerriteRuntime {

    private final String serverName;
    private final String version;
    private final String bukkitVersion;
    private final String minecraftVersion;
    private volatile int maxPlayers;
    private volatile int currentTick;
    private volatile int moment;
    private final java.util.concurrent.atomic.AtomicInteger moments =
            new java.util.concurrent.atomic.AtomicInteger();
    /** By identity: two objects for the same slots may both have changes. */
    private final Map<Flushed, Boolean> touched =
            java.util.Collections.synchronizedMap(new java.util.IdentityHashMap<>());
    private final List<Mirror> mirrors = new java.util.concurrent.CopyOnWriteArrayList<>();
    /** Set on the threads of regions while they run a task of a plugin. */
    private final ThreadLocal<InRegion> region = new ThreadLocal<>();
    private volatile Regions regions = Regions.HOSTED;
    private final int port;

    private final FerriteMainThread mainThread;
    private final Logger logger;
    private final FerritePluginManager pluginManager;
    private final FerriteScheduler scheduler;
    private final FerriteRegionScheduler regionScheduler;
    private final FerriteGlobalRegionScheduler globalRegionScheduler;
    private final FerriteAsyncScheduler asyncScheduler;
    private final FerriteCommandDispatcher commandDispatcher;
    private final FerriteHelpMap helpMap;
    private final FerriteMessenger messenger;
    private final FerriteConsoleSender consoleSender;
    private final FerriteServer server;
    private final FerritePluginLoader pluginLoader;
    private final PermissionResolver permissionResolver;
    private final FerriteScoreboardManager scoreboardManager;
    private final org.bukkit.plugin.ServicesManager servicesManager;

    /** In the order plugins see them; replaced as a whole when a world comes. */
    private volatile Map<String, FerriteWorld> worlds = Map.of();
    private final dev.ferrite.api.entity.EntityNotes entityMetadata = new dev.ferrite.api.entity.EntityNotes();
    /** In the order they came; replaced as a whole on the thread of the plugins. */
    private volatile Map<UUID, FerritePlayer> players = Map.of();
    /** Players plugins have met before they came in. */
    private final Map<UUID, FerritePlayer> arriving = new java.util.concurrent.ConcurrentHashMap<>();

    private boolean closed;

    private FerriteRuntime(Builder builder) {
        this.serverName = Objects.requireNonNull(builder.serverName, "serverName");
        this.version = Objects.requireNonNull(builder.version, "version");
        this.bukkitVersion = Objects.requireNonNull(builder.bukkitVersion, "bukkitVersion");
        this.minecraftVersion = Objects.requireNonNull(builder.minecraftVersion, "minecraftVersion");
        this.maxPlayers = builder.maxPlayers;
        this.port = builder.port;
        this.mainThread = builder.mainThread == null
                ? new QueuedMainThread("Ferrite-Main")
                : builder.mainThread;
        this.logger = builder.logger == null ? Logger.getLogger("Ferrite") : builder.logger;

        this.scheduler = new FerriteScheduler(this);
        this.regionScheduler = new FerriteRegionScheduler(this.scheduler);
        this.globalRegionScheduler = new FerriteGlobalRegionScheduler(this.scheduler);
        this.asyncScheduler = new FerriteAsyncScheduler(this.scheduler);
        this.scoreboardManager = new FerriteScoreboardManager();
        this.servicesManager = new org.bukkit.plugin.SimpleServicesManager();
        this.server = new org.bukkit.craftbukkit.CraftServer(this);
        this.commandDispatcher = new FerriteCommandDispatcher(this);
        this.helpMap = new FerriteHelpMap(this);
        this.messenger = new FerriteMessenger();
        this.pluginManager = new FerritePluginManager(this);
        this.consoleSender = new FerriteConsoleSender(this);
        this.pluginLoader = new FerritePluginLoader(this);
        FerriteServicePluginLoader.install(this.pluginLoader);
        this.permissionResolver = builder.permissionResolver == null
                ? new DefaultPermissionResolver(this.pluginManager)
                : builder.permissionResolver;

        List<WorldSpec> specs = new ArrayList<>(builder.worldSpecs);
        if (specs.isEmpty()) {
            specs.add(WorldSpec.of("world", World.Environment.NORMAL));
        }
        for (WorldSpec spec : specs) {
            addWorld(spec);
        }
    }

    /** What plugins note about entities other than players. */
    public dev.ferrite.api.entity.EntityNotes entityMetadata() {
        return entityMetadata;
    }

    /** Makes a world known to plugins. */
    public void addWorld(WorldSpec spec) {
        Map<String, FerriteWorld> added = new LinkedHashMap<>(this.worlds);
        added.put(spec.name().toLowerCase(Locale.ROOT), new FerriteWorld(this, spec));
        this.worlds = added;
    }

    public static Builder builder() {
        return new Builder();
    }

    public String serverName() {
        return serverName;
    }

    public String version() {
        return version;
    }

    public String bukkitVersion() {
        return bukkitVersion;
    }

    public String minecraftVersion() {
        return minecraftVersion;
    }

    public int maxPlayers() {
        return maxPlayers;
    }

    public int port() {
        return port;
    }

    public FerriteMainThread mainThread() {
        return mainThread;
    }

    public Logger logger() {
        return logger;
    }

    public FerriteServer server() {
        return server;
    }

    public FerritePluginManager plugins() {
        return pluginManager;
    }

    public FerriteScheduler scheduler() {
        return scheduler;
    }

    public FerriteRegionScheduler regionScheduler() {
        return regionScheduler;
    }

    public FerriteGlobalRegionScheduler globalRegionScheduler() {
        return globalRegionScheduler;
    }

    public FerriteAsyncScheduler asyncScheduler() {
        return asyncScheduler;
    }

    public FerriteCommandDispatcher commandDispatcher() {
        return commandDispatcher;
    }

    public FerriteHelpMap helpMap() {
        return helpMap;
    }

    public FerriteMessenger messenger() {
        return messenger;
    }

    public FerriteConsoleSender consoleSender() {
        return consoleSender;
    }

    public FerritePluginLoader pluginLoader() {
        return pluginLoader;
    }

    public PermissionResolver permissionResolver() {
        return permissionResolver;
    }

    public FerriteScoreboardManager scoreboardManager() {
        return scoreboardManager;
    }

    public org.bukkit.plugin.ServicesManager servicesManager() {
        return servicesManager;
    }

    /**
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

    public void requirePrimaryThread(String operation) {
        if (!isPrimaryThread()) {
            throw new IllegalStateException(operation
                    + " must run on the Ferrite server main thread; current thread is '"
                    + Thread.currentThread().getName()
                    + "'");
        }
    }

    public <T> T callOnMainThread(Callable<T> action) {
        Objects.requireNonNull(action, "action");
        if (isPrimaryThread()) {
            return callUnchecked(action);
        }
        return await(mainThread.submit(action));
    }

    private static <T> T await(Future<T> future) {
        try {
            return future.get();
        } catch (InterruptedException exception) {
            Thread.currentThread().interrupt();
            throw new IllegalStateException("interrupted while waiting for the server main thread", exception);
        } catch (ExecutionException exception) {
            throw rethrow(exception.getCause());
        }
    }

    public void runOnMainThread(Runnable action) {
        Objects.requireNonNull(action, "action");
        if (isPrimaryThread()) {
            action.run();
            return;
        }
        mainThread.execute(action);
    }

    /** Advance one server tick; the host calls this from its tick loop. */
    public void tick() {
        requirePrimaryThread("FerriteRuntime#tick");
        ensureOpen();
        currentTick++;
        nextMoment();
        mainThread.runWaiting();
        scheduler.tick();
        if (!mirrors.isEmpty()) {
            mirrors.removeIf(mirror -> !mirror.tick());
        }
        flush();
    }

    /** Counts the ticks and events: what was read of the players in another moment is old. */
    public int moment() {
        InRegion here = region.get();
        return here == null ? moment : here.moment;
    }

    public void nextMoment() {
        moment = moments.incrementAndGet();
    }

    /** A plugin has stacks of this inventory in its hands and may change them. */
    public void touched(Flushed inventory) {
        InRegion here = region.get();
        (here == null ? touched : here.touched).put(inventory, true);
    }

    /** The windows over slots that are kept elsewhere. */
    public List<Mirror> mirrors() {
        return mirrors;
    }

    /** Sends the server what plugins changed on the stacks they were given. */
    public void flush() {
        InRegion here = region.get();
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
        synchronized (touched) {
            changed = List.copyOf(touched.keySet());
            touched.clear();
        }
        changed.forEach(Flushed::flush);
    }

    public int currentTick() {
        return currentTick;
    }

    public void setMaxPlayers(int value) {
        if (value < 0) {
            throw new IllegalArgumentException("maxPlayers must be non-negative");
        }
        this.maxPlayers = value;
    }

    public Collection<FerriteWorld> worlds() {
        return List.copyOf(worlds.values());
    }

    public FerriteWorld world(String name) {
        if (name == null) {
            return null;
        }
        FerriteWorld named = worlds.get(name.toLowerCase(Locale.ROOT));
        if (named == null && (name.indexOf(':') >= 0 || name.length() == 36)) {
            for (FerriteWorld world : worlds.values()) {
                if (world.getKey().asString().equals(name) || world.getUID().toString().equals(name)) {
                    return world;
                }
            }
        }
        return named;
    }

    public FerriteWorld world(UUID uniqueId) {
        for (FerriteWorld world : worlds.values()) {
            if (world.getUID().equals(uniqueId)) {
                return world;
            }
        }
        return null;
    }

    public Collection<FerritePlayer> onlinePlayers() {
        return List.copyOf(players.values());
    }

    public List<org.bukkit.entity.Player> onlinePlayersIn(FerriteWorld world) {
        List<org.bukkit.entity.Player> found = new ArrayList<>();
        for (FerritePlayer player : players.values()) {
            if (player.getWorld() == world) {
                found.add(player);
            }
        }
        return found;
    }

    public FerritePlayer player(UUID uniqueId) {
        return players.get(uniqueId);
    }

    public FerritePlayer playerExact(String name) {
        for (FerritePlayer player : players.values()) {
            if (player.getName().equalsIgnoreCase(name)) {
                return player;
            }
        }
        return null;
    }

    public FerritePlayer createPlayer(
            String name,
            UUID uniqueId,
            boolean op,
            GameMode gameMode,
            FerriteWorld world,
            double x,
            double y,
            double z) {
        Objects.requireNonNull(name, "name");
        Objects.requireNonNull(uniqueId, "uniqueId");
        Objects.requireNonNull(gameMode, "gameMode");
        Objects.requireNonNull(world, "world");
        if (players.containsKey(uniqueId)) {
            throw new IllegalStateException("A player with UUID " + uniqueId + " already exists");
        }
        PlayerState state = new PlayerState(name, uniqueId, op, gameMode, world, x, y, z);
        return new FerritePlayer(this, state);
    }

    /**
     * Add an already-created player to the online set and fire {@code PlayerJoinEvent}.
     * The host calls this when a connection finishes login; tests call it directly.
     */
    public FerritePlayer playerJoined(FerritePlayer player) {
        joins(player, Component.text(player.getName() + " joined the game"));
        return player;
    }

    /** Adds a player and returns what everyone is to read about it, {@code null} for nothing. */
    public Component joins(FerritePlayer player, Component message) {
        requirePrimaryThread("FerriteRuntime#playerJoined");
        ensureOpen();
        Objects.requireNonNull(player, "player");
        if (player.getServer() != server) {
            throw new IllegalArgumentException("player belongs to another Ferrite runtime");
        }
        if (players.containsKey(player.getUniqueId())) {
            throw new IllegalStateException("Player " + player.getName() + " is already online");
        }
        changePlayers(online -> online.put(player.getUniqueId(), player));
        arriving.remove(player.getUniqueId());
        player.state().setOnline(true);
        player.state().touchLastPlayed();
        PlayerJoinEvent event = new PlayerJoinEvent(player, message);
        pluginManager.callEvent(event);
        return event.joinMessage();
    }

    private void changePlayers(java.util.function.Consumer<Map<UUID, FerritePlayer>> change) {
        Map<UUID, FerritePlayer> online = new LinkedHashMap<>(players);
        change.accept(online);
        players = online;
    }

    /** The player of this id, who is made now unless a plugin has already met them on the way in. */
    public FerritePlayer arriving(UUID uniqueId, String name) {
        FerritePlayer online = players.get(uniqueId);
        if (online != null) {
            return online;
        }
        return arriving.computeIfAbsent(uniqueId, id -> {
            FerriteWorld world = world("world");
            org.bukkit.Location spawn = world.getSpawnLocation();
            return createPlayer(
                    name, id, false, GameMode.SURVIVAL, world, spawn.getX(), spawn.getY(), spawn.getZ());
        });
    }

    /** Forgets a player who was not let in. */
    public void forgetArrival(UUID uniqueId) {
        FerritePlayer player = arriving.remove(uniqueId);
        if (player != null) {
            player.forgetPermissions();
        }
    }

    /** Fire {@code PlayerQuitEvent} while the player is still online, then remove them. */
    public FerritePlayer playerQuit(UUID uniqueId) {
        FerritePlayer player = players.get(uniqueId);
        if (player != null) {
            quits(uniqueId, Component.text(player.getName() + " left the game"));
        }
        return player;
    }

    /** Removes a player and returns what everyone is to read about it, {@code null} for nothing. */
    public Component quits(UUID uniqueId, Component message) {
        requirePrimaryThread("FerriteRuntime#playerQuit");
        FerritePlayer player = players.get(uniqueId);
        if (player == null) {
            return message;
        }
        player.closeInventory(org.bukkit.event.inventory.InventoryCloseEvent.Reason.DISCONNECT);
        PlayerQuitEvent event = new PlayerQuitEvent(
                player,
                player.state().leaveMessage(message),
                player.state().kicked()
                        ? PlayerQuitEvent.QuitReason.KICKED
                        : PlayerQuitEvent.QuitReason.DISCONNECTED);
        pluginManager.callEvent(event);
        changePlayers(online -> online.remove(uniqueId));
        player.forgetPermissions();
        player.state().setOnline(false);
        player.state().touchLastPlayed();
        return event.quitMessage();
    }

    /**
     * Attach a plugin instance whose class was loaded by the host.
     *
     * <p>The host owns the classloader and jar discovery. The facade only calls
     * {@link JavaPlugin#init}, registers the descriptor's permissions/commands, and calls
     * {@code onLoad}. Enabling is a separate phase so the host can respect
     * startup/postworld ordering.
     */
    public JavaPlugin attachPlugin(
            JavaPlugin plugin,
            PluginDescriptionFile description,
            File jarFile,
            File dataFolder,
            ClassLoader classLoader) {
        requirePrimaryThread("FerriteRuntime#attachPlugin");
        ensureOpen();
        Objects.requireNonNull(plugin, "plugin");
        Objects.requireNonNull(description, "description");
        Objects.requireNonNull(jarFile, "jarFile");
        Objects.requireNonNull(dataFolder, "dataFolder");
        Objects.requireNonNull(classLoader, "classLoader");
        if (plugin.getDescription() == null) {
            initializePlugin(plugin, description, jarFile, dataFolder, classLoader);
        }
        pluginManager.registerPlugin(plugin);
        FerriteContext.withPlugin(plugin.getName(), plugin::onLoad);
        return plugin;
    }

    /** Gives a plugin its server, description and files. */
    public void initializePlugin(
            JavaPlugin plugin,
            PluginDescriptionFile description,
            File jarFile,
            File dataFolder,
            ClassLoader classLoader) {
        try {
            Files.createDirectories(dataFolder.toPath());
        } catch (IOException exception) {
            throw new UncheckedIOException(
                    "could not create plugin data folder " + dataFolder, exception);
        }
        // Paper's init signature takes the data folder before the jar file.
        plugin.init(pluginLoader, server, description, dataFolder, jarFile, classLoader);
    }

    public void enablePlugin(JavaPlugin plugin) {
        requirePrimaryThread("FerriteRuntime#enablePlugin");
        ensureOpen();
        pluginManager.enablePlugin(plugin);
        // Paper fires COMMANDS once every plugin has finished enabling. A plugin enabled later
        // only sees its own handler run (already-fired managers are skipped).
        org.bukkit.plugin.Plugin[] plugins = pluginManager.getPlugins();
        boolean allEnabled = plugins.length > 0;
        for (org.bukkit.plugin.Plugin attached : plugins) {
            allEnabled &= attached.isEnabled();
        }
        if (allEnabled) {
            dev.ferrite.api.server.FerriteLifecycleManager.fireCommands(
                    io.papermc.paper.plugin.lifecycle.event.registrar.ReloadableRegistrarEvent.Cause.INITIAL);
        }
    }

    public void disablePlugin(JavaPlugin plugin) {
        requirePrimaryThread("FerriteRuntime#disablePlugin");
        pluginManager.disablePlugin(plugin);
        dev.ferrite.api.server.FerriteLifecycleManager.dispose(plugin);
    }

    public void shutdown() {
        if (closed) {
            return;
        }
        closed = true;
        try {
            pluginManager.disablePlugins();
            dev.ferrite.api.server.FerriteLifecycleManager.disposeAll();
        } finally {
            scheduler.shutdown();
            mainThread.shutdown();
        }
    }

    public boolean isClosed() {
        return closed;
    }

    private void ensureOpen() {
        if (closed) {
            throw new IllegalStateException("The Ferrite runtime is shutting down");
        }
    }

    private static <T> T callUnchecked(Callable<T> action) {
        try {
            return action.call();
        } catch (RuntimeException | Error exception) {
            throw exception;
        } catch (Exception exception) {
            throw new IllegalStateException(exception);
        }
    }

    private static RuntimeException rethrow(Throwable throwable) {
        if (throwable instanceof RuntimeException runtimeException) {
            return runtimeException;
        }
        if (throwable instanceof Error error) {
            throw error;
        }
        return new IllegalStateException(throwable);
    }

    public static final class Builder {

        private String serverName = "Ferrite";
        private String version = "0.1.0-SNAPSHOT";
        private String bukkitVersion = "26.3.build.227-stable";
        private String minecraftVersion = "26.3";
        private int maxPlayers = 20;
        private int port = 25565;
        private Logger logger;
        private FerriteMainThread mainThread;
        private PermissionResolver permissionResolver;
        private final List<WorldSpec> worldSpecs = new ArrayList<>();

        private Builder() {
        }

        public Builder serverName(String value) {
            this.serverName = Objects.requireNonNull(value, "serverName");
            return this;
        }

        public Builder version(String value) {
            this.version = Objects.requireNonNull(value, "version");
            return this;
        }

        public Builder bukkitVersion(String value) {
            this.bukkitVersion = Objects.requireNonNull(value, "bukkitVersion");
            return this;
        }

        public Builder minecraftVersion(String value) {
            this.minecraftVersion = Objects.requireNonNull(value, "minecraftVersion");
            return this;
        }

        public Builder maxPlayers(int value) {
            if (value <= 0) {
                throw new IllegalArgumentException("maxPlayers must be positive");
            }
            this.maxPlayers = value;
            return this;
        }

        public Builder port(int value) {
            this.port = value;
            return this;
        }

        public Builder logger(Logger value) {
            this.logger = Objects.requireNonNull(value, "logger");
            return this;
        }

        public Builder mainThread(FerriteMainThread value) {
            this.mainThread = Objects.requireNonNull(value, "mainThread");
            return this;
        }

        public Builder permissionResolver(PermissionResolver value) {
            this.permissionResolver = Objects.requireNonNull(value, "permissionResolver");
            return this;
        }

        public Builder world(WorldSpec spec) {
            this.worldSpecs.add(Objects.requireNonNull(spec, "spec"));
            return this;
        }

        public FerriteRuntime build() {
            return new FerriteRuntime(this);
        }
    }

}
