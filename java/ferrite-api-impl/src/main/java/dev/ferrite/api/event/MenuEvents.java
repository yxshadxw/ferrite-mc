package dev.ferrite.api.event;

import com.destroystokyo.paper.event.inventory.PrepareResultEvent;
import dev.ferrite.api.entity.FerritePlayer;
import dev.ferrite.api.inventory.FerriteInventoryView;
import dev.ferrite.api.item.FerriteItemNbt;
import java.util.HashMap;
import java.util.Map;
import net.kyori.adventure.text.Component;
import org.bukkit.GameMode;
import org.bukkit.event.inventory.ClickType;
import org.bukkit.event.inventory.CraftItemEvent;
import org.bukkit.event.inventory.InventoryAction;
import org.bukkit.event.inventory.InventoryClickEvent;
import org.bukkit.event.inventory.InventoryCloseEvent;
import org.bukkit.event.inventory.InventoryCreativeEvent;
import org.bukkit.event.inventory.InventoryDragEvent;
import org.bukkit.event.inventory.InventoryOpenEvent;
import org.bukkit.event.inventory.InventoryType.SlotType;
import org.bukkit.event.inventory.PrepareAnvilEvent;
import org.bukkit.event.inventory.PrepareGrindstoneEvent;
import org.bukkit.event.inventory.PrepareInventoryResultEvent;
import org.bukkit.event.inventory.PrepareItemCraftEvent;
import org.bukkit.event.inventory.PrepareSmithingEvent;
import org.bukkit.event.inventory.SmithItemEvent;
import org.bukkit.inventory.CraftingInventory;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.InventoryView;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.Recipe;
import org.bukkit.inventory.SmithingInventory;
import org.bukkit.inventory.view.AnvilView;

/** Events about open inventories. */
final class MenuEvents {
    private MenuEvents() {}

    static void register() {
        PlayerEvents.of("inventory_open", (player, data) -> {
            InventoryOpenEvent event = new InventoryOpenEvent(player.windows().view());
            Answer answer = Answer.to(event);
            Component title = event.titleOverride();
            return title == null ? answer : answer.message("title", null, title);
        }, InventoryOpenEvent.class);
        PlayerEvents.of("inventory_click", (player, data) -> Answer.to(click(player, data)),
                InventoryClickEvent.class);
        PlayerEvents.of("inventory_creative", (player, data) -> {
            InventoryView view = player.windows().view();
            int slot = data.whole("slot") < 0 ? InventoryView.OUTSIDE : data.whole("slot");
            ItemStack item = data.item("item");
            InventoryCreativeEvent event =
                    new InventoryCreativeEvent(view, view.getSlotType(slot), slot, item.clone());
            return Answer.to(event).item("item", item, event.getCursor());
        }, InventoryClickEvent.class);
        PlayerEvents.of("inventory_drag", (player, data) -> {
            Map<Integer, ItemStack> slots = new HashMap<>();
            for (Map.Entry<String, ?> slot : EventData.JSON.toJsonTree(data.raw("slots")).getAsJsonObject().entrySet()) {
                slots.put(
                        Integer.valueOf(slot.getKey()),
                        FerriteItemNbt.fromServer((com.google.gson.JsonElement) slot.getValue()));
            }
            ItemStack left = data.item("cursor");
            InventoryDragEvent event = new InventoryDragEvent(
                    player.windows().view(),
                    left.isEmpty() ? null : left.clone(),
                    data.item("old_cursor"),
                    data.flag("single"),
                    slots);
            return Answer.to(event).item("cursor", left, event.getCursor());
        }, InventoryDragEvent.class);
        // Always sent: who looks into an inventory has to be known without a listener as well.
        PlayerEvents.of("inventory_close", (player, data) -> {
            FerriteInventoryView view = player.windows().closed(
                    data.has("window") ? EventData.JSON.toJsonTree(data.raw("window")).getAsJsonObject() : null);
            return view == null
                    ? new Answer()
                    : Answer.to(new InventoryCloseEvent(
                            view,
                            data.constant("reason", InventoryCloseEvent.Reason.class, InventoryCloseEvent.Reason.UNKNOWN)));
        });
        PlayerEvents.of("inventory_prepare", (player, data) -> {
            prepare(player.windows().view());
            return new Answer();
        }, PrepareItemCraftEvent.class, PrepareInventoryResultEvent.class);
    }

    private static InventoryClickEvent click(FerritePlayer player, EventData data) {
        InventoryView view = player.windows().view();
        int slot = data.whole("slot");
        int button = data.whole("button");
        int hotbar = button >= 0 && button < 9 ? button : -1;
        ClickType click = data.constant("click", ClickType.class, ClickType.UNKNOWN);
        if (click == ClickType.MIDDLE && player.getGameMode() != GameMode.CREATIVE) {
            click = ClickType.UNKNOWN;
        }
        SlotType type = view.getSlotType(slot);
        InventoryAction action = action(view, slot, type, click, hotbar);
        Inventory top = view.getTopInventory();
        if (type == SlotType.RESULT && top instanceof CraftingInventory crafting) {
            Recipe recipe = crafting.getRecipe();
            if (recipe != null) {
                return new CraftItemEvent(recipe, view, type, slot, click, action, hotbar);
            }
        }
        if (type == SlotType.RESULT && top instanceof SmithingInventory smithing && smithing.getResult() != null) {
            return new SmithItemEvent(view, type, slot, click, action, hotbar);
        }
        return new InventoryClickEvent(view, type, slot, click, action, hotbar);
    }

    /** What the click is about to do. */
    private static InventoryAction action(InventoryView view, int slot, SlotType type, ClickType click, int hotbar) {
        ItemStack cursor = view.getCursor();
        if (type == SlotType.OUTSIDE) {
            if (cursor.isEmpty() || slot != InventoryView.OUTSIDE) {
                return InventoryAction.NOTHING;
            }
            return switch (click) {
                case LEFT -> InventoryAction.DROP_ALL_CURSOR;
                case RIGHT -> InventoryAction.DROP_ONE_CURSOR;
                default -> InventoryAction.NOTHING;
            };
        }
        ItemStack there = view.getItem(slot);
        boolean filled = there != null && !there.isEmpty();
        return switch (click) {
            case LEFT, RIGHT -> !filled
                    ? put(cursor, type, click)
                    : cursor.isEmpty()
                            ? click == ClickType.LEFT ? InventoryAction.PICKUP_ALL : InventoryAction.PICKUP_HALF
                            : meet(there, cursor, type, click);
            case SHIFT_LEFT, SHIFT_RIGHT ->
                    filled ? InventoryAction.MOVE_TO_OTHER_INVENTORY : InventoryAction.NOTHING;
            case NUMBER_KEY, SWAP_OFFHAND -> {
                ItemStack swapped = view.getBottomInventory().getItem(hotbar < 0 ? 40 : hotbar);
                yield filled || swapped != null ? InventoryAction.HOTBAR_SWAP : InventoryAction.NOTHING;
            }
            case MIDDLE -> filled && cursor.isEmpty() ? InventoryAction.CLONE_STACK : InventoryAction.NOTHING;
            case DROP -> filled && cursor.isEmpty() ? InventoryAction.DROP_ONE_SLOT : InventoryAction.NOTHING;
            case CONTROL_DROP -> filled && cursor.isEmpty() ? InventoryAction.DROP_ALL_SLOT : InventoryAction.NOTHING;
            case DOUBLE_CLICK -> cursor.isEmpty() ? InventoryAction.NOTHING : InventoryAction.COLLECT_TO_CURSOR;
            default -> InventoryAction.UNKNOWN;
        };
    }

    /** A click on an empty slot. */
    private static InventoryAction put(ItemStack cursor, SlotType type, ClickType click) {
        if (cursor.isEmpty() || type == SlotType.RESULT) {
            return InventoryAction.NOTHING;
        }
        return click == ClickType.LEFT ? InventoryAction.PLACE_ALL : InventoryAction.PLACE_ONE;
    }

    /** A click with something in the hand on a slot that holds something. */
    private static InventoryAction meet(ItemStack there, ItemStack cursor, SlotType type, ClickType click) {
        int most = there.getMaxStackSize();
        if (!there.isSimilar(cursor)) {
            return type == SlotType.RESULT || cursor.getAmount() > cursor.getMaxStackSize()
                    ? InventoryAction.NOTHING
                    : InventoryAction.SWAP_WITH_CURSOR;
        }
        if (type == SlotType.RESULT) {
            return there.getAmount() + cursor.getAmount() <= most
                    ? InventoryAction.PICKUP_ALL
                    : InventoryAction.NOTHING;
        }
        int wanted = click == ClickType.LEFT ? cursor.getAmount() : 1;
        int placed = Math.min(wanted, most - there.getAmount());
        if (placed <= 0) {
            return InventoryAction.NOTHING;
        }
        if (placed == 1) {
            return InventoryAction.PLACE_ONE;
        }
        return placed == cursor.getAmount() ? InventoryAction.PLACE_ALL : InventoryAction.PLACE_SOME;
    }

    /** Lets plugins decide what a station makes. */
    private static void prepare(InventoryView view) {
        Inventory top = view.getTopInventory();
        if (top instanceof CraftingInventory crafting) {
            Recipe recipe = crafting.getRecipe();
            boolean repair = recipe instanceof org.bukkit.Keyed keyed
                    && keyed.getKey().getKey().equals("repair_item");
            new PrepareItemCraftEvent(crafting, view, repair).callEvent();
            return;
        }
        int slot = top.getSize() - 1;
        ItemStack result = top.getItem(slot);
        ItemStack made = result == null ? null : result.clone();
        PrepareResultEvent event = switch (top.getType()) {
            case ANVIL -> new PrepareAnvilEvent((AnvilView) view, made);
            case SMITHING -> new PrepareSmithingEvent(view, made);
            case GRINDSTONE -> new PrepareGrindstoneEvent(view, made);
            default -> new PrepareResultEvent(view, made);
        };
        event.callEvent();
        ItemStack now = event.getResult();
        ItemStack before = top.getItem(slot);
        if (!java.util.Objects.equals(now == null || now.isEmpty() ? null : now, before)) {
            top.setItem(slot, now);
        }
    }
}
