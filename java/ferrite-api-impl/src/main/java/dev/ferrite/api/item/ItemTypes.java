package dev.ferrite.api.item;

import com.google.common.collect.ImmutableMultimap;
import com.google.common.collect.Multimap;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import dev.ferrite.api.block.BlockTypes;
import dev.ferrite.api.registry.FerriteRegistry;
import dev.ferrite.api.registry.VanillaData;
import io.papermc.paper.datacomponent.DataComponentType;
import io.papermc.paper.datacomponent.item.ItemAttributeModifiers;
import java.lang.reflect.Proxy;
import java.util.EnumSet;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.Set;
import java.util.function.Consumer;
import java.util.function.Supplier;
import org.bukkit.Bukkit;
import org.bukkit.Keyed;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.Registry;
import org.bukkit.attribute.Attribute;
import org.bukkit.attribute.AttributeModifier;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemRarity;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.ItemType;
import org.bukkit.inventory.meta.ItemMeta;

/** Bukkit's {@link ItemType}s, which also answer for the items among the {@link Material}s. */
public final class ItemTypes {
    private ItemTypes() {}

    /** Materials that are only blocks, for a server without generated data. */
    private static final Set<Material> ONLY_BLOCKS = EnumSet.of(Material.WATER, Material.LAVA, Material.FIRE);

    private static final class Holder {
        static final FerriteRegistry<ItemType> REGISTRY = build();
    }

    public static Registry<ItemType> registry() {
        return Holder.REGISTRY;
    }

    private static FerriteRegistry<ItemType> build() {
        Set<String> known = VanillaData.get().registry("minecraft:item").keySet();
        Map<NamespacedKey, Supplier<ItemType>> all = new LinkedHashMap<>();
        for (Material material : Material.values()) {
            if (material.isLegacy()) {
                continue;
            }
            NamespacedKey key = material.getKey();
            if (known.isEmpty() ? !ONLY_BLOCKS.contains(material) : known.contains(key.toString())) {
                all.put(key, () -> make(key, material));
            }
        }
        return new FerriteRegistry<>("item", all);
    }

    private static JsonElement component(NamespacedKey item, String component) {
        return VanillaData.get().itemComponent(item.getKey(), component);
    }

    private static int number(NamespacedKey item, String component, int otherwise) {
        JsonElement value = component(item, component);
        return value == null ? otherwise : value.getAsInt();
    }

    private static ItemType make(NamespacedKey key, Material material) {
        return (ItemType) Proxy.newProxyInstance(
                ItemTypes.class.getClassLoader(),
                new Class<?>[] {ItemType.Typed.class},
                (proxy, method, args) -> switch (method.getName()) {
                    case "getKey", "key" -> key;
                    case "typed" -> proxy;
                    case "asMaterial" -> material;
                    case "createItemStack" -> stack(material, args);
                    case "getItemMetaClass" -> metaClass(material);
                    case "hasBlockType" -> BlockTypes.registry().get(key) != null;
                    case "getBlockType" -> BlockTypes.registry().getOrThrow(key);
                    case "getMaxStackSize" -> number(key, "max_stack_size", 64);
                    case "getMaxDurability" -> (short) number(key, "max_damage", 0);
                    case "isEdible" -> component(key, "food") != null;
                    case "isRecord" -> component(key, "jukebox_playable") != null;
                    case "isFuel" -> component(key, "cooking_fuel") != null;
                    case "getBurnDuration" -> burnDuration(key);
                    case "isCompostable" -> component(key, "compostable") != null;
                    case "getCompostChance" -> compostChance(key);
                    case "getCraftingRemainingItem" -> remainder(key);
                    case "getDefaultAttributeModifiers" ->
                            modifiers(material, args == null ? null : (EquipmentSlot) args[0]);
                    case "getItemRarity" -> FerriteComponentCodec.prototype(material, "minecraft:rarity")
                                    instanceof ItemRarity rarity
                            ? rarity
                            : ItemRarity.COMMON;
                    case "getDefaultData" -> FerriteComponentCodec.prototype(
                            material, ((DataComponentType) args[0]).getKey().toString());
                    case "hasDefaultData" -> FerriteComponentCodec.hasPrototype(
                            material, ((DataComponentType) args[0]).getKey().toString());
                    case "getDefaultDataTypes" -> components(material);
                    case "getTranslationKey", "translationKey" -> translationKey(key);
                    case "isEnabledByFeature" -> true;
                    case "requiredFeatures" -> Set.of();
                    case "getCreativeCategory" -> null;
                    case "toString" -> "ItemType{" + key + "}";
                    case "hashCode" -> key.hashCode();
                    case "equals" -> proxy == args[0];
                    default -> throw new UnsupportedOperationException("ItemType#" + method.getName());
                });
    }

    @SuppressWarnings("unchecked")
    private static ItemStack stack(Material material, Object[] args) {
        int amount = args != null && args[0] instanceof Integer count ? count : 1;
        ItemStack stack = new ItemStack(material, amount);
        if (args != null && args[args.length - 1] instanceof Consumer<?> change) {
            stack.editMeta((Consumer<ItemMeta>) change);
        }
        return stack;
    }

    /** The API's interface of the item's meta. */
    private static Class<?> metaClass(Material material) {
        ItemMeta meta = Bukkit.getItemFactory().getItemMeta(material);
        Class<?> found = ItemMeta.class;
        for (Class<?> type = meta == null ? null : meta.getClass(); type != null; type = type.getSuperclass()) {
            for (Class<?> candidate : type.getInterfaces()) {
                if (candidate.getPackageName().equals("org.bukkit.inventory.meta")
                        && found.isAssignableFrom(candidate)) {
                    found = candidate;
                }
            }
        }
        return found;
    }

    /** How long the item burns in a furnace. Its component names a file with the ticks. */
    private static int burnDuration(NamespacedKey key) {
        JsonElement fuel = component(key, "cooking_fuel");
        JsonElement time = fuel == null ? null : fuel.getAsJsonObject().get("burn_time");
        // A division by what fast furnaces burn faster, which is 1 for a furnace.
        while (time instanceof JsonObject division) {
            time = division.get("left");
        }
        if (time != null && time.getAsJsonPrimitive().isString()) {
            time = VanillaData.get().value("context_int_provider", time.getAsString());
            while (time instanceof JsonObject division) {
                time = division.get("left");
            }
        }
        return time == null ? 0 : time.getAsInt();
    }

    /** How likely the item adds a layer to a composter that is not empty. */
    private static float compostChance(NamespacedKey key) {
        JsonElement compostable = component(key, "compostable");
        if (compostable == null) {
            throw new IllegalArgumentException("The item type " + key + " is not compostable");
        }
        JsonElement layers = compostable.getAsJsonObject().get("layers");
        if (layers.isJsonPrimitive() && layers.getAsJsonPrimitive().isString()) {
            layers = VanillaData.get().value("context_int_provider", layers.getAsString());
        }
        if (!(layers instanceof JsonObject dispatcher) || !dispatcher.has("default")) {
            return 1.0F;
        }
        float all = 0;
        float adding = 0;
        for (JsonElement entry : dispatcher.getAsJsonObject("default").getAsJsonArray("distribution")) {
            float weight = entry.getAsJsonObject().get("weight").getAsFloat();
            all += weight;
            adding += entry.getAsJsonObject().get("data").getAsInt() > 0 ? weight : 0;
        }
        return adding / all;
    }

    private static ItemType remainder(NamespacedKey key) {
        String name = key.getKey();
        String left = switch (name) {
            case "dragon_breath", "honey_bottle" -> "glass_bottle";
            case "mushroom_stew", "rabbit_stew", "beetroot_soup", "suspicious_stew" -> "bowl";
            default -> name.endsWith("_bucket") ? "bucket" : null;
        };
        return left == null ? null : registry().get(NamespacedKey.minecraft(left));
    }

    private static Multimap<Attribute, AttributeModifier> modifiers(Material material, EquipmentSlot slot) {
        ImmutableMultimap.Builder<Attribute, AttributeModifier> all = ImmutableMultimap.builder();
        if (FerriteComponentCodec.prototype(material, "minecraft:attribute_modifiers")
                instanceof ItemAttributeModifiers modifiers) {
            for (ItemAttributeModifiers.Entry entry : modifiers.modifiers()) {
                if (slot == null || entry.modifier().getSlotGroup().test(slot)) {
                    all.put(entry.attribute(), entry.modifier());
                }
            }
        }
        return all.build();
    }

    private static Set<DataComponentType> components(Material material) {
        Set<DataComponentType> all = new HashSet<>();
        for (Keyed type : Registry.DATA_COMPONENT_TYPE) {
            if (FerriteComponentCodec.hasPrototype(material, type.getKey().toString())) {
                all.add((DataComponentType) type);
            }
        }
        return all;
    }

    private static String translationKey(NamespacedKey key) {
        if (component(key, "item_name") instanceof JsonObject name && name.has("translate")) {
            return name.get("translate").getAsString();
        }
        boolean block = VanillaData.get().blocks().isEmpty()
                ? BlockTypes.registry().get(key) != null
                : VanillaData.get().isBlock(key.toString());
        return (block ? "block." : "item.") + key.getNamespace() + "." + key.getKey();
    }
}
