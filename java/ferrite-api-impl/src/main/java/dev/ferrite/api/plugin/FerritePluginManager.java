package dev.ferrite.api.plugin;

import dev.ferrite.api.FerriteRuntime;
import dev.ferrite.api.internal.FerriteContext;
import dev.ferrite.api.event.FerriteEvents;
import dev.ferrite.api.internal.Unsupported;
import java.io.File;
import java.util.ArrayList;
import java.util.Collection;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Objects;
import java.util.Set;
import java.util.WeakHashMap;
import java.util.logging.Level;
import org.bukkit.command.PluginCommand;
import org.bukkit.command.SimpleCommandMap;
import org.bukkit.event.Event;
import org.bukkit.event.EventException;
import org.bukkit.event.EventPriority;
import org.bukkit.event.HandlerList;
import org.bukkit.event.Listener;
import org.bukkit.permissions.Permissible;
import org.bukkit.permissions.Permission;
import org.bukkit.plugin.EventExecutor;
import org.bukkit.plugin.InvalidDescriptionException;
import org.bukkit.plugin.InvalidPluginException;
import org.bukkit.plugin.Plugin;
import org.bukkit.plugin.PluginDescriptionFile;
import org.bukkit.plugin.PluginManager;
import org.bukkit.plugin.RegisteredListener;
import org.bukkit.plugin.SimplePluginManager;
import org.bukkit.plugin.UnknownDependencyException;
import org.bukkit.plugin.java.JavaPlugin;

/**
 * Bukkit plugin-manager semantics for the first slice: plugin identity, listener
 * registration/dispatch and removal on disable, permissions, commands and lifecycle.
 *
 * <p>Loading jars and creating classloaders stay with the host; {@link #loadPlugin} and
 * friends fail explicitly.
 */
public final class FerritePluginManager extends UnsupportedPluginManagerBase {

    private final FerriteRuntime runtime;
    /**
     * What plugins see as the plugin manager. It passes every call on to this object, and its
     * public maps hold the permissions: permission plugins replace those maps with their own.
     */
    private final SimplePluginManager shared;
    private final Map<String, JavaPlugin> plugins = new LinkedHashMap<>();
    /** The plugins that say {@code folia-supported}. */
    private final Set<Plugin> regional = java.util.Collections.newSetFromMap(
            java.util.Collections.synchronizedMap(new java.util.WeakHashMap<>()));

    public FerritePluginManager(FerriteRuntime runtime) {
        this.runtime = runtime;
        this.shared = new SimplePluginManager(runtime.server(),
                (SimpleCommandMap) runtime.commandDispatcher().commandMap());
        this.shared.paperPluginManager = this;
    }

    /** Notes that a plugin may run on the threads of regions, at the same time as itself. */
    public void supportsRegions(Plugin plugin) {
        regional.add(plugin);
    }

    public boolean isRegional(Plugin plugin) {
        return regional.contains(plugin);
    }

    /** The object plugins get from the server. */
    public PluginManager shared() {
        return shared;
    }

    /** Register a plugin already initialized by the host. */
    public void registerPlugin(JavaPlugin plugin) {
        Objects.requireNonNull(plugin, "plugin");
        PluginDescriptionFile description = plugin.getDescription();
        String key = plugin.getName().toLowerCase(Locale.ROOT);
        JavaPlugin previous = plugins.putIfAbsent(key, plugin);
        if (previous != null) {
            throw new IllegalStateException(
                    "Plugin " + plugin.getName() + " is already registered");
        }
        for (Permission permission : description.getPermissions()) {
            try {
                addPermission(permission);
            } catch (IllegalArgumentException defined) {
                runtime.logger().log(Level.WARNING, "Plugin " + plugin.getName()
                        + " tried to register permission '" + permission.getName()
                        + "' but it's already registered");
            }
        }
        for (Map.Entry<String, Map<String, Object>> entry : description.getCommands().entrySet()) {
            registerCommand(plugin, entry.getKey(), entry.getValue());
        }
    }

    /** Removes a disabled plugin from the registry so it can be hot-reloaded at runtime. */
    public void unregisterPlugin(JavaPlugin plugin) {
        if (plugin == null) {
            return;
        }
        String key = plugin.getName().toLowerCase(Locale.ROOT);
        plugins.remove(key, plugin);
        dev.ferrite.api.server.FerriteLifecycleManager.dispose(plugin);
        syncEventMaskToHost();
    }

    private void registerCommand(JavaPlugin plugin, String name, Map<String, Object> data) {
        Map<String, Object> values = data == null ? Map.of() : data;
        PluginCommand command = org.bukkit.command.FerriteCommandFactory.create(
                name.toLowerCase(Locale.ROOT), plugin);
        // JavaPlugin is a CommandExecutor/TabCompleter; Bukkit falls back to it when the
        // plugin.yml command does not install a dedicated executor.
        command.setExecutor(plugin);
        command.setTabCompleter(plugin);
        command.setDescription(stringValue(values, "description", ""));
        command.setUsage(stringValue(values, "usage", "/" + name));
        String permission = stringValue(values, "permission", null);
        if (permission != null) {
            command.setPermission(permission);
        }
        Object aliases = values.get("aliases");
        if (aliases instanceof Collection<?> collection) {
            command.setAliases(collection.stream().map(String::valueOf).toList());
        }
        runtime.commandDispatcher().register(command);
    }

    private static String stringValue(Map<String, Object> values, String key, String fallback) {
        Object value = values.get(key);
        return value == null ? fallback : String.valueOf(value);
    }

    @Override
    public Plugin getPlugin(String name) {
        return name == null ? null : plugins.get(name.toLowerCase(Locale.ROOT));
    }

    @Override
    public Plugin[] getPlugins() {
        return plugins.values().toArray(Plugin[]::new);
    }

    @Override
    public boolean isPluginEnabled(String name) {
        Plugin plugin = getPlugin(name);
        return plugin != null && plugin.isEnabled();
    }

    @Override
    public boolean isPluginEnabled(Plugin plugin) {
        return plugin != null && plugin.isEnabled();
    }

    @Override
    public Plugin loadPlugin(File file)
            throws InvalidPluginException, InvalidDescriptionException, UnknownDependencyException {
        // Class loading and dependency resolution belong to the Ferrite host bootstrapper.
        throw Unsupported.exception("PluginManager#loadPlugin");
    }

    @Override
    public Plugin[] loadPlugins(File directory) {
        // Class loading and dependency resolution belong to the Ferrite host bootstrapper.
        throw Unsupported.exception("PluginManager#loadPlugins");
    }

    @Override
    public Plugin[] loadPlugins(File[] files) {
        // Class loading and dependency resolution belong to the Ferrite host bootstrapper.
        throw Unsupported.exception("PluginManager#loadPlugins");
    }

    @Override
    public void disablePlugins() {
        List<JavaPlugin> loaded = new ArrayList<>(plugins.values());
        Collections.reverse(loaded);
        for (JavaPlugin plugin : loaded) {
            disablePlugin(plugin);
        }
    }

    @Override
    public void clearPlugins() {
        disablePlugins();
        plugins.clear();
        clearPermissions();
        syncEventMaskToHost();
    }

    /** Tells the server which events have a listener, so that it sends no others. */
    public synchronized void syncEventMaskToHost() {
        try {
            dev.ferrite.host.Bootstrap.eventMaskSync(FerriteEvents.wanted().toLongArray());
        } catch (UnsatisfiedLinkError ignored) {
            // Tests run without a server.
        }
    }

    @Override
    public void callEvent(Event event) {
        Objects.requireNonNull(event, "event");
        if (event.isAsynchronous()) {
            if (runtime.isPrimaryThread()) {
                throw new IllegalStateException("Asynchronous event " + event.getEventName()
                        + " cannot be fired from the primary thread");
            }
        } else {
            runtime.requirePrimaryThread("Event " + event.getEventName());
        }
        RegisteredListener[] listeners = event.getHandlers().getRegisteredListeners();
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
            try {
                listener.callEvent(event);
            } catch (Throwable throwable) {
                // RegisteredListener normally wraps listener failures in EventException,
                // but a plain RuntimeException can escape when an executor throws it.
                // Both must be reported with the event and plugin by Bukkit semantics.
                Throwable cause = throwable instanceof EventException && throwable.getCause() != null
                        ? throwable.getCause()
                        : throwable;
                runtime.logger().log(
                        java.util.logging.Level.SEVERE,
                        "Could not pass event " + event.getEventName() + " to "
                                + listener.getPlugin().getPluginMeta().getDisplayName(),
                        cause);
            }
        }
    }

    @Override
    public void registerEvents(Listener listener, Plugin plugin) {
        Objects.requireNonNull(listener, "listener");
        Objects.requireNonNull(plugin, "plugin");
        requireEnabled(plugin, "registerEvents");
        Map<Class<? extends Event>, Set<RegisteredListener>> listeners =
                runtime.pluginLoader().createRegisteredListeners(listener, plugin);
        for (Map.Entry<Class<? extends Event>, Set<RegisteredListener>> entry
                : listeners.entrySet()) {
            HandlerList handlerList = FerritePluginLoader.handlerList(entry.getKey());
            for (RegisteredListener registered : entry.getValue()) {
                handlerList.register(registered);
            }
        }
        syncEventMaskToHost();
    }

    @Override
    public void registerEvent(
            Class<? extends Event> event,
            Listener listener,
            EventPriority priority,
            EventExecutor executor,
            Plugin plugin) {
        registerEvent(event, listener, priority, executor, plugin, false);
    }

    @Override
    public void registerEvent(
            Class<? extends Event> event,
            Listener listener,
            EventPriority priority,
            EventExecutor executor,
            Plugin plugin,
            boolean ignoreCancelled) {
        Objects.requireNonNull(event, "event");
        Objects.requireNonNull(listener, "listener");
        Objects.requireNonNull(priority, "priority");
        Objects.requireNonNull(executor, "executor");
        Objects.requireNonNull(plugin, "plugin");
        requireEnabled(plugin, "registerEvent");
        FerritePluginLoader.handlerList(event)
                .register(new RegisteredListener(listener, executor, priority, plugin, ignoreCancelled));
        syncEventMaskToHost();
    }

    private void requireEnabled(Plugin plugin, String operation) {
        if (!plugin.isEnabled()) {
            throw new IllegalStateException("Plugin " + plugin.getName()
                    + " attempted to use PluginManager#" + operation
                    + " while it is not enabled");
        }
    }

    @Override
    public void enablePlugin(Plugin plugin) {
        Objects.requireNonNull(plugin, "plugin");
        if (runtime.inRegion()) {
            runtime.callOnPluginThread(() -> {
                enablePlugin(plugin);
                return null;
            });
            return;
        }
        if (!(plugin instanceof JavaPlugin javaPlugin)) {
            throw new IllegalArgumentException("Ferrite plugins must extend JavaPlugin, got "
                    + plugin.getClass().getName());
        }
        if (!plugins.containsValue(javaPlugin)) {
            throw new IllegalArgumentException("Plugin " + plugin.getName()
                    + " is not registered with the Ferrite host");
        }
        if (javaPlugin.isEnabled()) {
            return;
        }
        FerriteContext.withPlugin(javaPlugin.getName(), () -> javaPlugin.setEnabled(true));
        if (javaPlugin.isEnabled()) {
            new org.bukkit.event.server.PluginEnableEvent(javaPlugin).callEvent();
        }
    }

    @Override
    public void disablePlugin(Plugin plugin) {
        Objects.requireNonNull(plugin, "plugin");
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
        try {
            new org.bukkit.event.server.PluginDisableEvent(javaPlugin).callEvent();
            FerriteContext.withPlugin(javaPlugin.getName(), () -> javaPlugin.setEnabled(false));
        } finally {
            HandlerList.unregisterAll(javaPlugin);
            runtime.scheduler().cancelTasks(javaPlugin);
            runtime.servicesManager().unregisterAll(javaPlugin);
            runtime.messenger().unregisterIncomingPluginChannel(javaPlugin);
            runtime.messenger().unregisterOutgoingPluginChannel(javaPlugin);
            // A disabled plugin keeps no lifecycle handlers or commands, like Paper's manager.
            dev.ferrite.api.server.FerriteLifecycleManager.dispose(javaPlugin);
            syncEventMaskToHost();
        }
    }

    @Override
    public Permission getPermission(String name) {
        return name == null ? null : shared.permissions.get(name.toLowerCase(Locale.ROOT));
    }

    @Override
    public void addPermission(Permission permission) {
        Objects.requireNonNull(permission, "permission");
        if (shared.permissions.putIfAbsent(permission.getName().toLowerCase(Locale.ROOT), permission) != null) {
            throw new IllegalArgumentException(
                    "The permission " + permission.getName() + " is already defined!");
        }
        addDefault(permission);
    }

    @Override
    public void addPermissions(List<Permission> permissions) {
        permissions.forEach(this::addPermission);
    }

    @Override
    public void removePermission(Permission permission) {
        removePermission(permission.getName());
    }

    @Override
    public void removePermission(String name) {
        shared.permissions.remove(name.toLowerCase(Locale.ROOT));
    }

    @Override
    public void clearPermissions() {
        shared.permissions.clear();
        shared.defaultPerms.get(true).clear();
        shared.defaultPerms.get(false).clear();
    }

    @Override
    public Set<Permission> getDefaultPermissions(boolean op) {
        synchronized (shared.defaultPerms) {
            return Set.copyOf(shared.defaultPerms.get(op));
        }
    }

    @Override
    public void recalculatePermissionDefaults(Permission permission) {
        if (permission != null
                && shared.permissions.containsKey(permission.getName().toLowerCase(Locale.ROOT))) {
            synchronized (shared.defaultPerms) {
                shared.defaultPerms.get(true).remove(permission);
                shared.defaultPerms.get(false).remove(permission);
            }
            addDefault(permission);
        }
    }

    /** Notes who has a permission by default, and lets those players look again. */
    private void addDefault(Permission permission) {
        for (boolean op : new boolean[] {true, false}) {
            if (permission.getDefault().getValue(op)) {
                synchronized (shared.defaultPerms) {
                    shared.defaultPerms.get(op).add(permission);
                }
                getDefaultPermSubscriptions(op).forEach(Permissible::recalculatePermissions);
            }
        }
    }

    @Override
    public void subscribeToPermission(String permission, Permissible permissible) {
        synchronized (shared.permSubs) {
            shared.permSubs
                    .computeIfAbsent(permission.toLowerCase(Locale.ROOT), ignored -> new WeakHashMap<>())
                    .put(permissible, true);
        }
    }

    @Override
    public void unsubscribeFromPermission(String permission, Permissible permissible) {
        String name = permission.toLowerCase(Locale.ROOT);
        synchronized (shared.permSubs) {
            Map<Permissible, Boolean> subscribers = shared.permSubs.get(name);
            if (subscribers != null) {
                subscribers.remove(permissible);
                if (subscribers.isEmpty()) {
                    shared.permSubs.remove(name);
                }
            }
        }
    }

    @Override
    public Set<Permissible> getPermissionSubscriptions(String permission) {
        synchronized (shared.permSubs) {
            Map<Permissible, Boolean> subscribers = shared.permSubs.get(permission.toLowerCase(Locale.ROOT));
            return subscribers == null ? Set.of() : Set.copyOf(subscribers.keySet());
        }
    }

    @Override
    public void subscribeToDefaultPerms(boolean op, Permissible permissible) {
        synchronized (shared.defSubs) {
            shared.defSubs.computeIfAbsent(op, ignored -> new WeakHashMap<>()).put(permissible, true);
        }
    }

    @Override
    public void unsubscribeFromDefaultPerms(boolean op, Permissible permissible) {
        synchronized (shared.defSubs) {
            Map<Permissible, Boolean> subscribers = shared.defSubs.get(op);
            if (subscribers != null) {
                subscribers.remove(permissible);
            }
        }
    }

    @Override
    public Set<Permissible> getDefaultPermSubscriptions(boolean op) {
        synchronized (shared.defSubs) {
            Map<Permissible, Boolean> subscribers = shared.defSubs.get(op);
            return subscribers == null ? Set.of() : Set.copyOf(subscribers.keySet());
        }
    }

    @Override
    public Set<Permission> getPermissions() {
        return Set.copyOf(shared.permissions.values());
    }

    @Override
    public void registerInterface(Class<? extends org.bukkit.plugin.PluginLoader> loader)
            throws IllegalArgumentException {
        Objects.requireNonNull(loader, "loader");
    }

    @Override
    public boolean isTransitiveDependency(
            io.papermc.paper.plugin.configuration.PluginMeta plugin,
            io.papermc.paper.plugin.configuration.PluginMeta depend) {
        Objects.requireNonNull(plugin, "plugin");
        Objects.requireNonNull(depend, "depend");
        String target = depend.getName();
        return plugin.getPluginDependencies().contains(target)
                || plugin.getPluginSoftDependencies().contains(target);
    }

    @Override
    public void overridePermissionManager(
            Plugin plugin, io.papermc.paper.plugin.PermissionManager permissionManager) {
        Objects.requireNonNull(plugin, "plugin");
        Objects.requireNonNull(permissionManager, "permissionManager");
    }

    @Override
    public boolean useTimings() {
        return false;
    }

    /** Log a plugin failure without stopping other plugins or the server tick. */
    public void logPluginFailure(Plugin plugin, String operation, Throwable throwable) {
        runtime.logger().log(Level.SEVERE,
                "Plugin " + plugin.getName() + " failed during " + operation, throwable);
    }
}
