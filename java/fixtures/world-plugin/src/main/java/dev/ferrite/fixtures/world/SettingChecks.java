package dev.ferrite.fixtures.world;

import static dev.ferrite.fixtures.world.WorldPlugin.same;

import org.bukkit.Bukkit;
import org.bukkit.Difficulty;
import org.bukkit.GameRule;
import org.bukkit.Location;
import org.bukkit.World;
import org.bukkit.WorldCreator;
import org.bukkit.event.EventHandler;
import org.bukkit.event.Listener;
import org.bukkit.event.world.SpawnChangeEvent;

/** Difficulty, game rules and spawn of the server's worlds. */
final class SettingChecks implements Listener {
    private Location before;

    static void register(WorldPlugin plugin) {
        SettingChecks checks = new SettingChecks();
        Bukkit.getPluginManager().registerEvents(checks, plugin);
        plugin.check("settings-set", () -> {
            World world = Bukkit.getWorlds().getFirst();
            Location old = world.getSpawnLocation();
            world.setDifficulty(Difficulty.HARD);
            world.setPVP(false);
            world.setGameRule(GameRule.RANDOM_TICK_SPEED, 7);
            world.setSpawnLocation(new Location(world, 4, 101, 6, 90, 0));
            same(old, checks.before);
            // What was set counts at once, and once the server has it.
            seen(world);
            plugin.later(10, () -> seen(world));
        });
        plugin.check("settings-changed", () -> {
            World world = Bukkit.getWorlds().getFirst();
            same(Difficulty.EASY, world.getDifficulty());
            same(true, world.getPVP());
            same(9, world.getGameRuleValue(GameRule.RANDOM_TICK_SPEED));
            same(new Location(world, 1, 102, 3), world.getSpawnLocation());
        });
        plugin.check("settings-worlds", () -> {
            same(Bukkit.getWorlds().get(1), Bukkit.createWorld(new WorldCreator("world_nether")));
            same(null, Bukkit.createWorld(new WorldCreator("somewhere")));
            same(null, Bukkit.getWorld("somewhere"));
        });
    }

    private static void seen(World world) {
        same(Difficulty.HARD, world.getDifficulty());
        same(false, world.getPVP());
        same(7, world.getGameRuleValue(GameRule.RANDOM_TICK_SPEED));
        same(new Location(world, 4, 101, 6, 90, 0), world.getSpawnLocation());
    }

    @EventHandler
    void onSpawnChange(SpawnChangeEvent event) {
        this.before = event.getPreviousLocation();
    }
}
