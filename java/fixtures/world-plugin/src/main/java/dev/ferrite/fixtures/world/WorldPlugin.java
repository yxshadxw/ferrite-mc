package dev.ferrite.fixtures.world;

import java.util.Map;
import java.util.Objects;
import java.util.TreeMap;
import org.bukkit.Bukkit;
import org.bukkit.command.Command;
import org.bukkit.command.CommandSender;
import org.bukkit.event.Event;
import org.bukkit.plugin.java.JavaPlugin;

/**
 * Checks from inside a running server. {@code check NAME} runs one and says
 * {@code check NAME: ok}, or what went wrong.
 */
public final class WorldPlugin extends JavaPlugin {

    /** A check; it may leave work to later ticks and hand over what to do then. */
    interface Check {
        void run() throws Exception;
    }

    private final Map<String, Check> checks = new TreeMap<>();
    private String running;
    private boolean waiting;

    @Override
    public void onEnable() {
        new BlockChecks(this).register();
        new EntityChecks(this).register();
        new PlayerChecks(this).register();
        new EventChecks(this).register();
        new CombatChecks(this).register();
        new NatureChecks(this).register();
        new MotionChecks(this).register();
        new SessionChecks(this).register();
        new GuiChecks(this).register();
        new ThingChecks(this).register();
        KindChecks.register(this);
        TileChecks.register(this);
        RecipeChecks.register(this);
        SettingChecks.register(this);
        new RegionChecks(this).register();
        check("shortcut", () -> {});
    }

    /** The worlds and players are still there while plugins stop. */
    @Override
    public void onDisable() {
        org.bukkit.block.Block block = Bukkit.getWorlds().getFirst().getBlockAt(5, 90, 5);
        StringBuilder line = new StringBuilder("goodbye ").append(block.getType());
        for (org.bukkit.entity.Player player : Bukkit.getOnlinePlayers()) {
            line.append(' ').append(player.getName()).append(' ').append(player.getLocation().getBlockY());
        }
        block.setType(org.bukkit.Material.GLOWSTONE);
        getLogger().info(line.append('.').toString());
    }

    /** Says that a listener heard of an event. */
    void heard(Event event, Object... details) {
        StringBuilder line = new StringBuilder("heard ").append(event.getEventName());
        for (Object detail : details) {
            line.append(' ').append(detail);
        }
        getLogger().info(line.append('.').toString());
    }

    void check(String name, Check check) {
        this.checks.put(name, check);
    }

    @Override
    public boolean onCommand(CommandSender sender, Command command, String label, String[] arguments) {
        if (arguments[0].equals("nothing")) {
            // Comes from the regions while another check is running.
            return true;
        }
        this.running = arguments[0];
        this.waiting = false;
        step(this.checks.get(this.running));
        return true;
    }

    /** Goes on with the running check after some ticks. */
    void later(int ticks, Check next) {
        this.waiting = true;
        Bukkit.getScheduler().runTaskLater(this, () -> {
            this.waiting = false;
            step(next);
        }, ticks);
    }

    /** Goes on with what becomes true after some ticks, at most a hundred. */
    void soon(Check next) {
        soon(next, 20);
    }

    private void soon(Check next, int tries) {
        later(5, () -> {
            try {
                next.run();
            } catch (AssertionError error) {
                if (tries == 0) {
                    throw error;
                }
                soon(next, tries - 1);
            }
        });
    }

    private void step(Check check) {
        try {
            Objects.requireNonNull(check, "no such check").run();
            if (!this.waiting) {
                getLogger().info("check " + this.running + ": ok");
            }
        } catch (Throwable error) {
            this.waiting = false;
            getLogger().log(java.util.logging.Level.SEVERE, "check " + this.running, error);
            getLogger().info("check " + this.running + ": " + error);
        }
    }

    static void same(Object expected, Object actual) {
        if (!Objects.equals(expected, actual)) {
            throw new AssertionError("expected " + expected + " but got " + actual);
        }
    }

    static void yes(boolean condition, String what) {
        if (!condition) {
            throw new AssertionError(what);
        }
    }
}
