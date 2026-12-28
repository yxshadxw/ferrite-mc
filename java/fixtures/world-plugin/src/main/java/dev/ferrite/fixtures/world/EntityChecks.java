package dev.ferrite.fixtures.world;

import static dev.ferrite.fixtures.world.WorldPlugin.same;
import static dev.ferrite.fixtures.world.WorldPlugin.yes;

import java.util.List;
import java.util.UUID;
import net.kyori.adventure.text.Component;
import org.bukkit.Bukkit;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.World;
import org.bukkit.entity.Arrow;
import org.bukkit.entity.Entity;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Item;
import org.bukkit.entity.Pig;
import org.bukkit.entity.Zombie;
import org.bukkit.inventory.ItemStack;
import org.bukkit.persistence.PersistentDataType;
import org.bukkit.util.Vector;

/** Entities of the server: those plugins bring in, and those that were there. */
final class EntityChecks {

    private final WorldPlugin plugin;

    EntityChecks(WorldPlugin plugin) {
        this.plugin = plugin;
    }

    void register() {
        plugin.check("spawn", this::spawn);
        plugin.check("find", this::find);
        plugin.check("change", this::change);
        plugin.check("ride", this::ride);
        plugin.check("remove", this::remove);
    }

    private static Location at(double x, double z) {
        return new Location(world(), x, 101, z);
    }

    private static World world() {
        return Bukkit.getWorlds().get(0);
    }

    private void spawn() {
        Zombie zombie = world().spawn(at(4.5, 4.5), Zombie.class, made -> {
            made.setAI(false);
            made.setPersistent(true);
            made.setRemoveWhenFarAway(false);
            made.customName(Component.text("Guard"));
            made.getEquipment().setHelmet(new ItemStack(Material.GOLDEN_HELMET));
            made.getPersistentDataContainer()
                    .set(new NamespacedKey(plugin, "post"), PersistentDataType.INTEGER, 7);
        });
        yes(zombie.isValid(), "the zombie is not there");
        Item item = world().dropItem(at(12.5, 12.5), new ItemStack(Material.DIAMOND, 3));
        item.setPickupDelay(32767);
        plugin.later(5, () -> {
            yes(zombie.isValid(), "the zombie is gone");
            same(Component.text("Guard"), zombie.customName());
            same(Material.GOLDEN_HELMET, zombie.getEquipment().getHelmet().getType());
            same(20.0, zombie.getHealth());
            same(4.5, zombie.getLocation().getX());
            same(3, item.getItemStack().getAmount());
        });
    }

    /** The console made a pig named Target. */
    private void find() {
        List<Pig> pigs = List.copyOf(world().getEntitiesByClass(Pig.class));
        same(1, pigs.size());
        Pig pig = pigs.get(0);
        same(Component.text("Target"), pig.customName());
        same(EntityType.PIG, pig.getType());
        same(pig, Bukkit.getEntity(pig.getUniqueId()));
        yes(world().getNearbyEntities(pig.getLocation(), 1, 1, 1).contains(pig), "it is not near itself");
        same(null, Bukkit.getEntity(new UUID(1, 2)));
        yes(world().getEntities().size() >= 3, "only " + world().getEntities());
    }

    private void change() {
        Pig pig = world().getEntitiesByClass(Pig.class).iterator().next();
        pig.setHealth(4);
        pig.customName(Component.text("Changed"));
        pig.setGlowing(true);
        same(4.0, pig.getHealth());
        yes(pig.teleport(at(10.5, 4.5)), "it does not teleport");
        plugin.later(5, () -> {
            same(4.0, pig.getHealth());
            same(Component.text("Changed"), pig.customName());
            yes(pig.getLocation().distance(at(10.5, 4.5)) < 3, "it is at " + pig.getLocation());
            pig.damage(1);
            plugin.later(5, () -> same(3.0, pig.getHealth()));
        });
    }

    private void ride() {
        Pig pig = world().getEntitiesByClass(Pig.class).iterator().next();
        Zombie zombie = world().getEntitiesByClass(Zombie.class).iterator().next();
        yes(pig.addPassenger(zombie), "it does not get on");
        plugin.later(5, () -> {
            same(List.of(zombie), pig.getPassengers());
            same(pig, zombie.getVehicle());
            yes(zombie.leaveVehicle(), "it does not get off");
            plugin.later(5, () -> yes(pig.isEmpty(), "it is still on"));
        });
    }

    private void remove() {
        for (Entity entity : world().getEntities()) {
            entity.remove();
        }
        Arrow arrow = world().spawnArrow(at(8.5, 2.5).add(0, 20, 0), new Vector(0, -1, 0), 1, 0);
        plugin.later(5, () -> {
            same(0, world().getEntitiesByClass(Zombie.class).size());
            same(0, world().getEntitiesByClass(Pig.class).size());
            yes(arrow.isValid(), "the arrow is gone");
            arrow.remove();
        });
    }
}
