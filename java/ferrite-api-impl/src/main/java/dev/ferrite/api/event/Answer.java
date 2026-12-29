package dev.ferrite.api.event;

import dev.ferrite.api.entity.FerriteEntity;
import dev.ferrite.api.item.FerriteItemNbt;
import dev.ferrite.host.EventResult;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.gson.GsonComponentSerializer;
import org.bukkit.Location;
import org.bukkit.block.Block;
import org.bukkit.entity.Entity;
import org.bukkit.event.Cancellable;
import org.bukkit.event.Event;
import org.bukkit.inventory.ItemStack;

/** What the server hears of an event: whether it goes on, and what plugins changed of it. */
public final class Answer {

    private final Map<String, Object> changes = new LinkedHashMap<>();
    private boolean cancelled;

    /** Asks the listeners. */
    static Answer to(Event event) {
        event.callEvent();
        Answer answer = new Answer();
        answer.cancelled = event instanceof Cancellable cancellable && cancellable.isCancelled();
        return answer;
    }

    Answer cancelled(boolean cancelled) {
        this.cancelled = cancelled;
        return this;
    }

    public boolean cancelled() {
        return this.cancelled;
    }

    /** Something for the server to do, whatever it was before. */
    Answer say(String name, Object value) {
        this.changes.put(name, value);
        return this;
    }

    /** A plain value, sent when it is no longer {@code before}. */
    Answer value(String name, Object before, Object now) {
        return Objects.equals(before, now) ? this : say(name, now);
    }

    Answer item(String name, ItemStack before, ItemStack now) {
        return same(before, now) ? this : say(name, FerriteItemNbt.toServer(now));
    }

    Answer items(String name, List<ItemStack> before, List<ItemStack> now) {
        boolean same = before.size() == now.size();
        for (int at = 0; same && at < before.size(); at++) {
            same = same(before.get(at), now.get(at));
        }
        return same ? this : say(name, now.stream().map(FerriteItemNbt::toServer).toList());
    }

    private static boolean same(ItemStack one, ItemStack other) {
        Map<String, Object> left = FerriteItemNbt.toServer(one);
        return Objects.equals(left, FerriteItemNbt.toServer(other));
    }

    Answer message(String name, Component before, Component now) {
        return Objects.equals(before, now) ? this : say(name, json(now));
    }

    /** What a plugin put in place of a message, or {@code before} when it left it alone. */
    public Component message(String name, Component before) {
        return this.changes.containsKey(name) ? component((String) this.changes.get(name)) : before;
    }

    static String json(Component message) {
        return message == null ? null : GsonComponentSerializer.gson().serialize(message);
    }

    static Component component(String json) {
        return json == null ? null : GsonComponentSerializer.gson().deserialize(json);
    }

    /** Another place than the server had in mind. */
    Answer place(Location before, Location now) {
        if (now == null || now.equals(before)) {
            return this;
        }
        if (now.getWorld() != null) {
            say("world", now.getWorld().getKey().asString());
        }
        return say("x", now.getX())
                .say("y", now.getY())
                .say("z", now.getZ())
                .say("yaw", (double) now.getYaw())
                .say("pitch", (double) now.getPitch());
    }

    /** The entity that comes into the world now, with what plugins changed on it. */
    Answer comes(String name, Entity entity) {
        if (entity.isDead()) {
            this.cancelled = true;
        }
        boolean changed = FerriteEntity.changed(entity);
        Map<String, Object> change = this.cancelled ? null : FerriteEntity.release(entity);
        return changed && change != null ? say(name, change) : this;
    }

    /** Those of {@code before} that still come into the world. */
    Answer comeAll(String name, List<? extends Entity> before, List<? extends Entity> now) {
        if (this.cancelled) {
            return this;
        }
        boolean changed = before.size() != now.size();
        List<Object> left = new ArrayList<>();
        for (Entity entity : now) {
            changed |= FerriteEntity.changed(entity) || entity.isDead();
            Map<String, Object> change = entity.isDead() ? null : FerriteEntity.release(entity);
            if (change != null) {
                left.add(change);
            }
        }
        return changed ? say(name, left) : this;
    }

    /** The places of blocks, when they are other ones than before. */
    Answer blocks(String name, List<Block> before, List<Block> now) {
        return before.equals(now)
                ? this
                : say(name, now.stream()
                        .map(block -> List.of(block.getX(), block.getY(), block.getZ()))
                        .toList());
    }

    EventResult done() {
        return EventResult.withMutations(this.cancelled, this.changes);
    }
}
