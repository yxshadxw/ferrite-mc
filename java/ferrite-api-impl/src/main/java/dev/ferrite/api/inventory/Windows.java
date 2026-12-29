package dev.ferrite.api.inventory;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import dev.ferrite.api.FerriteRuntime;
import dev.ferrite.api.entity.FerriteEntity;
import dev.ferrite.api.entity.FerritePlayer;
import dev.ferrite.api.item.FerriteItemNbt;
import dev.ferrite.api.world.FerriteWorld;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Objects;
import java.util.Set;
import java.util.UUID;
import java.util.concurrent.atomic.AtomicLong;
import java.util.function.BooleanSupplier;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.gson.GsonComponentSerializer;
import org.bukkit.Location;
import org.bukkit.event.inventory.InventoryCloseEvent;
import org.bukkit.event.inventory.InventoryOpenEvent;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.InventoryHolder;
import org.bukkit.inventory.InventoryView;
import org.bukkit.inventory.ItemStack;

/** The window a player looks into, and what they hold with the mouse. */
public final class Windows implements Flushed {

    /** Numbers of the windows plugins open; those of the server are positive. */
    private static final AtomicLong TOKENS = new AtomicLong();
    /** Ticks the server gets to open the window a plugin asked for. */
    private static final int OPENING = 5;
    /** Blocks from which a chest is so near that the player shares the slots with everyone else. */
    private static final double NEAR = 64;

    private final FerriteRuntime runtime;
    private final FerritePlayer player;
    private final Runnable live;
    private final BooleanSupplier hosted;
    private final FerriteInventoryView own;
    private FerriteInventoryView view;
    private int openedAt;
    /** The window the server says is open; {@code null} for none. */
    private JsonObject shown;
    /** Windows a plugin closed before the server heard of it. */
    private final Set<Long> closed = new HashSet<>();
    private ItemStack cursor;
    private ItemStack cursorSynced;
    private JsonElement cursorKnown;
    private long cursorSent;
    private long applied;
    private Mirror mirror;
    private FerriteInventory ender;

    /**
     * @param live reads what the server says about the player, unless that happened this moment
     * @param hosted whether there is a server that has windows
     */
    public Windows(FerriteRuntime runtime, FerritePlayer player, Runnable live, BooleanSupplier hosted) {
        this.runtime = runtime;
        this.player = player;
        this.live = live;
        this.hosted = hosted;
        FerriteInventory grid =
                FerriteInventory.of(runtime, InventoryType.CRAFTING, 5, new WindowSlots(this, 0)).holder(() -> player);
        this.own = FerriteInventoryView.of(player, grid, null);
    }

    FerriteRuntime runtime() {
        return runtime;
    }

    boolean hosted() {
        return hosted.getAsBoolean();
    }

    /** Takes over what the server says. */
    public synchronized void take(JsonObject said) {
        applied = said.get("applied").getAsLong();
        shown = said.get("window") instanceof JsonObject window ? window : null;
        JsonElement held = said.get("cursor");
        if (applied >= cursorSent) {
            if (!Objects.equals(held, cursorKnown) || cursorKnown == null) {
                cursorKnown = held;
                cursorSynced = present(FerriteItemNbt.fromServer(held));
            }
            if (!Objects.equals(present(cursor), cursorSynced)) {
                cursor = cursorSynced == null ? null : cursorSynced.clone();
            }
        }
    }

    /** The last change the server knows of. */
    public synchronized long applied() {
        return applied;
    }

    private static ItemStack present(ItemStack item) {
        return item == null || item.isEmpty() ? null : item;
    }

    synchronized JsonObject shown(long token) {
        return shown != null && shown.get("token").getAsLong() == token ? shown : null;
    }

    /** Has the server change something of the player before anything else happens to them. */
    public long tell(String name, JsonElement change) {
        JsonObject request = new JsonObject();
        request.addProperty("uuid", player.getUniqueId().toString());
        request.add(name, change);
        return number(FerriteEntity.ask("player.items", request));
    }

    /** The number of a change, which {@link #applied} reaches once the server has made it. */
    public static long number(JsonElement answer) {
        return answer == null || answer.isJsonNull() ? 0 : answer.getAsLong();
    }

    long change(long token, JsonObject change) {
        synchronized (this) {
            if (closed.contains(token)) {
                return 0;
            }
        }
        change.addProperty("token", token);
        return tell("window", change);
    }

    /** Reads what the server says now, unless that happened this moment. */
    void look() {
        live.run();
    }

    /** What the player looks into; their own inventory without a window. */
    public FerriteInventoryView view() {
        live.run();
        return current();
    }

    private synchronized FerriteInventoryView current() {
        long token = shown == null ? 0 : shown.get("token").getAsLong();
        if (view != null
                && (!hosted()
                        || view.token() == token
                        || view.token() < 0 && runtime.currentTick() < openedAt + OPENING)) {
            return view;
        }
        drop();
        if (token > 0 && !closed.contains(token)) {
            view = seen(shown);
        }
        return view == null ? own : view;
    }

    /** The view of a window the server opened. */
    private FerriteInventoryView seen(JsonObject window) {
        InventoryType type = InventoryType.valueOf(window.get("type").getAsString());
        JsonObject at = window.getAsJsonObject("at");
        FerriteInventory top = null;
        if (type == InventoryType.ENDER_CHEST) {
            top = ender();
        } else if (window.get("items").isJsonNull() && at.has("blocks")) {
            top = BlockSlots.inventory(world(window), blocks(at), type);
        }
        if (top == null) {
            int size = window.get("size").isJsonNull() ? type.getDefaultSize() : window.get("size").getAsInt();
            WindowSlots slots = new WindowSlots(this, window.get("token").getAsLong());
            slots.last(window);
            top = FerriteInventory.of(runtime, type, size, slots).holder(() -> holder(window));
        }
        Component title = GsonComponentSerializer.gson().deserialize(window.get("title").getAsString());
        FerriteInventoryView seen = FerriteInventoryView.of(player, top, title);
        seen.token(window.get("token").getAsLong());
        return seen;
    }

    private FerriteWorld world(JsonObject window) {
        FerriteWorld world = runtime.world(window.get("world").getAsString());
        return world == null ? player.state().world() : world;
    }

    private static List<List<Integer>> blocks(JsonObject at) {
        List<List<Integer>> blocks = new ArrayList<>();
        for (JsonElement block : at.getAsJsonArray("blocks")) {
            JsonArray place = block.getAsJsonArray();
            blocks.add(List.of(place.get(0).getAsInt(), place.get(1).getAsInt(), place.get(2).getAsInt()));
        }
        return blocks;
    }

    Location location(JsonObject window) {
        JsonObject at = window.getAsJsonObject("at");
        if (!at.has("blocks")) {
            return null;
        }
        List<Integer> place = blocks(at).getFirst();
        return new Location(world(window), place.get(0), place.get(1), place.get(2));
    }

    private InventoryHolder holder(JsonObject window) {
        JsonObject at = window.getAsJsonObject("at");
        if (at.has("entity")) {
            var entity = runtime.server().getEntity(UUID.fromString(at.get("entity").getAsString()));
            return entity instanceof InventoryHolder holder ? holder : null;
        }
        Location place = location(window);
        return place == null ? null : BlockSlots.holder(place.getBlock());
    }

    /** Forgets the open window. */
    private void drop() {
        if (view != null && view.getTopInventory() instanceof FerriteInventory top) {
            top.removeViewer(player);
        }
        if (mirror != null) {
            mirror.stop();
            mirror = null;
        }
        view = null;
    }

    /** The ender chest of the player. */
    public synchronized FerriteInventory ender() {
        if (ender == null) {
            ender = FerriteInventory.of(
                    runtime, InventoryType.ENDER_CHEST, 27, new EnderSlots(this, player.getUniqueId()));
            ender.holder(() -> player);
        }
        return ender;
    }

    /** A view that is not open yet of a station that works without its block. */
    public FerriteInventoryView station(InventoryType type, Component title) {
        FerriteInventory top = FerriteInventory.of(
                runtime, type, type.getDefaultSize(), new WindowSlots(this, TOKENS.decrementAndGet()));
        return FerriteInventoryView.of(player, top.holder(() -> player), title);
    }

    /** A view that is not open yet of an inventory a plugin has. */
    public FerriteInventoryView of(Inventory top) {
        return FerriteInventoryView.of(
                player, top, top instanceof FerriteInventory inventory ? inventory.title() : null);
    }

    /** Shows the player a window, unless a plugin forbids it. */
    public boolean open(FerriteInventoryView next) {
        FerriteInventoryView before = view();
        if (before == next) {
            return true;
        }
        if (before != own) {
            forget(before);
            runtime.plugins().callEvent(new InventoryCloseEvent(before, InventoryCloseEvent.Reason.OPEN_NEW));
        }
        long token = TOKENS.decrementAndGet();
        next.token(token);
        boolean station = next.getTopInventory() instanceof FerriteInventory top
                && top.source() instanceof WindowSlots slots;
        if (station) {
            ((WindowSlots) ((FerriteInventory) next.getTopInventory()).source()).token(token);
        }
        InventoryOpenEvent event = new InventoryOpenEvent(next);
        runtime.plugins().callEvent(event);
        if (event.isCancelled()) {
            if (before != own && hosted()) {
                close(before.token());
            }
            return false;
        }
        if (event.titleOverride() != null) {
            next.rename(event.titleOverride());
        }
        synchronized (this) {
            view = next;
            openedAt = runtime.currentTick();
            if (next.getTopInventory() instanceof FerriteInventory top) {
                top.addViewer(player);
            }
        }
        if (hosted()) {
            tell("open", request(next, station));
        }
        return true;
    }

    private JsonObject request(FerriteInventoryView next, boolean station) {
        JsonObject open = new JsonObject();
        Inventory top = next.getTopInventory();
        open.addProperty("token", next.token());
        open.addProperty("type", top.getType().name());
        open.addProperty("size", top.getSize());
        open.addProperty("title", GsonComponentSerializer.gson().serialize(next.title()));
        if (station) {
            return open;
        }
        Slots source = top instanceof FerriteInventory inventory ? inventory.source() : null;
        if (source instanceof EnderSlots slots && slots.windows() == this) {
            return open;
        }
        if (source instanceof BlockSlots block && near(block) && rows(top.getType())) {
            JsonArray at = new JsonArray();
            block.parts().getFirst().forEach(at::add);
            open.add("block", at);
            return open;
        }
        FerriteInventory made;
        if (source == Slots.HERE || source instanceof MadeSlots) {
            made = (FerriteInventory) top;
        } else {
            // The slots of someone else, or of a plugin's own kind of inventory.
            mirror = new Mirror(runtime, player, top);
            made = mirror.made();
            open.addProperty("size", made.getSize());
            open.addProperty("type", made.getType().name());
        }
        MadeSlots slots = made.source() instanceof MadeSlots known ? known : MadeSlots.of(made);
        made.flush();
        open.addProperty("made", slots.id());
        next.slots(made.getSize());
        return open;
    }

    private boolean near(BlockSlots block) {
        Location at = block.location();
        return at.getWorld() == player.getWorld()
                && at.distanceSquared(player.getLocation()) < NEAR * NEAR;
    }

    /** Whether the window of a block of this type shows only its slots. */
    private static boolean rows(InventoryType type) {
        return switch (type) {
            case CHEST, BARREL, SHULKER_BOX, HOPPER, DISPENSER, DROPPER -> true;
            default -> false;
        };
    }

    private synchronized void forget(FerriteInventoryView gone) {
        if (hosted()) {
            closed.add(gone.token());
        }
        drop();
    }

    /** Closes the window at once for plugins, and soon for the player. */
    public void close(InventoryCloseEvent.Reason reason) {
        FerriteInventoryView open = view();
        if (open == own) {
            if (hosted() && reason != InventoryCloseEvent.Reason.DISCONNECT) {
                close(0);
            }
            return;
        }
        forget(open);
        runtime.plugins().callEvent(new InventoryCloseEvent(open, reason));
        if (hosted() && reason != InventoryCloseEvent.Reason.DISCONNECT) {
            close(open.token());
        }
    }

    private void close(long token) {
        JsonObject change = new JsonObject();
        change.addProperty("token", token);
        change.addProperty("close", true);
        tell("window", change);
    }

    /** The window the server closed, or {@code null} when plugins know of it already. */
    public synchronized FerriteInventoryView closed(JsonObject window) {
        long token = window == null ? 0 : window.get("token").getAsLong();
        if (closed.remove(token)) {
            return null;
        }
        FerriteInventoryView gone;
        if (token == 0) {
            gone = own;
        } else if (view != null && view.token() == token) {
            gone = view;
        } else if (token > 0) {
            gone = seen(window);
        } else {
            return null;
        }
        if (gone.getTopInventory() instanceof FerriteInventory top && top.source() instanceof WindowSlots slots) {
            slots.last(window);
        }
        if (gone == view) {
            drop();
        }
        if (shown(token) != null) {
            shown = null;
        }
        return gone;
    }

    /** What the player holds with the mouse; a change to it reaches the server as well. */
    public ItemStack cursor() {
        live.run();
        synchronized (this) {
            if (present(cursor) == null) {
                return null;
            }
            if (hosted()) {
                runtime.touched(this);
            }
            return cursor;
        }
    }

    public void cursor(ItemStack item) {
        live.run();
        synchronized (this) {
            cursor = present(item) == null ? null : item.clone();
            if (hosted()) {
                runtime.touched(this);
            }
        }
    }

    @Override
    public synchronized void flush() {
        if (!hosted() || Objects.equals(present(cursor), cursorSynced)) {
            return;
        }
        JsonObject change = new JsonObject();
        change.add("cursor", FerriteInventory.change(cursorSynced, cursor));
        change.addProperty("token", shown == null ? 0 : shown.get("token").getAsLong());
        cursorSynced = present(cursor) == null ? null : cursor.clone();
        cursorKnown = null;
        cursorSent = tell("window", change);
    }

    /** Sends the player everything they see again. */
    public void refresh() {
        if (hosted()) {
            JsonObject change = new JsonObject();
            change.addProperty("refresh", true);
            change(view().token(), change);
        }
    }

    boolean isOpen(InventoryView one) {
        return view() == one;
    }
}
