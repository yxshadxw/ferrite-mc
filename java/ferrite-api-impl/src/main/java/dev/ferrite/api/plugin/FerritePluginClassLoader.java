package dev.ferrite.api.plugin;

import io.papermc.paper.plugin.configuration.PluginMeta;
import io.papermc.paper.plugin.provider.classloader.ConfiguredPluginClassLoader;
import io.papermc.paper.plugin.provider.classloader.PluginClassLoaderGroup;
import java.io.IOException;
import java.net.URL;
import java.net.URLClassLoader;
import org.bukkit.plugin.java.JavaPlugin;

/**
 * Classloader the Paper API accepts as a plugin loader.
 *
 * <p>{@link JavaPlugin}'s constructor requires its defining classloader to implement
 * {@link ConfiguredPluginClassLoader}; a plain {@link URLClassLoader} is rejected. The host
 * still owns jar discovery and supplies the URLs, while this class supplies the small Paper
 * contract (identity, metadata, plugin registration) and keeps plugin resources child-first
 * so a plugin's own {@code config.yml} wins over the server classpath.
 *
 * <p>A class that a plugin does not have itself is looked for in the other loaded plugins, because
 * plugins use each other's classes directly.
 */
public final class FerritePluginClassLoader extends URLClassLoader
        implements ConfiguredPluginClassLoader {

    static {
        ClassLoader.registerAsParallelCapable();
    }

    private final PluginMeta configuration;
    private final java.util.Collection<FerritePluginClassLoader> others;
    private volatile JavaPlugin plugin;
    private java.util.function.Consumer<JavaPlugin> initializer = created -> {};

    public FerritePluginClassLoader(URL[] urls, ClassLoader parent, PluginMeta configuration) {
        this(urls, parent, configuration, new java.util.concurrent.CopyOnWriteArraySet<>());
    }

    /** {@code group} holds the class loaders of all loaded plugins; this one adds itself. */
    public FerritePluginClassLoader(
            URL[] urls,
            ClassLoader parent,
            PluginMeta configuration,
            java.util.Collection<FerritePluginClassLoader> group) {
        super(urls, parent);
        this.configuration = configuration;
        this.others = group;
        group.add(this);
    }

    /**
     * What gives a plugin its server, files and description. {@link JavaPlugin}'s constructor asks
     * for it through {@link #init}, so that the plugin's own constructor can already use them.
     */
    public void initializeWith(java.util.function.Consumer<JavaPlugin> initializer) {
        this.initializer = initializer;
    }

    /** Define a plugin class from bytes, used by the test harness for generated subclasses. */
    public Class<?> definePluginClass(String name, byte[] bytes) {
        return defineClass(name, bytes, 0, bytes.length);
    }

    @Override
    public PluginMeta getConfiguration() {
        if (configuration != null) {
            return configuration;
        }
        return plugin == null ? null : plugin.getPluginMeta();
    }

    @Override
    public Class<?> loadClass(
            String name, boolean resolve, boolean checkGlobal, boolean checkLibraries)
            throws ClassNotFoundException {
        try {
            return super.loadClass(name, resolve);
        } catch (ClassNotFoundException missing) {
            // This loader's lock is free again here, so two plugins that look into each other at
            // the same time do not wait for each other.
            if (checkGlobal) {
                for (FerritePluginClassLoader other : others) {
                    if (other != this) {
                        try {
                            return other.loadClass(name, resolve, false, checkLibraries);
                        } catch (ClassNotFoundException next) {
                            // Not in that plugin either.
                        }
                    }
                }
            }
            throw missing;
        }
    }

    @Override
    protected Class<?> loadClass(String name, boolean resolve) throws ClassNotFoundException {
        return loadClass(name, resolve, true, true);
    }

    @Override
    public void init(JavaPlugin plugin) {
        if (this.plugin != null) {
            throw new IllegalArgumentException("Plugin already initialized!");
        }
        this.plugin = plugin;
        this.initializer.accept(plugin);
    }

    @Override
    public JavaPlugin getPlugin() {
        return plugin;
    }

    @Override
    public PluginClassLoaderGroup getGroup() {
        return null;
    }

    @Override
    public URL getResource(String name) {
        URL own = findResource(name);
        return own != null ? own : super.getResource(name);
    }

    @Override
    public void close() throws IOException {
        others.remove(this);
        super.close();
    }
}
