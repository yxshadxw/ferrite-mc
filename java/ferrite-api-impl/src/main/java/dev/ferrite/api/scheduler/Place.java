package dev.ferrite.api.scheduler;

import org.bukkit.Location;
import org.bukkit.World;
import org.bukkit.entity.Entity;

/** The chunk whose region runs a task. */
record Place(World world, int chunkX, int chunkZ) {

    /** Where an entity is, or {@code null} once it is gone. */
    static Place of(Entity entity) {
        if (!entity.isValid()) {
            return null;
        }
        Location location = entity.getLocation();
        return new Place(location.getWorld(), location.getBlockX() >> 4, location.getBlockZ() >> 4);
    }
}
