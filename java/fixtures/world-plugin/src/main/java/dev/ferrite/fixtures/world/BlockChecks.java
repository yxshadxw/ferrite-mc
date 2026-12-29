package dev.ferrite.fixtures.world;

import static dev.ferrite.fixtures.world.WorldPlugin.same;
import static dev.ferrite.fixtures.world.WorldPlugin.yes;

import java.util.List;
import org.bukkit.Axis;
import org.bukkit.Bukkit;
import org.bukkit.ChunkSnapshot;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.block.BlockFace;
import org.bukkit.block.data.Bisected;
import org.bukkit.block.data.BlockData;
import org.bukkit.block.data.Orientable;
import org.bukkit.block.data.type.Lantern;
import org.bukkit.block.data.type.Stairs;
import org.bukkit.block.structure.Mirror;
import org.bukkit.block.structure.StructureRotation;

/** Worlds, blocks and block data. */
final class BlockChecks {

    private final WorldPlugin plugin;

    BlockChecks(WorldPlugin plugin) {
        this.plugin = plugin;
    }

    void register() {
        plugin.check("worlds", this::worlds);
        plugin.check("clock", this::clock);
        plugin.check("block-data", this::blockData);
        plugin.check("read", this::read);
        plugin.check("write", this::write);
        plugin.check("chunk", this::chunk);
    }

    private static World world() {
        return Bukkit.getWorlds().get(0);
    }

    private void worlds() {
        same(
                List.of("world", "world_nether", "world_the_end"),
                Bukkit.getWorlds().stream().map(World::getName).toList());
        same(-64, world().getMinHeight());
        same(320, world().getMaxHeight());
        World nether = Bukkit.getWorld(NamespacedKey.minecraft("the_nether"));
        same("world_nether", nether.getName());
        same(256, nether.getMaxHeight());
        same(world(), Bukkit.getWorld(world().getUID()));
    }

    private void clock() {
        world().setTime(5000);
        yes(Math.abs(world().getTime() - 5000) < 5, "the time is " + world().getTime());
        plugin.later(10, () -> {
            long time = world().getTime();
            yes(time >= 5005 && time < 5100, "ten ticks later the time is " + time);
            world().setStorm(true);
            plugin.later(3, () -> {
                yes(world().hasStorm(), "it does not rain");
                yes(!Bukkit.getWorld("world_nether").hasStorm(), "it rains in the nether");
                world().setStorm(false);
                Location spawn = world().getSpawnLocation();
                yes(spawn.getBlockY() > -64, "the spawn is at " + spawn);
            });
        });
    }

    private void blockData() {
        Stairs stairs = (Stairs) Material.OAK_STAIRS.createBlockData();
        same(BlockFace.NORTH, stairs.getFacing());
        same(4, stairs.getFaces().size());
        stairs.setHalf(Bisected.Half.TOP);
        stairs.setFacing(BlockFace.EAST);
        same(
                "minecraft:oak_stairs[facing=east,half=top,shape=straight,waterlogged=false]",
                stairs.getAsString());
        same(stairs, Bukkit.createBlockData(stairs.getAsString()));
        stairs.rotate(StructureRotation.CLOCKWISE_90);
        same(BlockFace.SOUTH, stairs.getFacing());
        stairs.mirror(Mirror.LEFT_RIGHT);
        same(BlockFace.NORTH, stairs.getFacing());

        stairs.setFacing(BlockFace.EAST);
        BlockData wanted = Bukkit.createBlockData("oak_stairs[half=top]");
        yes(stairs.matches(wanted), "a text only asks for what it names");
        yes(!wanted.matches(stairs), "a whole state asks for everything");
        same("minecraft:oak_stairs[half=top]", wanted.getAsString(true));
        Bisected door = (Bisected) Material.OAK_DOOR.createBlockData(data -> ((Bisected) data).setHalf(Bisected.Half.TOP));
        yes(door.getAsString().contains("half=upper"), door.getAsString());
        try {
            Bukkit.createBlockData("minecraft:stone[axis=x]");
        } catch (IllegalArgumentException expected) {
            yes(Material.GLOWSTONE.createBlockData().getLightEmission() == 15, "glowstone does not glow");
            yes(Material.STONE.createBlockData().isOccluding(), "stone hides nothing");
            return;
        }
        throw new AssertionError("stone has no axis");
    }

    private void read() {
        Block log = world().getBlockAt(5, 80, 5);
        same(Material.OAK_LOG, log.getType());
        same(Axis.X, ((Orientable) log.getBlockData()).getAxis());
        same(Material.BEDROCK, world().getBlockAt(5, 61, 5).getType());
        same(Material.VOID_AIR, world().getBlockAt(5, -65, 5).getType());
        same(80, world().getHighestBlockYAt(5, 5));
        same((byte) 15, world().getBlockAt(5, 90, 5).getLightFromSky());
        same((byte) 0, world().getBlockAt(5, 50, 5).getLightFromSky());
        // Far away, where nobody has been.
        same(Material.BEDROCK, world().getBlockAt(5000, 61, 5000).getType());
    }

    private void write() {
        Block block = world().getBlockAt(100, 70, 100);
        Stairs stairs = (Stairs) Bukkit.createBlockData(
                "minecraft:oak_stairs[facing=west,half=top,waterlogged=true]");
        block.setBlockData(stairs, false);
        same(stairs, block.getBlockData());
        Bukkit.getWorld("world_nether").getBlockAt(40, 100, 40).setType(Material.GLOWSTONE);
        Lantern lantern = (Lantern) Material.LANTERN.createBlockData();
        lantern.setHanging(true);
        Bukkit.getWorld("world_the_end").getBlockAt(0, 200, 0).setBlockData(lantern, false);
        plugin.later(10, () -> {
            same(stairs, block.getBlockData());
            same(Material.GLOWSTONE, Bukkit.getWorld("world_nether").getBlockAt(40, 100, 40).getType());
        });
    }

    private void chunk() {
        ChunkSnapshot snapshot = world().getChunkAt(0, 0).getChunkSnapshot(true, true, false);
        same(Material.OAK_LOG, snapshot.getBlockType(5, 80, 5));
        same(Axis.X, ((Orientable) snapshot.getBlockData(5, 80, 5)).getAxis());
        same(Material.BEDROCK, snapshot.getBlockType(0, 61, 0));
        yes(snapshot.contains(Material.BEDROCK.createBlockData()), "no bedrock");
        yes(!snapshot.contains(Material.DIAMOND_BLOCK.createBlockData()), "diamonds");
        yes(snapshot.isSectionEmpty(15), "something at the top");
        yes(!world().loadChunk(9000, 9000, false), "loaded a chunk that was never made");
        yes(world().loadChunk(9000, 9000, true), "did not make a chunk");
        yes(world().isChunkLoaded(9000, 9000), "the made chunk is not loaded");
    }
}
