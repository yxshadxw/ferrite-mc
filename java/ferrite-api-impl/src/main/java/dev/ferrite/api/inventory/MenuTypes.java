package dev.ferrite.api.inventory;

import dev.ferrite.api.entity.FerritePlayer;
import dev.ferrite.api.registry.FerriteRegistry;
import java.lang.reflect.Proxy;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.function.Supplier;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import org.bukkit.NamespacedKey;
import org.bukkit.Registry;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.inventory.InventoryView;
import org.bukkit.inventory.MenuType;
import org.bukkit.inventory.view.builder.LocationInventoryViewBuilder;
import org.bukkit.inventory.view.builder.MerchantInventoryViewBuilder;

/** Bukkit's {@link MenuType}s. */
public final class MenuTypes {
    private MenuTypes() {}

    /**
     * The menus by their keys; those with rows have the type of a chest.
     * Only names, since the types and the menus need each other to load. */
    private static final Map<String, String> TYPES = Map.ofEntries(
            Map.entry("generic_9x1", "CHEST"),
            Map.entry("generic_9x2", "CHEST"),
            Map.entry("generic_9x3", "CHEST"),
            Map.entry("generic_9x4", "CHEST"),
            Map.entry("generic_9x5", "CHEST"),
            Map.entry("generic_9x6", "CHEST"),
            Map.entry("generic_3x3", "DISPENSER"),
            Map.entry("crafter_3x3", "CRAFTER"),
            Map.entry("anvil", "ANVIL"),
            Map.entry("beacon", "BEACON"),
            Map.entry("blast_furnace", "BLAST_FURNACE"),
            Map.entry("brewing_stand", "BREWING"),
            Map.entry("crafting", "WORKBENCH"),
            Map.entry("enchantment", "ENCHANTING"),
            Map.entry("furnace", "FURNACE"),
            Map.entry("grindstone", "GRINDSTONE"),
            Map.entry("hopper", "HOPPER"),
            Map.entry("lectern", "LECTERN"),
            Map.entry("loom", "LOOM"),
            Map.entry("merchant", "MERCHANT"),
            Map.entry("shulker_box", "SHULKER_BOX"),
            Map.entry("smithing", "SMITHING"),
            Map.entry("smoker", "SMOKER"),
            Map.entry("cartography_table", "CARTOGRAPHY"),
            Map.entry("stonecutter", "STONECUTTER"));

    private static final class Holder {
        static final FerriteRegistry<MenuType> REGISTRY = build();
    }

    public static Registry<MenuType> registry() {
        return Holder.REGISTRY;
    }

    private static FerriteRegistry<MenuType> build() {
        Map<NamespacedKey, Supplier<MenuType>> all = new LinkedHashMap<>();
        TYPES.forEach((name, type) -> {
            NamespacedKey key = NamespacedKey.minecraft(name);
            all.put(key, () -> make(key, type));
        });
        return new FerriteRegistry<>("menu", all);
    }

    private static MenuType make(NamespacedKey key, String type) {
        return (MenuType) Proxy.newProxyInstance(
                MenuTypes.class.getClassLoader(),
                new Class<?>[] {MenuType.Typed.class},
                (proxy, method, args) -> switch (method.getName()) {
                    case "getKey", "key" -> key;
                    case "create" -> create(key, type, (FerritePlayer) args[0], args.length < 2 ? null : args[1]);
                    case "typed" -> proxy;
                    case "builder" -> builder(key, type, null);
                    case "getInventoryViewClass" -> type.equals("ANVIL")
                            ? org.bukkit.inventory.view.AnvilView.class
                            : InventoryView.class;
                    case "requiredFeatures" -> java.util.Set.of();
                    case "toString" -> "MenuType{" + key + "}";
                    case "hashCode" -> key.hashCode();
                    case "equals" -> proxy == args[0];
                    default -> throw new UnsupportedOperationException("MenuType#" + method.getName());
                });
    }

    private static InventoryView create(NamespacedKey key, String type, FerritePlayer player, Object title) {
        Component shown = title instanceof String text
                ? LegacyComponentSerializer.legacySection().deserialize(text)
                : (Component) title;
        return switch (InventoryType.valueOf(type)) {
            // These work wherever they are opened.
            case WORKBENCH, ANVIL, ENCHANTING, GRINDSTONE, LOOM, SMITHING, CARTOGRAPHY, STONECUTTER ->
                    player.windows().station(InventoryType.valueOf(type), shown);
            case CHEST -> player.windows().of(FerriteInventory.createChest(
                    player.windows().runtime(), player, 9 * (key.getKey().charAt(10) - '0'), shown));
            default -> player.windows().of(
                    FerriteInventory.createTyped(
                            player.windows().runtime(), player, InventoryType.valueOf(type), shown));
        };
    }

    private static Object builder(NamespacedKey key, String type, Object first) {
        Object[] title = {first};
        Class<?> kind = type.equals("MERCHANT")
                ? MerchantInventoryViewBuilder.class
                : LocationInventoryViewBuilder.class;
        return Proxy.newProxyInstance(
                MenuTypes.class.getClassLoader(),
                new Class<?>[] {kind},
                (proxy, method, args) -> switch (method.getName()) {
                    case "title" -> {
                        title[0] = args[0];
                        yield proxy;
                    }
                    case "copy" -> builder(key, type, title[0]);
                    case "build" -> create(key, type, (FerritePlayer) args[0], title[0]);
                    case "toString" -> "InventoryViewBuilder{" + key + "}";
                    case "hashCode" -> System.identityHashCode(proxy);
                    case "equals" -> proxy == args[0];
                    default -> proxy;
                });
    }
}
