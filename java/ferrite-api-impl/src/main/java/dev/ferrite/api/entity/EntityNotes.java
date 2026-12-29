package dev.ferrite.api.entity;

import java.util.Map;
import java.util.Set;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;
import org.bukkit.Bukkit;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Player;
import org.bukkit.event.entity.EntityDamageEvent;
import org.bukkit.metadata.MetadataStoreBase;

/** What plugins note about entities and is not saved with them. */
public final class EntityNotes extends MetadataStoreBase<Entity> {

    private final Map<UUID, EntityDamageEvent> lastDamage = new ConcurrentHashMap<>();
    private final Set<UUID> hidden = ConcurrentHashMap.newKeySet();

    @Override
    protected String disambiguate(Entity entity, String key) {
        return entity.getUniqueId() + ":" + key;
    }

    EntityDamageEvent lastDamage(UUID entity) {
        return this.lastDamage.get(entity);
    }

    public void lastDamage(UUID entity, EntityDamageEvent event) {
        if (event == null) {
            this.lastDamage.remove(entity);
        } else {
            this.lastDamage.put(entity, event);
        }
    }

    /** The entity left the world. */
    public void forget(UUID entity) {
        this.lastDamage.remove(entity);
        this.hidden.remove(entity);
    }

    Set<UUID> hidden() {
        return this.hidden;
    }

    void visible(Entity entity, boolean visible) {
        if (visible ? this.hidden.remove(entity.getUniqueId()) : this.hidden.add(entity.getUniqueId())) {
            for (Player player : Bukkit.getOnlinePlayers()) {
                ((FerritePlayer) player).showByDefault(entity, visible);
            }
        }
    }
}
