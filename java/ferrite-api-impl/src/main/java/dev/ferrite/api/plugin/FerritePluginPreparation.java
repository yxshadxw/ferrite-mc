package dev.ferrite.api.plugin;

import dev.ferrite.api.server.FerriteLifecycleManager;
import io.papermc.paper.plugin.bootstrap.BootstrapContext;
import io.papermc.paper.plugin.bootstrap.PluginBootstrap;
import io.papermc.paper.plugin.bootstrap.PluginProviderContext;
import io.papermc.paper.plugin.configuration.PluginMeta;
import io.papermc.paper.plugin.lifecycle.event.LifecycleEventManager;
import io.papermc.paper.plugin.lifecycle.event.handler.configuration.LifecycleEventHandlerConfiguration;
import io.papermc.paper.plugin.loader.PluginClasspathBuilder;
import io.papermc.paper.plugin.loader.PluginLoader;
import io.papermc.paper.plugin.loader.library.ClassPathLibrary;
import java.io.IOException;
import java.io.InputStream;
import java.io.StringReader;
import java.net.MalformedURLException;
import java.net.URL;
import java.net.URLClassLoader;
import java.nio.charset.StandardCharsets;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.jar.JarEntry;
import java.util.jar.JarFile;
import java.util.logging.Logger;
import net.kyori.adventure.text.logger.slf4j.ComponentLogger;
import org.bukkit.plugin.InvalidDescriptionException;
import org.bukkit.plugin.PluginDescriptionFile;
import org.bukkit.plugin.java.JavaPlugin;
import org.bukkit.plugin.java.LibraryLoader;
import org.yaml.snakeyaml.LoaderOptions;
import org.yaml.snakeyaml.Yaml;
import org.yaml.snakeyaml.constructor.SafeConstructor;

/**
 * What happens to a plugin before its main class exists: its description is read, the libraries it
 * asks for are fetched, and its loader and bootstrapper run.
 */
public final class FerritePluginPreparation implements BootstrapContext {

    private final PluginDescriptionFile description;
    private final Path jar;
    private final Path dataFolder;
    private final String loader;
    private final String bootstrapper;
    private final ComponentLogger logger;
    private final List<LifecycleEventHandlerConfiguration<? super BootstrapContext>> handlers = new ArrayList<>();
    private boolean bootstrapping;

    private FerritePluginPreparation(
            PluginDescriptionFile description, Path jar, Path dataFolder, String loader, String bootstrapper) {
        this.description = description;
        this.jar = jar;
        this.dataFolder = dataFolder;
        this.loader = loader;
        this.bootstrapper = bootstrapper;
        this.logger = ComponentLogger.logger(description.getName());
    }

    /** Reads what the jar says about itself; {@code otherwise} when it says nothing. */
    public static FerritePluginPreparation read(Path jar, Path dataFolder, PluginDescriptionFile otherwise)
            throws IOException, InvalidDescriptionException {
        try (JarFile file = new JarFile(jar.toFile())) {
            Map<String, Object> paper = yaml(file, "paper-plugin.yml");
            if (paper != null) {
                String loader = text(paper.remove("loader"));
                String bootstrapper = text(paper.remove("bootstrapper"));
                paper.remove("dependencies");
                return new FerritePluginPreparation(
                        new PluginDescriptionFile(new StringReader(new Yaml().dump(paper))),
                        jar,
                        dataFolder,
                        loader,
                        bootstrapper);
            }
            JarEntry entry = file.getJarEntry("plugin.yml");
            if (entry == null) {
                return new FerritePluginPreparation(otherwise, jar, dataFolder, null, null);
            }
            try (InputStream input = file.getInputStream(entry)) {
                return new FerritePluginPreparation(
                        new PluginDescriptionFile(input), jar, dataFolder, null, null);
            }
        }
    }

    private static Map<String, Object> yaml(JarFile file, String name) throws IOException {
        JarEntry entry = file.getJarEntry(name);
        if (entry == null) {
            return null;
        }
        try (InputStream input = file.getInputStream(entry)) {
            String text = new String(input.readAllBytes(), StandardCharsets.UTF_8);
            Map<String, Object> read = new LinkedHashMap<>();
            if (new Yaml(new SafeConstructor(new LoaderOptions())).load(text) instanceof Map<?, ?> map) {
                map.forEach((key, value) -> read.put(String.valueOf(key), value));
            }
            return read;
        }
    }

    private static String text(Object value) {
        return value == null ? null : String.valueOf(value);
    }

    public PluginDescriptionFile description() {
        return this.description;
    }

    /** The class loader the plugin's own one asks first: the API with the plugin's libraries. */
    @SuppressWarnings("deprecation")
    public ClassLoader libraries(ClassLoader api) throws Exception {
        List<Path> paths = new ArrayList<>();
        if (this.loader != null) {
            // The loader is asked before its libraries are there, so it gets a class loader of its own.
            try (URLClassLoader early = new URLClassLoader(new URL[] {this.jar.toUri().toURL()}, api)) {
                PluginLoader made = Class.forName(this.loader, true, early)
                        .asSubclass(PluginLoader.class)
                        .getDeclaredConstructor()
                        .newInstance();
                List<ClassPathLibrary> asked = new ArrayList<>();
                made.classloader(new PluginClasspathBuilder() {
                    @Override
                    public PluginClasspathBuilder addLibrary(ClassPathLibrary library) {
                        asked.add(library);
                        return this;
                    }

                    @Override
                    public PluginProviderContext getContext() {
                        return FerritePluginPreparation.this;
                    }
                });
                for (ClassPathLibrary library : asked) {
                    library.register(paths::add);
                }
            }
        }
        if (paths.isEmpty() && this.description.getLibraries().isEmpty()) {
            return api;
        }
        ClassLoader fetched = this.description.getLibraries().isEmpty()
                ? null
                : new LibraryLoader(Logger.getLogger(this.description.getName())).createLoader(this.description);
        List<URL> urls = new ArrayList<>();
        for (Path path : paths) {
            urls.add(url(path));
        }
        if (fetched instanceof URLClassLoader jars) {
            urls.addAll(List.of(jars.getURLs()));
        }
        return new URLClassLoader(this.description.getName() + " libraries", urls.toArray(URL[]::new), api);
    }

    private static URL url(Path path) throws MalformedURLException {
        return path.toUri().toURL();
    }

    /** Runs the bootstrapper, if there is one, and makes the plugin. */
    public JavaPlugin create(ClassLoader own, String main) throws Exception {
        Class<?> mainClass = Class.forName(main, true, own);
        if (!JavaPlugin.class.isAssignableFrom(mainClass)) {
            throw new IllegalArgumentException(main + " does not extend " + JavaPlugin.class.getName());
        }
        if (this.bootstrapper == null) {
            return (JavaPlugin) mainClass.getDeclaredConstructor().newInstance();
        }
        PluginBootstrap bootstrap = Class.forName(this.bootstrapper, true, own)
                .asSubclass(PluginBootstrap.class)
                .getDeclaredConstructor()
                .newInstance();
        this.bootstrapping = true;
        bootstrap.bootstrap(this);
        this.bootstrapping = false;
        JavaPlugin plugin = bootstrap.createPlugin(this);
        if (plugin.getLifecycleManager() instanceof FerriteLifecycleManager manager) {
            for (var handler : this.handlers) {
                if (!manager.adopt(handler)) {
                    this.logger.warn(
                            "a handler of the bootstrapper will not run: Ferrite only fires the lifecycle"
                                    + " event 'commands', not {}",
                            handler);
                }
            }
        }
        return plugin;
    }

    @Override
    public PluginMeta getConfiguration() {
        return this.description;
    }

    @Override
    public PluginMeta getPluginMeta() {
        return this.description;
    }

    @Override
    public Path getDataDirectory() {
        return this.dataFolder;
    }

    @Override
    public ComponentLogger getLogger() {
        return this.logger;
    }

    @Override
    public Path getPluginSource() {
        return this.jar;
    }

    @Override
    public LifecycleEventManager<BootstrapContext> getLifecycleManager() {
        return new LifecycleEventManager<>() {
            @Override
            public void registerEventHandler(
                    LifecycleEventHandlerConfiguration<? super BootstrapContext> configuration) {
                if (!FerritePluginPreparation.this.bootstrapping) {
                    throw new IllegalStateException(
                            "Cannot register lifecycle event handlers after the bootstrapper has run");
                }
                FerritePluginPreparation.this.handlers.add(configuration);
            }
        };
    }
}
