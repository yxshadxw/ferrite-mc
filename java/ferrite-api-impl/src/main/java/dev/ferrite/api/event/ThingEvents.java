package dev.ferrite.api.event;

import static dev.ferrite.api.event.FerriteEvents.on;

import dev.ferrite.host.EventResult;
import java.util.List;
import org.bukkit.Location;
import org.bukkit.block.Block;
import org.bukkit.block.BlockFace;
import org.bukkit.block.BlockState;
import org.bukkit.entity.Entity;
import org.bukkit.entity.FishHook;
import org.bukkit.entity.Hanging;
import org.bukkit.entity.Item;
import org.bukkit.entity.Player;
import org.bukkit.entity.Vehicle;
import org.bukkit.event.block.Action;
import org.bukkit.event.entity.EntityDamageEvent.DamageCause;
import org.bukkit.event.entity.EntityDismountEvent;
import org.bukkit.event.entity.EntityInteractEvent;
import org.bukkit.event.entity.EntityMountEvent;
import org.bukkit.event.entity.EntityPlaceEvent;
import org.bukkit.event.hanging.HangingBreakByEntityEvent;
import org.bukkit.event.hanging.HangingBreakEvent;
import org.bukkit.event.hanging.HangingBreakEvent.RemoveCause;
import org.bukkit.event.hanging.HangingPlaceEvent;
import org.bukkit.event.inventory.InventoryMoveItemEvent;
import org.bukkit.event.inventory.InventoryPickupItemEvent;
import org.bukkit.event.player.PlayerFishEvent;
import org.bukkit.event.player.PlayerInteractEvent;
import org.bukkit.event.player.PlayerPortalEvent;
import org.bukkit.event.player.PlayerTeleportEvent.TeleportCause;
import org.bukkit.event.vehicle.VehicleDamageEvent;
import org.bukkit.event.vehicle.VehicleDestroyEvent;
import org.bukkit.event.vehicle.VehicleEnterEvent;
import org.bukkit.event.vehicle.VehicleExitEvent;
import org.bukkit.event.world.PortalCreateEvent;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.InventoryHolder;
import org.bukkit.inventory.ItemStack;

/** Events about hooks, portals, hoppers, plates, vehicles and what hangs on walls. */
final class ThingEvents {
    private ThingEvents() {}

    static void register() {
        fishing();
        portals();
        hoppers();
        placed();
        vehicles();

        on("block_pressed", (runtime, data) -> {
            Entity entity = data.described("entity");
            if (entity == null) {
                return EventResult.pass();
            }
            Block block = data.block();
            if (!(entity instanceof Player player)) {
                return Answer.to(new EntityInteractEvent(entity, block)).done();
            }
            PlayerInteractEvent event =
                    new PlayerInteractEvent(player, Action.PHYSICAL, null, block, BlockFace.SELF, null);
            event.callEvent();
            return event.useInteractedBlock() == org.bukkit.event.Event.Result.DENY
                    ? EventResult.cancel()
                    : EventResult.pass();
        }, PlayerInteractEvent.class, EntityInteractEvent.class);
    }

    private static void fishing() {
        PlayerEvents.of("player_fish", (player, data) -> {
            PlayerFishEvent.State state =
                    data.constant("state", PlayerFishEvent.State.class, PlayerFishEvent.State.FISHING);
            boolean fresh = state == PlayerFishEvent.State.FISHING;
            boolean fish = state == PlayerFishEvent.State.CAUGHT_FISH;
            if (!((fresh ? data.coming("hook") : data.described("hook")) instanceof FishHook hook)) {
                return new Answer();
            }
            Entity caught = !data.has("caught") ? null : fish ? data.coming("caught") : data.described("caught");
            PlayerFishEvent event = new PlayerFishEvent(player, caught, hook, EquipmentSlot.HAND, state);
            int experience = data.whole("exp");
            event.setExpToDrop(experience);
            Answer answer = Answer.to(event).value("exp", experience, event.getExpToDrop());
            if (fresh) {
                answer.comes("hook", hook);
            }
            return fish && caught != null ? answer.comes("caught", caught) : answer;
        }, PlayerFishEvent.class);
    }

    private static void portals() {
        PlayerEvents.of("player_portal", (player, data) -> {
            Location to = data.location(data.world("to_world"), "to_");
            int search = data.whole("search");
            PlayerPortalEvent event = new PlayerPortalEvent(
                    player,
                    data.location("from_"),
                    to.clone(),
                    data.constant("cause", TeleportCause.class, TeleportCause.NETHER_PORTAL),
                    search,
                    data.flag("creates"),
                    16);
            Answer answer = Answer.to(event)
                    .value("search", search, event.getSearchRadius())
                    .value("creates", data.flag("creates"), event.getCanCreatePortal())
                    .place(to, event.getTo());
            return answer.cancelled(answer.cancelled() || event.getTo() == null);
        }, PlayerPortalEvent.class);

        on("portal_create", (runtime, data) -> {
            List<BlockState> blocks = NaturalEvents.states(data);
            return Answer.to(new PortalCreateEvent(
                            blocks,
                            data.world(),
                            data.described("entity"),
                            data.constant(
                                    "reason",
                                    PortalCreateEvent.CreateReason.class,
                                    PortalCreateEvent.CreateReason.FIRE)))
                    .done();
        }, PortalCreateEvent.class);
    }

    private static void hoppers() {
        on("item_moves", (runtime, data) -> {
            Inventory from = inventory(data, "from");
            Inventory to = inventory(data, "to");
            if (from == null || to == null) {
                return EventResult.pass();
            }
            ItemStack item = data.item("item");
            InventoryMoveItemEvent event =
                    new InventoryMoveItemEvent(from, item.clone(), to, data.flag("gives"));
            return Answer.to(event).item("item", item, event.getItem()).done();
        }, InventoryMoveItemEvent.class);

        on("item_sucked", (runtime, data) -> {
            Inventory to = inventory(data, "to");
            return to != null && data.described("item") instanceof Item item
                    ? Answer.to(new InventoryPickupItemEvent(to, item)).done()
                    : EventResult.pass();
        }, InventoryPickupItemEvent.class);
    }

    /** The items of a block at a place, or of an entity by its id. */
    private static Inventory inventory(EventData data, String name) {
        Object holder = data.raw(name) instanceof List<?> ? data.at(name).getState(false) : data.entity(name);
        return holder instanceof InventoryHolder items ? items.getInventory() : null;
    }

    private static void placed() {
        PlayerEvents.of("hanging_place", (player, data) -> {
            if (!(data.coming("entity") instanceof Hanging hanging)) {
                return new Answer();
            }
            return Answer.to(new HangingPlaceEvent(
                            hanging, player, data.block(), data.face(), data.hand(), data.item("item")))
                    .comes("entity", hanging);
        }, HangingPlaceEvent.class);

        PlayerEvents.of("entity_place", (player, data) -> {
            Entity entity = data.coming("entity");
            return entity == null
                    ? new Answer()
                    : Answer.to(new EntityPlaceEvent(entity, player, data.block(), data.face(), data.hand()))
                            .comes("entity", entity);
        }, EntityPlaceEvent.class);

        on("hanging_break", (runtime, data) -> {
            if (!(data.described("entity") instanceof Hanging hanging)) {
                return EventResult.pass();
            }
            RemoveCause cause = data.constant("cause", RemoveCause.class, RemoveCause.DEFAULT);
            Entity by = data.described("by");
            HangingBreakEvent event = by == null
                    ? new HangingBreakEvent(hanging, cause)
                    : new HangingBreakByEntityEvent(hanging, by, hit(by, cause == RemoveCause.EXPLOSION), cause);
            return Answer.to(event).done();
        }, HangingBreakEvent.class, HangingBreakByEntityEvent.class);
    }

    private static org.bukkit.damage.DamageSource hit(Entity by, boolean blast) {
        DamageCause cause = by == null
                ? DamageCause.CUSTOM
                : blast ? DamageCause.ENTITY_EXPLOSION : DamageCause.ENTITY_ATTACK;
        return Damage.source(cause, by, by);
    }

    private static void vehicles() {
        on("vehicle_damage", (runtime, data) -> {
            if (!(data.described("vehicle") instanceof Vehicle vehicle)) {
                return EventResult.pass();
            }
            Entity by = data.described("by");
            double damage = data.number("damage");
            VehicleDamageEvent event = new VehicleDamageEvent(vehicle, hit(by, false), by, damage);
            return Answer.to(event).value("damage", damage, event.getDamage()).done();
        }, VehicleDamageEvent.class);

        on("vehicle_destroy", (runtime, data) -> {
            Entity by = data.described("by");
            return data.described("vehicle") instanceof Vehicle vehicle
                    ? Answer.to(new VehicleDestroyEvent(vehicle, hit(by, false), by)).done()
                    : EventResult.pass();
        }, VehicleDestroyEvent.class);

        PlayerEvents.of("entity_mount", (player, data) -> {
            Entity mount = data.described("mount");
            if (mount == null) {
                return new Answer();
            }
            Answer answer = Answer.to(new EntityMountEvent(player, mount));
            boolean enters = !(mount instanceof Vehicle vehicle)
                    || !Answer.to(new VehicleEnterEvent(vehicle, player)).cancelled();
            return answer.cancelled(answer.cancelled() || !enters);
        }, EntityMountEvent.class, VehicleEnterEvent.class);

        PlayerEvents.of("entity_dismount", (player, data) -> {
            Entity mount = data.entity("vehicle");
            if (mount == null) {
                return new Answer();
            }
            boolean stays = mount instanceof Vehicle vehicle
                    && Answer.to(new VehicleExitEvent(vehicle, player, true)).cancelled();
            Answer answer = Answer.to(new EntityDismountEvent(player, mount, true));
            return answer.cancelled(answer.cancelled() || stays);
        }, EntityDismountEvent.class, VehicleExitEvent.class);
    }
}
